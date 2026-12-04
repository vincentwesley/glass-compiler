//! Compiles one WebAssembly function to x86-64, in a single pass.
//!
//! Every value lives in a slot of the JIT's value stack (16 bytes each, so a v128 fits): the
//! function's parameters and locals first, then its operand stack. Because
//! validation fixes the operand-stack height at every instruction, each operand
//! has a slot known at compile time, and an instruction becomes a few moves and
//! one machine operation: `i32.add` at height h is
//!   mov eax, [rbx + 16*(L+h-2)] ; add eax, [rbx + 16*(L+h-1)] ; mov [rbx + 16*(L+h-2)], rax
//! A call's arguments already sit where the callee's first locals go, so the
//! callee's frame starts at them, as in the interpreter.
//!
//! Registers: rbx = this frame's slot 0, r15 = the context (Ctx), r14 = linear
//! memory's base and r13 its length (reloaded after anything that can grow or
//! move it). Integer arithmetic, comparisons, locals, memory, branches and calls
//! between compiled functions of the same instance are native; everything else
//! (floating point, conversions, globals, host and indirect calls,
//! memory.grow, and WebAssembly 2.0's table, segment and bulk-memory
//! instructions) calls a Rust helper that reuses the interpreter's own code.
//! References are native: a slot holds the store address plus one (0 is null).
//! SIMD: v128.const, loads, stores, splats, lanes and the integer and bitwise
//! lane arithmetic are SSE2 (movups, so slots need no alignment); the rest goes
//! through `simd::exec_instr`. Moves are sized by type (8 bytes for scalars,
//! 16 for v128): a 16-byte load of a slot written by an 8-byte store stalls
//! store forwarding, which cost 4x to 8x on the scalar benchmarks.

use super::x64::*;
use super::{ctx_off, TrapCode, SLOT};
use crate::module::{BlockType, Func, Instr};
use crate::opcodes::{mem_op, num_op};
use crate::runtime::{FuncInst, ModuleInst, Store};

/// The addresses compiled code calls.
pub struct Helpers {
    pub num: u64,
    pub call: u64,
    pub call_indirect: u64,
    pub global_get: u64,
    pub global_set: u64,
    pub memory_grow: u64,
    /// Table, segment and bulk-memory instructions, and saturating truncation.
    pub store_op: u64,
    /// SIMD instructions compiled code does not do itself.
    pub simd: u64,
    /// Where compiled code jumps to leave with a trap (code in ecx).
    pub trap_exit: u64,
}

struct Ctl {
    /// Where a branch to this label goes.
    target: Label,
    /// Bound at the end of an if's then-branch (to its else).
    else_label: Option<Label>,
    is_loop: bool,
    /// Values a branch carries (a loop's: its parameters).
    branch_arity: usize,
    /// Which of them are v128 (moved as two quadwords; the rest as one).
    branch_vec: Vec<bool>,
    /// Values the construct leaves when it ends.
    end_arity: usize,
    /// Operand-stack height when it was entered, below its parameters.
    height: usize,
    /// Its parameters (an else branch starts with them on the stack again).
    params: usize,
    /// Was the code that opened it reachable?
    live_at_start: bool,
}

pub struct Compiled {
    pub code: Vec<u8>,
}

/// Compiles `code` (a function of `module`) or says why not.
/// Whether a module's types, globals or tables mention the `any` hierarchy: a
/// value of it crossing into compiled code would lose which hierarchy it is in.
fn uses_gc(store: &Store, module: &ModuleInst) -> bool {
    use crate::module::{HeapType, ValType};
    let gc = |t: &ValType| match t {
        ValType::Ref(r) => r.heap.top_in(store) == HeapType::Any,
        _ => false,
    };
    module
        .types
        .iter()
        .any(|ft| ft.params.iter().chain(&ft.results).any(gc))
        || module
            .globals
            .iter()
            .any(|&g| gc(&store.globals[g as usize].ty.ty))
        || module
            .tables
            .iter()
            .any(|&t| gc(&store.tables[t as usize].ty))
}

pub fn compile(
    store: &Store,
    module: &ModuleInst,
    func: &Func,
    params: usize,
    results: usize,
    hp: &Helpers,
) -> Result<Compiled, String> {
    if uses_gc(store, module) {
        return Err("modules with garbage-collected types are left to the interpreter".into());
    }
    let mut a = Asm::new();
    let nlocals = params + func.locals.len();
    let slot = |i: usize| -> Mem { mem(RBX, (SLOT * i) as i32) };
    let stack = |h: usize| slot(nlocals + h);
    // Which slots hold a v128: moves are sized by type, since a 16-byte load of a
    // slot just written with 8 bytes would stall the CPU's store forwarding.
    let is_vec = |ts: &[crate::module::ValType]| -> Vec<bool> {
        ts.iter()
            .map(|t| *t == crate::module::ValType::V128)
            .collect()
    };
    let fty = &module.types[func.type_idx as usize];
    let local_vec: Vec<bool> = is_vec(&fty.params)
        .into_iter()
        .chain(is_vec(&func.locals))
        .collect();
    let result_vec = is_vec(&fty.results);
    if nlocals + 1 > 1 << 20 {
        return Err("too many locals".into());
    }
    // Native code reaches memory 0 through r14/r13 with 32-bit addresses; a
    // module with more memories, or 64-bit memories or tables, is interpreted.
    if module.memories.len() > 1
        || module
            .memories
            .iter()
            .any(|&m| store.memories[m as usize].is64)
        || module.tables.iter().any(|&t| store.tables[t as usize].is64)
    {
        return Err("multi-memory and 64-bit memories are left to the interpreter".into());
    }

    // Shared trap stubs.
    let traps: Vec<(TrapCode, Label)> = [
        TrapCode::Unreachable,
        TrapCode::DivByZero,
        TrapCode::Overflow,
        TrapCode::OutOfBounds,
        TrapCode::Exhausted,
        TrapCode::Helper,
    ]
    .iter()
    .map(|&t| (t, a.label()))
    .collect();
    let trap = |t: TrapCode| traps.iter().find(|x| x.0 == t).unwrap().1;

    // ---- prologue ----
    a.alu_ri(true, 5, RSP, 8); // sub rsp, 8: keep calls 16-byte aligned
    a.load64(RAX, mem(R15, ctx_off::DEPTH));
    a.alu_ri(true, 0, RAX, 1);
    a.store64(mem(R15, ctx_off::DEPTH), RAX);
    a.alu_rm(true, 7, RAX, mem(R15, ctx_off::DEPTH_LIMIT));
    a.jcc(Cond::A, trap(TrapCode::Exhausted));
    // The frame must fit in the value stack: lea rax, [rbx + 8*frame]; cmp rax, end.
    let frame_at = a.code.len() + 3; // the disp32 of the lea below, patched at the end
    a.lea(RAX, mem(RBX, 0x7fff_0000));
    a.alu_rm(true, 7, RAX, mem(R15, ctx_off::VSTACK_END));
    a.jcc(Cond::A, trap(TrapCode::Exhausted));
    if !func.locals.is_empty() {
        a.alu_rr(false, 6, RAX, RAX); // xor eax, eax
        for i in params..nlocals {
            a.store64(slot(i), RAX);
            if func.locals[i - params] == crate::module::ValType::V128 {
                a.store64(mem(RBX, (SLOT * i + 8) as i32), RAX);
            }
        }
    }

    let epilogue = a.label();
    let mut ctl: Vec<Ctl> = vec![Ctl {
        target: epilogue,
        else_label: None,
        is_loop: false,
        branch_arity: results,
        branch_vec: result_vec.clone(),
        end_arity: results,
        height: 0,
        params: 0,
        live_at_start: true,
    }];
    let mut h = 0usize; // operand-stack height
    let mut max_h = 0usize;
    let mut live = true;
    let reload_mem = |a: &mut Asm| {
        a.load64(R14, mem(R15, ctx_off::MEM_BASE));
        a.load64(R13, mem(R15, ctx_off::MEM_LEN));
    };
    // Moves one value between slots (byte offsets from rbx): a quadword, or a
    // whole 16-byte slot for a v128 (always written whole, so loads match stores).
    fn mov_slot(a: &mut Asm, from: usize, to: usize, vec: bool) {
        if vec {
            a.movups_load(0, mem(RBX, from as i32));
            a.movups_store(mem(RBX, to as i32), 0);
        } else {
            a.load64(RAX, mem(RBX, from as i32));
            a.store64(mem(RBX, to as i32), RAX);
        }
    }
    // Copies the values `vec` describes from operand height `from` to `to`.
    fn copy(a: &mut Asm, nlocals: usize, from: usize, to: usize, vec: &[bool]) {
        if from == to {
            return;
        }
        for (k, &v) in vec.iter().enumerate() {
            mov_slot(a, SLOT * (nlocals + from + k), SLOT * (nlocals + to + k), v);
        }
    }
    // A branch to label `depth` from height `h`: move the carried values, then jump.
    let branch = |a: &mut Asm, ctl: &[Ctl], depth: u32, h: usize| {
        let c = &ctl[ctl.len() - 1 - depth as usize];
        if ctl.len() - 1 == depth as usize {
            // The function's own label: return.
            for (k, &v) in c.branch_vec.iter().enumerate() {
                mov_slot(a, SLOT * (nlocals + h - c.branch_arity + k), SLOT * k, v);
            }
            a.jmp(epilogue);
        } else {
            copy(a, nlocals, h - c.branch_arity, c.height, &c.branch_vec);
            a.jmp(c.target);
        }
    };
    let call_helper = |a: &mut Asm, addr: u64| {
        a.mov_imm(RAX, addr);
        a.call_r(RAX);
    };
    let checked = |a: &mut Asm| {
        a.test_rr(false, RAX, RAX);
        a.jcc(Cond::NE, trap(TrapCode::Helper));
    };

    reload_mem(&mut a);
    let types = &module.types;
    for ins in &func.body {
        use Instr::*;
        // Dead code (after a branch) is skipped, but its blocks still nest.
        if !live {
            match ins {
                Block { ty, .. } | Loop { ty, .. } | If { ty, .. } => {
                    let l = a.label();
                    let n = block_arity(ty, types);
                    // (Heights in dead code are never used for moves; only nesting matters.)
                    ctl.push(Ctl {
                        target: l,
                        else_label: None,
                        is_loop: matches!(ins, Loop { .. }),
                        branch_arity: 0,
                        branch_vec: Vec::new(),
                        end_arity: n,
                        height: h,
                        params: 0,
                        live_at_start: false,
                    });
                    continue;
                }
                Else { .. } => {}
                End => {}
                _ => continue,
            }
        }
        match ins {
            // Tail calls run in the interpreter, which can replace a frame.
            ReturnCall(_) | ReturnCallIndirect(..) | ReturnCallRef(_) => {
                return Err("tail calls are left to the interpreter".into())
            }
            // Atomics run in the interpreter, where a wait can block its thread.
            Atomic(..) | AtomicFence => {
                return Err("atomic instructions are left to the interpreter".into())
            }
            // Typed function references run in the interpreter, for now.
            // So do exceptions: the interpreter unwinds to their handlers.
            RefEq | StructNew(_) | StructNewDefault(_) | StructGet(..) | StructSet(..)
            | ArrayNew(_) | ArrayNewDefault(_) | ArrayNewFixed(..) | ArrayNewData(..)
            | ArrayNewElem(..) | ArrayGet(..) | ArraySet(_) | ArrayLen | ArrayFill(_)
            | ArrayCopy(..) | ArrayInitData(..) | ArrayInitElem(..) | RefTest(_) | RefCast(_)
            | BrOnCast(..) | BrOnCastFail(..) | AnyConvertExtern | ExternConvertAny | RefI31
            | I31Get(_) => return Err("garbage collection is left to the interpreter".into()),
            TryTable { .. } | Throw(_) | ThrowRef => {
                return Err("exception handling is left to the interpreter".into())
            }
            CallRef(_) | RefAsNonNull | BrOnNull(_) | BrOnNonNull(_) => {
                return Err("typed function references are left to the interpreter".into())
            }
            Unreachable => {
                a.jmp(trap(TrapCode::Unreachable));
                live = false;
            }
            Nop => {}
            Block { ty, .. } => {
                // A block's parameters stay in their slots, inside it.
                let (np, n) = ty.arity(types);
                let l = a.label();
                ctl.push(Ctl {
                    target: l,
                    else_label: None,
                    is_loop: false,
                    branch_arity: n,
                    branch_vec: is_vec(&ty.sig(types).1),
                    end_arity: n,
                    height: h - np,
                    params: np,
                    live_at_start: true,
                });
            }
            Loop { ty, .. } => {
                // A branch back to a loop carries its parameters.
                let (np, n) = ty.arity(types);
                let l = a.label();
                a.bind(l);
                ctl.push(Ctl {
                    target: l,
                    else_label: None,
                    is_loop: true,
                    branch_arity: np,
                    branch_vec: is_vec(&ty.sig(types).0),
                    end_arity: n,
                    height: h - np,
                    params: np,
                    live_at_start: true,
                });
            }
            If { ty, .. } => {
                h -= 1;
                a.load32(RAX, stack(h));
                a.test_rr(false, RAX, RAX);
                let els = a.label();
                a.jcc(Cond::E, els);
                // The else branch finds the parameters untouched: the then branch did not run.
                let (np, n) = ty.arity(types);
                let end = a.label();
                ctl.push(Ctl {
                    target: end,
                    else_label: Some(els),
                    is_loop: false,
                    branch_arity: n,
                    branch_vec: is_vec(&ty.sig(types).1),
                    end_arity: n,
                    height: h - np,
                    params: np,
                    live_at_start: true,
                });
            }
            Else { .. } => {
                let c = ctl.last_mut().unwrap();
                if live {
                    a.jmp(c.target);
                }
                if let Some(e) = c.else_label.take() {
                    a.bind(e);
                }
                h = c.height + c.params;
                live = c.live_at_start;
            }
            End => {
                let c = ctl.pop().unwrap();
                if ctl.is_empty() {
                    // The function's own end: its label is the epilogue, bound below,
                    // after the results are moved down (if this point is reachable).
                    break;
                }
                if let Some(e) = c.else_label {
                    a.bind(e); // an if with no else falls through here
                }
                if !c.is_loop {
                    a.bind(c.target);
                }
                h = c.height + c.end_arity;
                live = c.live_at_start;
            }
            Br(d) => {
                branch(&mut a, &ctl, *d, h);
                live = false;
            }
            BrIf(d) => {
                h -= 1;
                a.load32(RAX, stack(h));
                a.test_rr(false, RAX, RAX);
                let skip = a.label();
                a.jcc(Cond::E, skip);
                branch(&mut a, &ctl, *d, h);
                a.bind(skip);
            }
            BrTable(ls, default) => {
                h -= 1;
                a.load32(RCX, stack(h));
                let mut stubs = Vec::new();
                for (i, &d) in ls.iter().enumerate() {
                    let l = a.label();
                    a.alu_ri(false, 7, RCX, i as i32);
                    a.jcc(Cond::E, l);
                    stubs.push((l, d));
                }
                branch(&mut a, &ctl, *default, h);
                for (l, d) in stubs {
                    a.bind(l);
                    branch(&mut a, &ctl, d, h);
                }
                live = false;
            }
            Return => {
                branch(&mut a, &ctl, (ctl.len() - 1) as u32, h);
                live = false;
            }
            Call(x) => {
                let addr = module.funcs[*x as usize];
                let f = &store.funcs[addr as usize];
                let (np, nr) = (f.ty().params.len(), f.ty().results.len());
                let base = h - np;
                let same_instance = matches!(f, FuncInst::Wasm { module: m, .. } if core::ptr::eq(m.as_ref(), module));
                let done = a.label();
                if same_instance {
                    // Compiled already? Call it directly; else through the helper.
                    let slow = a.label();
                    a.load64(RAX, mem(R15, ctx_off::CODE_TABLE));
                    a.load64(RAX, mem(RAX, (8 * addr) as i32));
                    a.test_rr(true, RAX, RAX);
                    a.jcc(Cond::E, slow);
                    a.lea(RBX, stack(base));
                    a.call_r(RAX);
                    a.lea(RBX, mem(RBX, -((SLOT * (nlocals + base)) as i32)));
                    a.jmp(done);
                    a.bind(slow);
                }
                a.mov_rr(true, RDI, R15);
                a.mov_imm(RSI, addr as u64);
                a.lea(RDX, stack(base));
                call_helper(&mut a, hp.call);
                checked(&mut a);
                a.bind(done);
                reload_mem(&mut a);
                h = base + nr;
            }
            CallIndirect(t, x) => {
                let ty = &types[*t as usize];
                let base = h - 1 - ty.params.len();
                a.mov_rr(true, RDI, R15);
                a.mov_imm(RSI, *t as u64 | (*x as u64) << 32);
                a.lea(RDX, stack(base));
                a.mov_imm(RCX, module as *const ModuleInst as u64);
                call_helper(&mut a, hp.call_indirect);
                checked(&mut a);
                reload_mem(&mut a);
                h = base + ty.results.len();
            }
            Drop => h -= 1,
            Select | SelectT(_) => {
                a.load32(RAX, stack(h - 1));
                a.test_rr(false, RAX, RAX);
                let keep = a.label();
                a.jcc(Cond::NE, keep);
                // The operands' type is not tracked here: move the whole slot.
                copy(&mut a, nlocals, h - 2, h - 3, &[true]);
                a.bind(keep);
                h -= 2;
            }
            LocalGet(x) => {
                let x = *x as usize;
                mov_slot(&mut a, SLOT * x, SLOT * (nlocals + h), local_vec[x]);
                h += 1;
            }
            LocalSet(x) => {
                h -= 1;
                let x = *x as usize;
                mov_slot(&mut a, SLOT * (nlocals + h), SLOT * x, local_vec[x]);
            }
            LocalTee(x) => {
                let x = *x as usize;
                mov_slot(&mut a, SLOT * (nlocals + h - 1), SLOT * x, local_vec[x]);
            }
            GlobalGet(x) | GlobalSet(x) => {
                let set = matches!(ins, GlobalSet(_));
                if set {
                    h -= 1;
                }
                a.mov_rr(true, RDI, R15);
                a.mov_imm(RSI, module.globals[*x as usize] as u64);
                a.lea(RDX, stack(h));
                call_helper(&mut a, if set { hp.global_set } else { hp.global_get });
                if !set {
                    h += 1;
                }
            }
            Load(op, arg) => {
                let m = mem_op(*op).unwrap();
                address(
                    &mut a,
                    stack(h - 1),
                    arg.offset as u32,
                    m.bytes,
                    trap(TrapCode::OutOfBounds),
                );
                let at = mem_idx(R14, RAX, 0);
                match op {
                    0x28 | 0x2a | 0x35 => a.load32(RCX, at),
                    0x29 | 0x2b => a.load64(RCX, at),
                    0x2c => a.load8s(false, RCX, at),
                    0x2d | 0x31 => a.load8u(RCX, at),
                    0x2e => a.load16s(false, RCX, at),
                    0x2f | 0x33 => a.load16u(RCX, at),
                    0x30 => a.load8s(true, RCX, at),
                    0x32 => a.load16s(true, RCX, at),
                    0x34 => a.load32s(RCX, at),
                    _ => return Err(format!("load opcode {op:#x}")),
                }
                if matches!(op, 0x2c | 0x2e) {
                    a.mov_rr(false, RCX, RCX); // an i32 result: clear the upper half
                }
                a.store64(stack(h - 1), RCX);
            }
            Store(op, arg) => {
                let m = mem_op(*op).unwrap();
                address(
                    &mut a,
                    stack(h - 2),
                    arg.offset as u32,
                    m.bytes,
                    trap(TrapCode::OutOfBounds),
                );
                a.load64(RCX, stack(h - 1));
                let at = mem_idx(R14, RAX, 0);
                match m.bytes {
                    1 => a.store8(at, RCX),
                    2 => a.store16(at, RCX),
                    4 => a.store32(at, RCX),
                    _ => a.store64(at, RCX),
                }
                h -= 2;
            }
            MemorySize(_) => {
                a.mov_rr(true, RAX, R13);
                a.mov_imm(RCX, 16);
                a.shift_cl(true, 5, RAX);
                a.store64(stack(h), RAX);
                h += 1;
            }
            MemoryGrow(_) => {
                a.mov_rr(true, RDI, R15);
                a.mov_imm(RSI, module.memories[0] as u64);
                a.lea(RDX, stack(h - 1));
                call_helper(&mut a, hp.memory_grow);
                reload_mem(&mut a);
            }
            I32Const(v) => {
                a.mov_imm(RAX, *v as u32 as u64);
                a.store64(stack(h), RAX);
                h += 1;
            }
            I64Const(v) => {
                a.mov_imm(RAX, *v as u64);
                a.store64(stack(h), RAX);
                h += 1;
            }
            F32Const(v) => {
                a.mov_imm(RAX, *v as u64);
                a.store64(stack(h), RAX);
                h += 1;
            }
            F64Const(v) => {
                a.mov_imm(RAX, *v);
                a.store64(stack(h), RAX);
                h += 1;
            }
            // Refused before code generation (see above).
            // References are the store address plus one, so null is 0 (see to_bits).
            RefNull(_) => {
                a.mov_imm(RAX, 0);
                a.store64(stack(h), RAX);
                h += 1;
            }
            RefIsNull => {
                a.load64(RAX, stack(h - 1));
                a.test_rr(true, RAX, RAX);
                let nonnull = a.label();
                let done = a.label();
                a.jcc(Cond::NE, nonnull);
                a.mov_imm(RAX, 1);
                a.jmp(done);
                a.bind(nonnull);
                a.mov_imm(RAX, 0);
                a.bind(done);
                a.store64(stack(h - 1), RAX);
            }
            RefFunc(f) => {
                a.mov_imm(RAX, module.funcs[*f as usize] as u64 + 1);
                a.store64(stack(h), RAX);
                h += 1;
            }
            V128Const(b) => {
                // Built in xmm0 from two quadwords, then stored whole.
                let x = u128::from_le_bytes(*b);
                a.mov_imm(RAX, x as u64);
                a.movq_from_gpr(0, RAX);
                a.mov_imm(RAX, (x >> 64) as u64);
                a.movq_from_gpr(1, RAX);
                a.sse_rr(Some(0x66), 0x6c, 0, 1); // punpcklqdq xmm0, xmm1
                a.movups_store(stack(h), 0);
                h += 1;
            }
            SimdMem(op @ (0x00 | 0x0b), arg) => {
                // v128.load / v128.store: 16 bytes at a checked address.
                let at_addr = if *op == 0 { h - 1 } else { h - 2 };
                address(
                    &mut a,
                    stack(at_addr),
                    arg.offset as u32,
                    16,
                    trap(TrapCode::OutOfBounds),
                );
                let at = mem_idx(R14, RAX, 0);
                if *op == 0 {
                    a.movups_load(0, at);
                    a.movups_store(stack(h - 1), 0);
                } else {
                    a.movups_load(0, stack(h - 1));
                    a.movups_store(at, 0);
                    h -= 2;
                }
            }
            Simd(op) if native_simd(&mut a, *op, stack(h.saturating_sub(2)), stack(h - 1)) => {
                h = h + 1 - crate::simd::arity(ins).0;
            }
            SimdLane(op, l)
                if native_lane(
                    &mut a,
                    *op,
                    *l as i32,
                    stack(h.saturating_sub(2)),
                    stack(h - 1),
                ) =>
            {
                h = h + 1 - crate::simd::arity(ins).0;
            }
            Shuffle(_) | SimdMem(..) | SimdMemLane(..) | SimdLane(..) | Simd(_) => {
                // Through the interpreter's own code (simd::exec_instr), on the slots.
                let (pops, pushes) = crate::simd::arity(ins);
                let base = h - pops;
                a.mov_rr(true, RDI, R15);
                a.mov_imm(RSI, ins as *const Instr as u64);
                a.lea(RDX, stack(base));
                call_helper(&mut a, hp.simd);
                checked(&mut a);
                h = base + pushes;
            }
            TruncSat(_) | TableGet(_) | TableSet(_) | TableSize(_) | TableGrow(_)
            | TableFill(_) | TableCopy(..) | TableInit(..) | ElemDrop(_) | MemoryInit(..)
            | DataDrop(_) | MemoryCopy(..) | MemoryFill(_) => {
                let (pops, pushes) = store_op_arity(ins);
                let base = h - pops;
                a.mov_rr(true, RDI, R15);
                a.mov_imm(RSI, ins as *const Instr as u64);
                a.lea(RDX, stack(base));
                a.mov_imm(RCX, module as *const ModuleInst as u64);
                call_helper(&mut a, hp.store_op);
                checked(&mut a);
                reload_mem(&mut a);
                h = base + pushes;
            }
            Num(op) => {
                let info = num_op(*op).ok_or("unknown numeric op")?;
                let n = info.params.len();
                if !native_num(&mut a, *op, stack(h - n), stack(h - 1), &trap) {
                    a.mov_rr(true, RDI, R15);
                    a.mov_imm(RSI, *op as u64);
                    a.lea(RDX, stack(h - n));
                    call_helper(&mut a, hp.num);
                    checked(&mut a);
                }
                h = h - n + 1;
            }
        }
        max_h = max_h.max(h + 1);
    }

    // The function's end, reached by falling off it: results are on top of the stack.
    if live {
        let r = results;
        for (k, &v) in result_vec.iter().enumerate() {
            mov_slot(&mut a, SLOT * (nlocals + h - r + k), SLOT * k, v);
        }
    }
    a.bind(epilogue);
    a.load64(RAX, mem(R15, ctx_off::DEPTH));
    a.alu_ri(true, 5, RAX, 1);
    a.store64(mem(R15, ctx_off::DEPTH), RAX);
    a.alu_ri(true, 0, RSP, 8);
    a.ret();

    // Trap stubs: the code in ecx, then the shared exit.
    for (t, l) in &traps {
        a.bind(*l);
        a.mov_imm(RCX, *t as u64);
        a.mov_imm(RAX, hp.trap_exit);
        a.jmp_r(RAX);
    }
    let mut code = a.finish();
    let frame = (SLOT * (nlocals + max_h + 2)) as i32;
    code[frame_at..frame_at + 4].copy_from_slice(&frame.to_le_bytes());
    Ok(Compiled { code })
}

/// Operands taken and results left by the instructions compiled as a call to helper_store_op.
fn store_op_arity(ins: &Instr) -> (usize, usize) {
    use Instr::*;
    match ins {
        TruncSat(_) | TableGet(_) => (1, 1),
        TableSet(_) => (2, 0),
        TableSize(_) => (0, 1),
        TableGrow(_) => (2, 1),
        ElemDrop(_) | DataDrop(_) => (0, 0),
        _ => (3, 0), // fill, copy, init
    }
}

fn block_arity(ty: &BlockType, types: &[crate::module::FuncType]) -> usize {
    ty.arity(types).1
}

/// rax = the effective address of an access of `bytes` at the i32 in `at` plus
/// `offset`, after checking it fits in memory (r13 = its length).
fn address(a: &mut Asm, at: Mem, offset: u32, bytes: u32, oob: Label) {
    a.load32(RAX, at); // zero-extends: the address is unsigned
    if offset != 0 {
        a.mov_imm(RCX, offset as u64);
        a.alu_rr(true, 0, RAX, RCX);
    }
    a.lea(RCX, mem(RAX, bytes as i32));
    a.alu_rr(true, 7, RCX, R13);
    a.jcc(Cond::A, oob);
}

/// Emits a SIMD instruction natively with SSE2, if it is one done here. A
/// two-operand one has them at `first` and `last` (one-operand: at `last`);
/// the result goes to the first operand's slot. Operands are loaded with movups
/// and combined register to register, so slots need no alignment.
fn native_simd(a: &mut Asm, op: u16, first: Mem, last: Mem) -> bool {
    use crate::simd::{simd_op, Kind};
    let kind = simd_op(op as u32).unwrap().kind;
    // (prefix, opcode, operands swapped, cmpps/cmppd predicate)
    let p = Some(0x66);
    let binary: Option<(Option<u8>, u8, bool, Option<u8>)> = match op {
        0x4e => Some((p, 0xdb, false, None)), // pand
        0x4f => Some((p, 0xdf, true, None)),  // pandn: ~b & a
        0x50 => Some((p, 0xeb, false, None)), // por
        0x51 => Some((p, 0xef, false, None)), // pxor
        0x6e => Some((p, 0xfc, false, None)), // paddb
        0x8e => Some((p, 0xfd, false, None)), // paddw
        0xae => Some((p, 0xfe, false, None)), // paddd
        0xce => Some((p, 0xd4, false, None)), // paddq
        0x71 => Some((p, 0xf8, false, None)), // psubb
        0x91 => Some((p, 0xf9, false, None)), // psubw
        0xb1 => Some((p, 0xfa, false, None)), // psubd
        0xd1 => Some((p, 0xfb, false, None)), // psubq
        0x95 => Some((p, 0xd5, false, None)), // pmullw
        0x6f => Some((p, 0xec, false, None)), // paddsb
        0x70 => Some((p, 0xdc, false, None)), // paddusb
        0x72 => Some((p, 0xe8, false, None)), // psubsb
        0x73 => Some((p, 0xd8, false, None)), // psubusb
        0x8f => Some((p, 0xed, false, None)), // paddsw
        0x90 => Some((p, 0xdd, false, None)), // paddusw
        0x92 => Some((p, 0xe9, false, None)), // psubsw
        0x93 => Some((p, 0xd9, false, None)), // psubusw
        0x77 => Some((p, 0xda, false, None)), // pminub
        0x79 => Some((p, 0xde, false, None)), // pmaxub
        0x96 => Some((p, 0xea, false, None)), // pminsw
        0x98 => Some((p, 0xee, false, None)), // pmaxsw
        0x7b => Some((p, 0xe0, false, None)), // pavgb
        0x9b => Some((p, 0xe3, false, None)), // pavgw
        0x23 => Some((p, 0x74, false, None)), // pcmpeqb
        0x2d => Some((p, 0x75, false, None)), // pcmpeqw
        0x37 => Some((p, 0x76, false, None)), // pcmpeqd
        0x27 => Some((p, 0x64, false, None)), // pcmpgtb
        0x31 => Some((p, 0x65, false, None)), // pcmpgtw
        0x3b => Some((p, 0x66, false, None)), // pcmpgtd
        0x25 => Some((p, 0x64, true, None)),  // lt_s: b > a
        0x2f => Some((p, 0x65, true, None)),
        0x39 => Some((p, 0x66, true, None)),
        0xe4 => Some((None, 0x58, false, None)), // addps
        0xe5 => Some((None, 0x5c, false, None)), // subps
        0xe6 => Some((None, 0x59, false, None)), // mulps
        0xe7 => Some((None, 0x5e, false, None)), // divps
        0xf0 => Some((p, 0x58, false, None)),    // addpd
        0xf1 => Some((p, 0x5c, false, None)),    // subpd
        0xf2 => Some((p, 0x59, false, None)),    // mulpd
        0xf3 => Some((p, 0x5e, false, None)),    // divpd
        // cmpps/cmppd: eq 0, lt 1, le 2, neq 4; gt and ge swap lt and le.
        // f32x4 is 0x41..=0x46, f64x2 0x47..=0x4c.
        0x41..=0x4c => {
            let pre = if op >= 0x47 { p } else { None };
            let (pred, swap) = match (op - 0x41) % 6 {
                0 => (0, false),
                1 => (4, false),
                2 => (1, false),
                3 => (1, true),
                4 => (2, false),
                _ => (2, true),
            };
            Some((pre, 0xc2, swap, Some(pred)))
        }
        _ => None,
    };
    if let Some((pre, opc, swap, imm)) = binary {
        let (x, y) = if swap { (last, first) } else { (first, last) };
        a.movups_load(0, x);
        a.movups_load(1, y);
        match imm {
            Some(i) => a.sse_rr_imm(pre, opc, 0, 1, i),
            None => a.sse_rr(pre, opc, 0, 1),
        }
        a.movups_store(first, 0);
        return true;
    }
    match (op, kind) {
        // v128.not: xor with all ones.
        (0x4d, _) => {
            a.movups_load(0, last);
            a.sse_rr(p, 0x76, 1, 1); // pcmpeqd xmm1, xmm1
            a.sse_rr(p, 0xef, 0, 1);
            a.movups_store(last, 0);
            true
        }
        // v128.bitselect(v1, v2, c) = v2 ^ ((v1 ^ v2) & c); operands at last-2, last-1, last.
        (0x52, _) => {
            let (v1, v2, c) = (
                Mem {
                    disp: last.disp - 2 * SLOT as i32,
                    ..last
                },
                first,
                last,
            );
            a.movups_load(0, v1);
            a.movups_load(1, v2);
            a.movups_load(2, c);
            a.sse_rr(p, 0xef, 0, 1); // v1 ^ v2
            a.sse_rr(p, 0xdb, 0, 2); // & c
            a.sse_rr(p, 0xef, 0, 1); // ^ v2
            a.movups_store(v1, 0);
            true
        }
        // 32-bit splats: movd, then pshufd 0; 64-bit: movq, then punpcklqdq.
        (0x11 | 0x13, Kind::Splat(_)) => {
            a.movd_load(0, last);
            a.sse_rr_imm(p, 0x70, 0, 0, 0);
            a.movups_store(last, 0);
            true
        }
        (0x12 | 0x14, Kind::Splat(_)) => {
            a.movq_load(0, last);
            a.sse_rr(p, 0x6c, 0, 0);
            a.movups_store(last, 0);
            true
        }
        _ => false,
    }
}

/// extract_lane / replace_lane natively for 32- and 64-bit lanes and the i8/i16
/// extracts: the lane is at a fixed byte offset in the slot.
fn native_lane(a: &mut Asm, op: u16, l: i32, first: Mem, last: Mem) -> bool {
    let at = |m: Mem, bytes: i32| Mem {
        disp: m.disp + l * bytes,
        ..m
    };
    match op {
        0x15 => a.load8s(false, RAX, at(last, 1)),
        0x16 => a.load8u(RAX, at(last, 1)),
        0x18 => a.load16s(false, RAX, at(last, 2)),
        0x19 => a.load16u(RAX, at(last, 2)),
        0x1b | 0x1f => a.load32(RAX, at(last, 4)),
        0x1d | 0x21 => a.load64(RAX, at(last, 8)),
        // replace: the vector is at `first`, the scalar at `last`.
        0x1c | 0x20 => {
            a.load32(RAX, last);
            a.store32(at(first, 4), RAX);
            return true;
        }
        0x1e | 0x22 => {
            a.load64(RAX, last);
            a.store64(at(first, 8), RAX);
            return true;
        }
        _ => return false,
    }
    if matches!(op, 0x15 | 0x18) {
        a.mov_rr(false, RAX, RAX); // an i32 result: clear the upper half
    }
    a.store64(last, RAX);
    true
}

/// Emits a numeric instruction natively, if it is one of the integer ones done
/// here. Operands are at `first` (and `last`); the result goes to `first`.
fn native_num(
    a: &mut Asm,
    op: u8,
    first: Mem,
    last: Mem,
    trap: &dyn Fn(TrapCode) -> Label,
) -> bool {
    let w64 = |op: u8| (0x50..=0x5a).contains(&op) || (0x79..=0x8a).contains(&op);
    let w = w64(op);
    let ld = |a: &mut Asm, r: u8, m: Mem| if w { a.load64(r, m) } else { a.load32(r, m) };
    let cmp = |a: &mut Asm, c: Cond| {
        ld(a, RAX, first);
        ld(a, RCX, last);
        a.alu_rr(w, 7, RAX, RCX);
        a.setcc(c, RAX);
        a.store64(first, RAX);
    };
    let alu = |a: &mut Asm, group: u8| {
        ld(a, RAX, first);
        ld(a, RCX, last);
        a.alu_rr(w, group, RAX, RCX);
        a.store64(first, RAX);
    };
    let shift = |a: &mut Asm, ext: u8| {
        ld(a, RAX, first);
        ld(a, RCX, last); // the count: x86 masks it to 5 or 6 bits, as WebAssembly does
        a.shift_cl(w, ext, RAX);
        a.store64(first, RAX);
    };
    match op {
        // eqz
        0x45 | 0x50 => {
            ld(a, RAX, first);
            a.test_rr(w, RAX, RAX);
            a.setcc(Cond::E, RAX);
            a.store64(first, RAX);
        }
        0x46 | 0x51 => cmp(a, Cond::E),
        0x47 | 0x52 => cmp(a, Cond::NE),
        0x48 | 0x53 => cmp(a, Cond::L),
        0x49 | 0x54 => cmp(a, Cond::B),
        0x4a | 0x55 => cmp(a, Cond::G),
        0x4b | 0x56 => cmp(a, Cond::A),
        0x4c | 0x57 => cmp(a, Cond::LE),
        0x4d | 0x58 => cmp(a, Cond::BE),
        0x4e | 0x59 => cmp(a, Cond::GE),
        0x4f | 0x5a => cmp(a, Cond::AE),
        0x6a | 0x7c => alu(a, 0), // add
        0x6b | 0x7d => alu(a, 5), // sub
        0x71 | 0x83 => alu(a, 4), // and
        0x72 | 0x84 => alu(a, 1), // or
        0x73 | 0x85 => alu(a, 6), // xor
        0x6c | 0x7e => {
            ld(a, RAX, first);
            ld(a, RCX, last);
            a.imul_rr(w, RAX, RCX);
            a.store64(first, RAX);
        }
        0x74 | 0x86 => shift(a, 4), // shl
        0x75 | 0x87 => shift(a, 7), // shr_s
        0x76 | 0x88 => shift(a, 5), // shr_u
        0x77 | 0x89 => shift(a, 0), // rotl
        0x78 | 0x8a => shift(a, 1), // rotr
        // div_s, div_u, rem_s, rem_u: x86 faults where WebAssembly traps, so check first.
        0x6d..=0x70 | 0x7f..=0x82 => {
            let k = if w { op - 0x7f } else { op - 0x6d }; // 0 div_s, 1 div_u, 2 rem_s, 3 rem_u
            ld(a, RAX, first);
            ld(a, RCX, last);
            a.test_rr(w, RCX, RCX);
            a.jcc(Cond::E, trap(TrapCode::DivByZero));
            let done = a.label();
            if k == 0 || k == 2 {
                // MIN / -1 overflows (div_s traps; rem_s is 0).
                let normal = a.label();
                a.alu_ri(w, 7, RCX, -1);
                a.jcc(Cond::NE, normal);
                if k == 0 {
                    if w {
                        a.mov_imm(RDX, i64::MIN as u64);
                    } else {
                        a.mov_imm(RDX, i32::MIN as u32 as u64);
                    }
                    a.alu_rr(w, 7, RAX, RDX);
                    a.jcc(Cond::E, trap(TrapCode::Overflow));
                    a.group3(w, 3, RAX); // x / -1 = -x
                    if !w {
                        a.mov_rr(false, RAX, RAX);
                    }
                } else {
                    a.alu_rr(false, 6, RAX, RAX); // x % -1 = 0
                }
                a.store64(first, RAX);
                a.jmp(done);
                a.bind(normal);
                a.cdq(w);
                a.group3(w, 7, RCX); // idiv
            } else {
                a.alu_rr(false, 6, RDX, RDX);
                a.group3(w, 6, RCX); // div
            }
            if k >= 2 {
                a.mov_rr(w, RAX, RDX); // the remainder
            }
            if !w {
                a.mov_rr(false, RAX, RAX);
            }
            a.store64(first, RAX);
            a.bind(done);
        }
        // i32.wrap_i64
        0xa7 => {
            a.load32(RAX, first);
            a.store64(first, RAX);
        }
        // i64.extend_i32_s
        0xac => {
            a.load32(RAX, first);
            a.movsxd(RAX, RAX);
            a.store64(first, RAX);
        }
        // i64.extend_i32_u: already zero-extended in its slot
        0xad => {}
        // reinterpretations: the same bits
        0xbc..=0xbf => {}
        // f32 and f64 add, sub, mul, div: SSE rounds exactly as IEEE 754 (and
        // WebAssembly) does; a NaN result is a quiet NaN, as the spec allows.
        0x92..=0x95 | 0xa0..=0xa3 => {
            let double = op >= 0xa0;
            let sse = [0x58, 0x5c, 0x59, 0x5e][(op - if double { 0xa0 } else { 0x92 }) as usize];
            if double {
                a.movq_load(0, first);
            } else {
                a.movd_load(0, first);
            }
            a.sse_arith(double, sse, 0, last);
            if double {
                a.movq_to_gpr(RAX, 0);
            } else {
                a.movd_to_gpr(RAX, 0);
            }
            a.store64(first, RAX);
        }
        // Comparisons. ucomis sets ZF, PF and CF; unordered (a NaN) sets all three.
        0x5b..=0x66 => {
            let double = op >= 0x61;
            let k = op - if double { 0x61 } else { 0x5b }; // eq ne lt gt le ge
            let load = |a: &mut Asm, x: u8, m: Mem| {
                if double {
                    a.movq_load(x, m)
                } else {
                    a.movd_load(x, m)
                }
            };
            // lt and le compare the other way round, so a NaN gives false through CF.
            let (l, r) = if k == 2 || k == 4 {
                (last, first)
            } else {
                (first, last)
            };
            load(a, 0, l);
            a.ucomis(double, 0, r);
            match k {
                0 => {
                    a.setcc(Cond::E, RAX);
                    a.setcc(Cond::NP, RCX);
                    a.and32(RAX, RCX);
                }
                1 => {
                    a.setcc(Cond::NE, RAX);
                    a.setcc(Cond::P, RCX);
                    a.or32(RAX, RCX);
                }
                2 | 3 => a.setcc(Cond::A, RAX),
                _ => a.setcc(Cond::AE, RAX),
            }
            a.store64(first, RAX);
        }
        // f64.convert_i32_s, f64.convert_i32_u, f64.convert_i64_s: exact or correctly rounded.
        0xb7..=0xb9 => {
            if op == 0xb9 {
                a.load64(RAX, first);
            } else {
                a.load32(RAX, first);
            }
            // i32_u: the zero-extended value as a 64-bit signed integer is exact.
            a.cvtsi2(true, op != 0xb7, 0, RAX);
            a.movq_to_gpr(RAX, 0);
            a.store64(first, RAX);
        }
        _ => return false,
    }
    true
}
