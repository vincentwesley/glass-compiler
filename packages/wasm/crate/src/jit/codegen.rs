//! Compiles one WebAssembly function to x86-64, in a single pass.
//!
//! Every value has a slot of the JIT's value stack (16 bytes each, so a v128
//! fits): the function's parameters and locals first, then its operand stack.
//! Validation fixes the operand-stack height at every instruction, so each
//! operand's slot is known at compile time. A call's arguments already sit
//! where the callee's first locals go, so the callee's frame starts at them,
//! as in the interpreter.
//!
//! Values stay out of their slots for as long as they can (DECISIONS S41):
//! the compiler tracks each operand as a constant, a local not yet read, a
//! register or the flags of a comparison (`V`), and writes them to their slots
//! (`flush`) only at joins, calls and instructions done on slots. So
//! `(br_if $l (i32.lt_u (local.get $i) (local.get $n)))` with $i and $n in
//! registers is `cmp r12d, ebp; jb $l`. The four most used integer locals
//! live in registers (`PINS`) for the whole function.
//!
//! Each loop head also gets an entry (`Compiled::osr`), where an interpreted
//! call can move into the compiled code mid-loop (DECISIONS S43).
//!
//! Fixed registers: rbx = this frame's slot 0, r15 = the context (Ctx), r14 = linear
//! memory's base and r13 its length (reloaded after anything that can grow or
//! move it). Integer arithmetic, comparisons, locals, memory, branches, calls
//! and tail calls between compiled functions of the same instance and f32/f64 add, sub, mul,
//! div and comparisons are native; everything else (other float operations,
//! conversions, globals, host and indirect calls,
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
use crate::module::{BlockType, Func, Instr, ValType};
use crate::opcodes::{mem_op, num_op};
use crate::runtime::{FuncInst, ModuleInst, Store};

/// The addresses compiled code calls.
pub struct Helpers {
    pub num: u64,
    pub call: u64,
    pub call_indirect: u64,
    /// Resolves return_call_indirect's target (see helper_tail_indirect).
    pub tail_indirect: u64,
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
    /// On-stack replacement: each reachable loop's instruction index, and the
    /// offset of an entry that starts the function at that loop with its
    /// locals and operands already in their slots.
    pub osr: Vec<(usize, usize)>,
}

/// Compiles `code` (a function of `module`) or says why not.
/// Whether a module's types, globals or tables mention the `any` hierarchy: a
/// value of it crossing into compiled code would lose which hierarchy it is in.
fn uses_gc(store: &Store, module: &ModuleInst) -> bool {
    use crate::module::HeapType;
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

/// Where an operand-stack value is while compiling (see the module comment).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum V {
    /// In its own slot.
    Slot,
    /// A constant, as the bits a slot would hold.
    Const(u64),
    /// The value local x has now (read when used).
    Local(u32),
    /// In a register of POOL.
    Reg(u8),
    /// The result of a comparison, still in the flags: only ever on top, and
    /// turned into a 0 or 1 unless the next instruction branches on it.
    Flags(Cond),
}

/// An instruction's second operand: a register, memory or an immediate.
#[derive(Clone, Copy)]
enum Src {
    R(u8),
    M(Mem),
    I(i32),
}

/// Registers that hold operand-stack values. Everything in them is written to
/// its slot before a call or a branch, so they need no saving.
const POOL: [u8; 4] = [RSI, RDI, R8, R9];
/// Registers that hold a function's most used integer locals for all of it,
/// in order of use. r12 and rbp are callee-saved (the function pushes them);
/// r10 and r11 are saved to their local's slot around calls.
const PINS: [u8; 4] = [R12, RBP, R10, R11];

/// The code being written and where every value is.
struct G {
    a: Asm,
    vs: Vec<V>,
    /// The register each local lives in, if any.
    pin: Vec<Option<u8>>,
    local_vec: Vec<bool>,
    nlocals: usize,
}

impl G {
    fn slot(&self, i: usize) -> Mem {
        mem(RBX, (SLOT * i) as i32)
    }
    fn stack(&self, h: usize) -> Mem {
        self.slot(self.nlocals + h)
    }
    fn pinned(&self, x: u32) -> Option<u8> {
        self.pin[x as usize]
    }
    /// Pops a value and the height it was at.
    fn pop(&mut self) -> (V, usize) {
        let v = self.vs.pop().unwrap();
        (v, self.vs.len())
    }
    fn mov_mem(&mut self, from: Mem, to: Mem, vec: bool) {
        if vec {
            self.a.movups_load(0, from);
            self.a.movups_store(to, 0);
        } else {
            self.a.load64(RAX, from);
            self.a.store64(to, RAX);
        }
    }
    /// Writes a value that is not in a slot to memory (clobbers rax, xmm0).
    fn store_val(&mut self, v: V, to: Mem) {
        match v {
            V::Slot => unreachable!("a slot value is moved by its height"),
            V::Const(b) => {
                self.a.mov_imm(RAX, b);
                self.a.store64(to, RAX);
            }
            V::Local(y) => match self.pinned(y) {
                Some(p) => self.a.store64(to, p),
                None => {
                    let from = self.slot(y as usize);
                    self.mov_mem(from, to, self.local_vec[y as usize]);
                }
            },
            V::Reg(r) => self.a.store64(to, r),
            V::Flags(c) => {
                self.a.setcc(c, RAX);
                self.a.store64(to, RAX);
            }
        }
    }
    /// Puts every value in its slot: what branches, calls and the
    /// slot-based code expect. Emits only moves, so the flags survive.
    fn flush(&mut self) {
        for i in 0..self.vs.len() {
            let v = self.vs[i];
            if v != V::Slot {
                let to = self.stack(i);
                self.store_val(v, to);
                self.vs[i] = V::Slot;
            }
        }
    }
    /// Reads of local x still on the stack are made before x changes.
    fn unalias(&mut self, x: u32) {
        for i in 0..self.vs.len() {
            if self.vs[i] == V::Local(x) {
                let to = self.stack(i);
                self.store_val(V::Local(x), to);
                self.vs[i] = V::Slot;
            }
        }
    }
    /// A free POOL register (not in `avoid`), spilling the deepest one if none is.
    fn free_reg(&mut self, avoid: &[u8]) -> u8 {
        for r in POOL {
            if !avoid.contains(&r) && !self.vs.contains(&V::Reg(r)) {
                return r;
            }
        }
        let i = self
            .vs
            .iter()
            .position(|v| matches!(v, V::Reg(r) if !avoid.contains(r)))
            .expect("POOL is larger than an instruction's operands");
        let V::Reg(r) = self.vs[i] else {
            unreachable!()
        };
        let to = self.stack(i);
        self.a.store64(to, r);
        self.vs[i] = V::Slot;
        r
    }
    /// Loads a value (at height idx) into register d; `w` = 64 bits.
    fn load_into(&mut self, d: u8, v: V, idx: usize, w: bool) {
        let ld = |a: &mut Asm, m: Mem| {
            if w {
                a.load64(d, m)
            } else {
                a.load32(d, m)
            }
        };
        match v {
            V::Slot => {
                let m = self.stack(idx);
                ld(&mut self.a, m)
            }
            V::Const(b) => self.a.mov_imm(d, b),
            V::Local(y) => match self.pinned(y) {
                Some(p) => self.a.mov_rr(true, d, p),
                None => {
                    let m = self.slot(y as usize);
                    ld(&mut self.a, m)
                }
            },
            V::Reg(r) => {
                if r != d {
                    self.a.mov_rr(true, d, r)
                }
            }
            V::Flags(c) => self.a.setcc(c, d),
        }
    }
    /// A POOL register holding the value that may be overwritten.
    fn writable_reg(&mut self, v: V, idx: usize, w: bool, avoid: &[u8]) -> u8 {
        if let V::Reg(r) = v {
            return r;
        }
        let d = self.free_reg(avoid);
        self.load_into(d, v, idx, w);
        d
    }
    /// A register holding the value, to read only (`scratch` if it must be loaded).
    fn in_reg(&mut self, v: V, idx: usize, w: bool, scratch: u8) -> u8 {
        match v {
            V::Reg(r) => r,
            V::Local(y) if self.pinned(y).is_some() => self.pinned(y).unwrap(),
            _ => {
                self.load_into(scratch, v, idx, w);
                scratch
            }
        }
    }
    /// The value as a second operand (an immediate if it fits; rcx if it must be loaded).
    fn src(&mut self, v: V, idx: usize, w: bool) -> Src {
        match v {
            V::Reg(r) => Src::R(r),
            V::Local(y) => match self.pinned(y) {
                Some(p) => Src::R(p),
                None => Src::M(self.slot(y as usize)),
            },
            V::Slot => Src::M(self.stack(idx)),
            V::Const(b) if !w || b as i64 == b as i32 as i64 => Src::I(b as i32),
            _ => {
                self.load_into(RCX, v, idx, w);
                Src::R(RCX)
            }
        }
    }
    /// A float operand's memory, if it is in memory.
    fn float_mem(&self, v: V, idx: usize) -> Option<Mem> {
        match v {
            V::Slot => Some(self.stack(idx)),
            V::Local(y) if self.pinned(y).is_none() => Some(self.slot(y as usize)),
            _ => None,
        }
    }
    /// Loads a float operand into xmm register x.
    fn load_xmm(&mut self, x: u8, v: V, idx: usize, double: bool) {
        if let Some(m) = self.float_mem(v, idx) {
            if double {
                self.a.movq_load(x, m);
            } else {
                self.a.movd_load(x, m);
            }
        } else {
            let r = self.in_reg(v, idx, true, RAX);
            self.a.movq_from_gpr(x, r);
        }
    }
    fn alu(&mut self, w: bool, op: u8, d: u8, s: Src) {
        match s {
            Src::R(r) => self.a.alu_rr(w, op, d, r),
            Src::M(m) => self.a.alu_rm(w, op, d, m),
            Src::I(i) => self.a.alu_ri(w, op, d, i),
        }
    }
    /// local.set x to a value popped from height idx.
    fn set_local(&mut self, x: u32, v: V, idx: usize) {
        if v == V::Local(x) {
            return;
        }
        self.unalias(x);
        match self.pinned(x) {
            Some(p) => self.load_into(p, v, idx, true),
            None => {
                let to = self.slot(x as usize);
                match v {
                    V::Slot => {
                        let from = self.stack(idx);
                        self.mov_mem(from, to, self.local_vec[x as usize]);
                    }
                    _ => self.store_val(v, to),
                }
            }
        }
    }
    /// The condition a branch on a popped value takes, with everything else
    /// flushed first (the flush leaves the flags alone).
    fn branch_cond(&mut self, v: V, idx: usize) -> Cond {
        self.flush();
        match v {
            V::Flags(c) => c,
            _ => {
                let r = self.in_reg(v, idx, false, RAX);
                self.a.test_rr(false, r, r);
                Cond::NE
            }
        }
    }
    /// Locals pinned to caller-saved registers go to their slots around a call...
    fn save_pins(&mut self) {
        for i in 0..self.nlocals {
            if let Some(p @ (R10 | R11)) = self.pin[i] {
                let m = self.slot(i);
                self.a.store64(m, p);
            }
        }
    }
    /// ...and come back after it (leaving rax and the flags alone).
    fn restore_pins(&mut self) {
        for i in 0..self.nlocals {
            if let Some(p @ (R10 | R11)) = self.pin[i] {
                let m = self.slot(i);
                self.a.load64(p, m);
            }
        }
    }
    fn call_helper(&mut self, addr: u64) {
        self.save_pins();
        self.a.mov_imm(RAX, addr);
        self.a.call_r(RAX);
        self.restore_pins();
    }

    /// Integer instructions done on registers. Returns None for the others,
    /// or whether the next instruction (a local.set) was done too.
    fn num(&mut self, op: u8, next: Option<&Instr>) -> Option<bool> {
        let w = (0x50..=0x5a).contains(&op) || (0x79..=0x8a).contains(&op);
        let reg_of = |v: V| match v {
            V::Reg(r) => [r],
            _ => [RAX],
        };
        match op {
            0x45 | 0x50 => {
                let (v, i) = self.pop();
                if let V::Flags(c) = v {
                    self.vs.push(V::Flags(c.invert()));
                } else {
                    let r = self.in_reg(v, i, w, RAX);
                    self.a.test_rr(w, r, r);
                    self.vs.push(V::Flags(Cond::E));
                }
            }
            0x46..=0x4f | 0x51..=0x5a => {
                use Cond::*;
                let k = op - if w { 0x51 } else { 0x46 };
                let c = [E, NE, L, B, G, A, LE, BE, GE, AE][k as usize];
                let (b, ib) = self.pop();
                let (a, ia) = self.pop();
                let ra = self.in_reg(a, ia, w, RAX);
                let s = self.src(b, ib, w);
                self.alu(w, 7, ra, s);
                self.vs.push(V::Flags(c));
            }
            0x6a | 0x6b | 0x71 | 0x72 | 0x73 | 0x7c | 0x7d | 0x83 | 0x84 | 0x85 => {
                let group = match op {
                    0x6a | 0x7c => 0,
                    0x6b | 0x7d => 5,
                    0x71 | 0x83 => 4,
                    0x72 | 0x84 => 1,
                    _ => 6,
                };
                let (b, ib) = self.pop();
                let (a, ia) = self.pop();
                // x = x op y, with x in a register: one instruction.
                if let (Some(Instr::LocalSet(y)), V::Local(x)) = (next, a) {
                    if *y == x {
                        if let Some(p) = self.pinned(x) {
                            self.unalias(x);
                            let s = self.src(b, ib, w);
                            self.alu(w, group, p, s);
                            return Some(true);
                        }
                    }
                }
                let d = self.writable_reg(a, ia, w, &reg_of(b));
                let s = self.src(b, ib, w);
                self.alu(w, group, d, s);
                self.vs.push(V::Reg(d));
            }
            0x6c | 0x7e => {
                let (b, ib) = self.pop();
                let (a, ia) = self.pop();
                let d = self.writable_reg(a, ia, w, &reg_of(b));
                let rb = self.in_reg(b, ib, w, RCX);
                self.a.imul_rr(w, d, rb);
                self.vs.push(V::Reg(d));
            }
            0x74..=0x78 | 0x86..=0x8a => {
                let ext = [4, 7, 5, 0, 1][(op - if w { 0x86 } else { 0x74 }) as usize];
                let (b, ib) = self.pop();
                let (a, ia) = self.pop();
                let d = self.writable_reg(a, ia, w, &reg_of(b));
                self.load_into(RCX, b, ib, w);
                self.a.shift_cl(w, ext, d);
                self.vs.push(V::Reg(d));
            }
            // f32 and f64 add, sub, mul, div in xmm0 (SSE rounds as IEEE 754 does).
            0x92..=0x95 | 0xa0..=0xa3 => {
                let double = op >= 0xa0;
                let sse =
                    [0x58, 0x5c, 0x59, 0x5e][(op - if double { 0xa0 } else { 0x92 }) as usize];
                let (b, ib) = self.pop();
                let (a, ia) = self.pop();
                self.load_xmm(0, a, ia, double);
                match self.float_mem(b, ib) {
                    Some(m) => self.a.sse_arith(double, sse, 0, m),
                    None => {
                        self.load_xmm(1, b, ib, double);
                        self.a
                            .sse_rr(Some(if double { 0xf2 } else { 0xf3 }), sse, 0, 1);
                    }
                }
                let d = self.free_reg(&[]);
                if double {
                    self.a.movq_to_gpr(d, 0);
                } else {
                    self.a.movd_to_gpr(d, 0);
                }
                self.vs.push(V::Reg(d));
            }
            // Float comparisons. ucomis sets ZF, PF and CF, all three when
            // unordered (a NaN); lt and le compare the other way round, so a NaN
            // gives false through CF.
            0x5b..=0x66 => {
                let double = op >= 0x61;
                let k = op - if double { 0x61 } else { 0x5b }; // eq ne lt gt le ge
                let (b, ib) = self.pop();
                let (a, ia) = self.pop();
                let ((l, il), (r, ir)) = if k == 2 || k == 4 {
                    ((b, ib), (a, ia))
                } else {
                    ((a, ia), (b, ib))
                };
                self.load_xmm(0, l, il, double);
                match self.float_mem(r, ir) {
                    Some(m) => self.a.ucomis(double, 0, m),
                    None => {
                        self.load_xmm(1, r, ir, double);
                        self.a
                            .sse_rr(if double { Some(0x66) } else { None }, 0x2e, 0, 1);
                    }
                }
                match k {
                    0 | 1 => {
                        let d = self.free_reg(&[]);
                        if k == 0 {
                            self.a.setcc(Cond::E, d);
                            self.a.setcc(Cond::NP, RCX);
                            self.a.and32(d, RCX);
                        } else {
                            self.a.setcc(Cond::NE, d);
                            self.a.setcc(Cond::P, RCX);
                            self.a.or32(d, RCX);
                        }
                        self.vs.push(V::Reg(d));
                    }
                    2 | 3 => self.vs.push(V::Flags(Cond::A)),
                    _ => self.vs.push(V::Flags(Cond::AE)),
                }
            }
            // i32.wrap_i64
            0xa7 => {
                let (a, ia) = self.pop();
                if let V::Const(b) = a {
                    self.vs.push(V::Const(b as u32 as u64));
                } else {
                    let d = self.writable_reg(a, ia, false, &[]);
                    self.a.mov_rr(false, d, d);
                    self.vs.push(V::Reg(d));
                }
            }
            // i64.extend_i32_s
            0xac => {
                let (a, ia) = self.pop();
                if let V::Const(b) = a {
                    self.vs.push(V::Const(b as u32 as i32 as i64 as u64));
                } else {
                    let d = self.writable_reg(a, ia, false, &[]);
                    self.a.movsxd(d, d);
                    self.vs.push(V::Reg(d));
                }
            }
            // i64.extend_i32_u (an i32 is kept zero-extended) and the
            // reinterpretations: the same bits.
            0xad | 0xbc..=0xbf => {}
            _ => return None,
        }
        Some(false)
    }
}

/// The locals worth a register: the integer ones used most, a use inside a
/// loop counting 8 times one outside it.
fn choose_pins(func: &Func, types: &[ValType]) -> Vec<Option<u8>> {
    let mut weight = vec![0u64; types.len()];
    let mut nest: Vec<bool> = Vec::new();
    let mut depth = 0u32;
    for ins in &func.body {
        match ins {
            Instr::Block { .. } | Instr::If { .. } | Instr::TryTable { .. } => nest.push(false),
            Instr::Loop { .. } => {
                nest.push(true);
                depth += 1;
            }
            Instr::End => {
                if nest.pop() == Some(true) {
                    depth -= 1;
                }
            }
            Instr::LocalGet(x) | Instr::LocalSet(x) | Instr::LocalTee(x) => {
                weight[*x as usize] += 1 << (3 * depth.min(6));
            }
            _ => {}
        }
    }
    let mut order: Vec<usize> = (0..types.len())
        .filter(|&i| weight[i] > 0 && matches!(types[i], ValType::I32 | ValType::I64))
        .collect();
    order.sort_by_key(|&i| core::cmp::Reverse(weight[i]));
    let mut pin = vec![None; types.len()];
    for (k, &i) in order.iter().take(PINS.len()).enumerate() {
        pin[i] = Some(PINS[k]);
    }
    pin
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
    let nlocals = params + func.locals.len();
    // Which slots hold a v128: moves are sized by type, since a 16-byte load of a
    // slot just written with 8 bytes would stall the CPU's store forwarding.
    let is_vec = |ts: &[ValType]| -> Vec<bool> { ts.iter().map(|t| *t == ValType::V128).collect() };
    let fty = &module.types[func.type_idx as usize];
    let local_types: Vec<ValType> = fty.params.iter().chain(&func.locals).cloned().collect();
    let local_vec = is_vec(&local_types);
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
    let mut g = G {
        a: Asm::new(),
        vs: Vec::new(),
        pin: choose_pins(func, &local_types),
        local_vec,
        nlocals,
    };
    let stack = |h: usize| mem(RBX, (SLOT * (nlocals + h)) as i32);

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
    .map(|&t| (t, g.a.label()))
    .collect();
    let trap = |t: TrapCode| traps.iter().find(|x| x.0 == t).unwrap().1;

    // ---- prologue ----
    let start = g.a.label();
    g.a.bind(start);
    let saved: Vec<u8> = [R12, RBP]
        .into_iter()
        .filter(|r| g.pin.contains(&Some(*r)))
        .collect();
    // Calls stay 16-byte aligned: the return address, the pushes and this.
    let pad = if saved.len().is_multiple_of(2) { 8 } else { 0 };
    let mut frame_at = vec![enter(&mut g.a, &saved, pad, trap(TrapCode::Exhausted))];
    g.a.alu_rr(false, 6, RAX, RAX); // xor eax, eax
    for i in 0..nlocals {
        match (g.pin[i], i < params) {
            (Some(p), true) => g.a.load64(p, g.slot(i)),
            (Some(p), false) => g.a.alu_rr(false, 6, p, p),
            (None, true) => {}
            (None, false) => {
                g.a.store64(g.slot(i), RAX);
                if g.local_vec[i] {
                    g.a.store64(mem(RBX, (SLOT * i + 8) as i32), RAX);
                }
            }
        }
    }

    let epilogue = g.a.label();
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
    let mut max_h = 0usize;
    let mut osr_loops: Vec<(usize, Label)> = Vec::new();
    let mut live = true;
    let mut skip = false;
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
    // Does a branch to label `depth` from height `h` move any values?
    let moves = |ctl: &[Ctl], depth: u32, h: usize| {
        let c = &ctl[ctl.len() - 1 - depth as usize];
        c.branch_arity > 0 && (ctl.len() - 1 == depth as usize || h - c.branch_arity != c.height)
    };
    // A branch to label `depth` from height `h` (everything in slots): move the
    // carried values, then jump.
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
    let checked = |a: &mut Asm| {
        a.test_rr(false, RAX, RAX);
        a.jcc(Cond::NE, trap(TrapCode::Helper));
    };
    let all_slots = |h: usize| vec![V::Slot; h];

    reload_mem(&mut g.a);
    let types = &module.types;
    for (pc, ins) in func.body.iter().enumerate() {
        use Instr::*;
        if skip {
            skip = false;
            continue;
        }
        let next = func.body.get(pc + 1);
        // Dead code (after a branch) is skipped, but its blocks still nest.
        if !live {
            match ins {
                Block { ty, .. } | Loop { ty, .. } | If { ty, .. } => {
                    let l = g.a.label();
                    let n = block_arity(ty, types);
                    // (Heights in dead code are never used for moves; only nesting matters.)
                    ctl.push(Ctl {
                        target: l,
                        else_label: None,
                        is_loop: matches!(ins, Loop { .. }),
                        branch_arity: 0,
                        branch_vec: Vec::new(),
                        end_arity: n,
                        height: g.vs.len(),
                        params: 0,
                        live_at_start: false,
                    });
                    continue;
                }
                Else { .. } => {}
                End => {}
                _ => continue,
            }
        } else if matches!(g.vs.last(), Some(V::Flags(_)))
            && !matches!(ins, BrIf(_) | If { .. } | Num(0x45))
        {
            // A comparison nothing branches on: its 0 or 1 goes in a register.
            let (v, i) = g.pop();
            let d = g.free_reg(&[]);
            g.load_into(d, v, i, false);
            g.vs.push(V::Reg(d));
        }
        match ins {
            // return_call_ref goes with call_ref, below.
            ReturnCallRef(_) => {
                return Err("typed function references are left to the interpreter".into())
            }
            ReturnCall(x) => {
                // The arguments move down to the start of this frame, this
                // function's frame is left, and the callee is jumped to: it
                // returns straight to this function's caller, with its results
                // where this function's would be. So a loop of tail calls runs
                // in constant native stack.
                g.flush();
                let h = g.vs.len();
                let addr = module.funcs[*x as usize];
                let f = &store.funcs[addr as usize];
                let pvec = is_vec(&f.ty().params);
                let base = h - pvec.len();
                for (k, &v) in pvec.iter().enumerate() {
                    mov_slot(&mut g.a, SLOT * (nlocals + base + k), SLOT * k, v);
                }
                let same_instance = matches!(f, FuncInst::Wasm { module: m, .. } if core::ptr::eq(m.as_ref(), module));
                let itself =
                    matches!(f, FuncInst::Wasm { code, .. } if core::ptr::eq(code.as_ref(), func));
                if itself {
                    leave(&mut g.a, pad, &saved);
                    g.a.jmp(start);
                } else {
                    if same_instance {
                        // Compiled already? Jump to it; else call it through the helper.
                        let slow = g.a.label();
                        g.a.load64(RDX, mem(R15, ctx_off::CODE_TABLE));
                        g.a.load64(RDX, mem(RDX, (8 * addr) as i32));
                        g.a.test_rr(true, RDX, RDX);
                        g.a.jcc(Cond::E, slow);
                        leave(&mut g.a, pad, &saved);
                        g.a.jmp_r(RDX);
                        g.a.bind(slow);
                    }
                    // Another instance's function, a host function, or one not
                    // compiled yet: called, then this function returns its results.
                    g.a.mov_rr(true, RDI, R15);
                    g.a.mov_imm(RSI, addr as u64);
                    g.a.mov_rr(true, RDX, RBX);
                    g.a.mov_imm(RAX, hp.call);
                    g.a.call_r(RAX);
                    checked(&mut g.a);
                    g.a.jmp(epilogue);
                }
                live = false;
            }
            ReturnCallIndirect(t, x) => {
                g.flush();
                let h = g.vs.len();
                let ty = &types[*t as usize];
                let pvec = is_vec(&ty.params);
                let np = pvec.len();
                let base = h - 1 - np;
                // Resolve and check the table entry first: its code (or 0) and
                // its address land just above the arguments.
                g.a.mov_rr(true, RDI, R15);
                g.a.mov_imm(RSI, *t as u64 | (*x as u64) << 32);
                g.a.lea(RDX, stack(base));
                g.a.mov_imm(RCX, module as *const ModuleInst as u64);
                g.a.mov_imm(RAX, hp.tail_indirect);
                g.a.call_r(RAX);
                checked(&mut g.a);
                g.a.load64(RDX, stack(base + np));
                g.a.load64(RSI, stack(base + np + 1));
                for (k, &v) in pvec.iter().enumerate() {
                    mov_slot(&mut g.a, SLOT * (nlocals + base + k), SLOT * k, v);
                }
                let slow = g.a.label();
                g.a.test_rr(true, RDX, RDX);
                g.a.jcc(Cond::E, slow);
                leave(&mut g.a, pad, &saved);
                g.a.jmp_r(RDX);
                g.a.bind(slow);
                g.a.mov_rr(true, RDI, R15);
                g.a.mov_rr(true, RDX, RBX);
                g.a.mov_imm(RAX, hp.call);
                g.a.call_r(RAX);
                checked(&mut g.a);
                g.a.jmp(epilogue);
                // The two slots the helper writes.
                max_h = max_h.max(h + 2);
                live = false;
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
                g.a.jmp(trap(TrapCode::Unreachable));
                live = false;
            }
            Nop => {}
            Block { ty, .. } => {
                // A block's parameters stay where they are, inside it.
                let (np, n) = ty.arity(types);
                let l = g.a.label();
                ctl.push(Ctl {
                    target: l,
                    else_label: None,
                    is_loop: false,
                    branch_arity: n,
                    branch_vec: is_vec(&ty.sig(types).1),
                    end_arity: n,
                    height: g.vs.len() - np,
                    params: np,
                    live_at_start: true,
                });
            }
            Loop { ty, .. } => {
                // A branch back to a loop carries its parameters, in slots.
                g.flush();
                let (np, n) = ty.arity(types);
                let l = g.a.label();
                g.a.bind(l);
                osr_loops.push((pc, l));
                ctl.push(Ctl {
                    target: l,
                    else_label: None,
                    is_loop: true,
                    branch_arity: np,
                    branch_vec: is_vec(&ty.sig(types).0),
                    end_arity: n,
                    height: g.vs.len() - np,
                    params: np,
                    live_at_start: true,
                });
            }
            If { ty, .. } => {
                let (v, i) = g.pop();
                let c = g.branch_cond(v, i);
                let els = g.a.label();
                g.a.jcc(c.invert(), els);
                // The else branch finds the parameters untouched: the then branch did not run.
                let (np, n) = ty.arity(types);
                let end = g.a.label();
                ctl.push(Ctl {
                    target: end,
                    else_label: Some(els),
                    is_loop: false,
                    branch_arity: n,
                    branch_vec: is_vec(&ty.sig(types).1),
                    end_arity: n,
                    height: g.vs.len() - np,
                    params: np,
                    live_at_start: true,
                });
            }
            Else { .. } => {
                let c = ctl.last_mut().unwrap();
                if live {
                    g.flush();
                    g.a.jmp(c.target);
                }
                if let Some(e) = c.else_label.take() {
                    g.a.bind(e);
                }
                g.vs = all_slots(c.height + c.params);
                live = c.live_at_start;
            }
            End => {
                let c = ctl.pop().unwrap();
                if ctl.is_empty() {
                    // The function's own end: its label is the epilogue, bound below,
                    // after the results are moved down (if this point is reachable).
                    break;
                }
                // Every way in has its values in slots.
                if live {
                    g.flush();
                }
                if let Some(e) = c.else_label {
                    g.a.bind(e); // an if with no else falls through here
                }
                if !c.is_loop {
                    g.a.bind(c.target);
                }
                g.vs = all_slots(c.height + c.end_arity);
                live = c.live_at_start;
            }
            Br(d) => {
                g.flush();
                branch(&mut g.a, &ctl, *d, g.vs.len());
                live = false;
            }
            BrIf(d) => {
                let (v, i) = g.pop();
                let c = g.branch_cond(v, i);
                let h = g.vs.len();
                if moves(&ctl, *d, h) {
                    let skip = g.a.label();
                    g.a.jcc(c.invert(), skip);
                    branch(&mut g.a, &ctl, *d, h);
                    g.a.bind(skip);
                } else {
                    g.a.jcc(c, ctl[ctl.len() - 1 - *d as usize].target);
                }
            }
            BrTable(ls, default) => {
                let (v, i) = g.pop();
                g.flush();
                g.load_into(RCX, v, i, false);
                let h = g.vs.len();
                let mut stubs = Vec::new();
                for (i, &d) in ls.iter().enumerate() {
                    let l = g.a.label();
                    g.a.alu_ri(false, 7, RCX, i as i32);
                    g.a.jcc(Cond::E, l);
                    stubs.push((l, d));
                }
                branch(&mut g.a, &ctl, *default, h);
                for (l, d) in stubs {
                    g.a.bind(l);
                    branch(&mut g.a, &ctl, d, h);
                }
                live = false;
            }
            Return => {
                g.flush();
                branch(&mut g.a, &ctl, (ctl.len() - 1) as u32, g.vs.len());
                live = false;
            }
            Call(x) => {
                g.flush();
                let h = g.vs.len();
                let addr = module.funcs[*x as usize];
                let f = &store.funcs[addr as usize];
                let (np, nr) = (f.ty().params.len(), f.ty().results.len());
                let base = h - np;
                let same_instance = matches!(f, FuncInst::Wasm { module: m, .. } if core::ptr::eq(m.as_ref(), module));
                let itself =
                    matches!(f, FuncInst::Wasm { code, .. } if core::ptr::eq(code.as_ref(), func));
                g.save_pins();
                if itself {
                    // A recursive call: straight to this code's start.
                    g.a.lea(RBX, stack(base));
                    g.a.call_label(start);
                    g.a.lea(RBX, mem(RBX, -((SLOT * (nlocals + base)) as i32)));
                } else {
                    let done = g.a.label();
                    if same_instance {
                        // Compiled already? Call it directly; else through the helper.
                        let slow = g.a.label();
                        g.a.load64(RAX, mem(R15, ctx_off::CODE_TABLE));
                        g.a.load64(RAX, mem(RAX, (8 * addr) as i32));
                        g.a.test_rr(true, RAX, RAX);
                        g.a.jcc(Cond::E, slow);
                        g.a.lea(RBX, stack(base));
                        g.a.call_r(RAX);
                        g.a.lea(RBX, mem(RBX, -((SLOT * (nlocals + base)) as i32)));
                        g.a.jmp(done);
                        g.a.bind(slow);
                    }
                    g.a.mov_rr(true, RDI, R15);
                    g.a.mov_imm(RSI, addr as u64);
                    g.a.lea(RDX, stack(base));
                    g.a.mov_imm(RAX, hp.call);
                    g.a.call_r(RAX);
                    checked(&mut g.a);
                    g.a.bind(done);
                }
                g.restore_pins();
                reload_mem(&mut g.a);
                g.vs = all_slots(base + nr);
            }
            CallIndirect(t, x) => {
                g.flush();
                let h = g.vs.len();
                let ty = &types[*t as usize];
                let base = h - 1 - ty.params.len();
                g.a.mov_rr(true, RDI, R15);
                g.a.mov_imm(RSI, *t as u64 | (*x as u64) << 32);
                g.a.lea(RDX, stack(base));
                g.a.mov_imm(RCX, module as *const ModuleInst as u64);
                g.call_helper(hp.call_indirect);
                checked(&mut g.a);
                reload_mem(&mut g.a);
                g.vs = all_slots(base + ty.results.len());
            }
            Drop => {
                g.pop();
            }
            Select | SelectT(_) => {
                g.flush();
                let h = g.vs.len();
                g.a.load32(RAX, stack(h - 1));
                g.a.test_rr(false, RAX, RAX);
                let keep = g.a.label();
                g.a.jcc(Cond::NE, keep);
                // The operands' type is not tracked here: move the whole slot.
                copy(&mut g.a, nlocals, h - 2, h - 3, &[true]);
                g.a.bind(keep);
                g.vs.truncate(h - 2);
            }
            LocalGet(x) => g.vs.push(V::Local(*x)),
            LocalSet(x) => {
                let (v, i) = g.pop();
                g.set_local(*x, v, i);
            }
            LocalTee(x) => {
                let (v, i) = g.pop();
                g.set_local(*x, v, i);
                g.vs.push(match v {
                    V::Slot | V::Reg(_) | V::Const(_) if g.pinned(*x).is_none() => v,
                    _ => V::Local(*x),
                });
            }
            GlobalGet(x) | GlobalSet(x) => {
                g.flush();
                let mut h = g.vs.len();
                let set = matches!(ins, GlobalSet(_));
                if set {
                    h -= 1;
                }
                g.a.mov_rr(true, RDI, R15);
                g.a.mov_imm(RSI, module.globals[*x as usize] as u64);
                g.a.lea(RDX, stack(h));
                g.call_helper(if set { hp.global_set } else { hp.global_get });
                g.vs = all_slots(if set { h } else { h + 1 });
            }
            Load(op, arg) => {
                let m = mem_op(*op).unwrap();
                let (v, i) = g.pop();
                g.load_into(RAX, v, i, false);
                bounds(
                    &mut g.a,
                    arg.offset as u32,
                    m.bytes,
                    trap(TrapCode::OutOfBounds),
                );
                let d = g.free_reg(&[]);
                let at = mem_idx(R14, RAX, 0);
                match op {
                    0x28 | 0x2a | 0x35 => g.a.load32(d, at),
                    0x29 | 0x2b => g.a.load64(d, at),
                    0x2c => g.a.load8s(false, d, at),
                    0x2d | 0x31 => g.a.load8u(d, at),
                    0x2e => g.a.load16s(false, d, at),
                    0x2f | 0x33 => g.a.load16u(d, at),
                    0x30 => g.a.load8s(true, d, at),
                    0x32 => g.a.load16s(true, d, at),
                    0x34 => g.a.load32s(d, at),
                    _ => return Err(format!("load opcode {op:#x}")),
                }
                if matches!(op, 0x2c | 0x2e) {
                    g.a.mov_rr(false, d, d); // an i32 result: clear the upper half
                }
                g.vs.push(V::Reg(d));
            }
            Store(op, arg) => {
                let m = mem_op(*op).unwrap();
                let (v, iv) = g.pop();
                let (ad, ia) = g.pop();
                g.load_into(RAX, ad, ia, false);
                bounds(
                    &mut g.a,
                    arg.offset as u32,
                    m.bytes,
                    trap(TrapCode::OutOfBounds),
                );
                g.load_into(RCX, v, iv, true);
                let at = mem_idx(R14, RAX, 0);
                match m.bytes {
                    1 => g.a.store8(at, RCX),
                    2 => g.a.store16(at, RCX),
                    4 => g.a.store32(at, RCX),
                    _ => g.a.store64(at, RCX),
                }
            }
            MemorySize(_) => {
                let d = g.free_reg(&[]);
                g.a.mov_rr(true, d, R13);
                g.a.mov_imm(RCX, 16);
                g.a.shift_cl(true, 5, d);
                g.vs.push(V::Reg(d));
            }
            MemoryGrow(_) => {
                g.flush();
                let h = g.vs.len();
                g.a.mov_rr(true, RDI, R15);
                g.a.mov_imm(RSI, module.memories[0] as u64);
                g.a.lea(RDX, stack(h - 1));
                g.call_helper(hp.memory_grow);
                reload_mem(&mut g.a);
            }
            I32Const(v) => g.vs.push(V::Const(*v as u32 as u64)),
            I64Const(v) => g.vs.push(V::Const(*v as u64)),
            F32Const(v) => g.vs.push(V::Const(*v as u64)),
            F64Const(v) => g.vs.push(V::Const(*v)),
            // References are the store address plus one, so null is 0 (see to_bits).
            RefNull(_) => g.vs.push(V::Const(0)),
            RefFunc(f) => g.vs.push(V::Const(module.funcs[*f as usize] as u64 + 1)),
            RefIsNull => {
                let (v, i) = g.pop();
                let r = g.in_reg(v, i, true, RAX);
                g.a.test_rr(true, r, r);
                g.vs.push(V::Flags(Cond::E));
            }
            V128Const(b) => {
                // Built in xmm0 from two quadwords, then stored whole.
                g.flush();
                let h = g.vs.len();
                let x = u128::from_le_bytes(*b);
                g.a.mov_imm(RAX, x as u64);
                g.a.movq_from_gpr(0, RAX);
                g.a.mov_imm(RAX, (x >> 64) as u64);
                g.a.movq_from_gpr(1, RAX);
                g.a.sse_rr(Some(0x66), 0x6c, 0, 1); // punpcklqdq xmm0, xmm1
                g.a.movups_store(stack(h), 0);
                g.vs.push(V::Slot);
            }
            SimdMem(op @ (0x00 | 0x0b), arg) => {
                // v128.load / v128.store: 16 bytes at a checked address.
                g.flush();
                let h = g.vs.len();
                let at_addr = if *op == 0 { h - 1 } else { h - 2 };
                g.a.load32(RAX, stack(at_addr));
                bounds(&mut g.a, arg.offset as u32, 16, trap(TrapCode::OutOfBounds));
                let at = mem_idx(R14, RAX, 0);
                if *op == 0 {
                    g.a.movups_load(0, at);
                    g.a.movups_store(stack(h - 1), 0);
                } else {
                    g.a.movups_load(0, stack(h - 1));
                    g.a.movups_store(at, 0);
                    g.vs.truncate(h - 2);
                }
            }
            Simd(_) | SimdLane(..) | Shuffle(_) | SimdMem(..) | SimdMemLane(..) => {
                g.flush();
                let h = g.vs.len();
                let (pops, pushes) = crate::simd::arity(ins);
                let native = match ins {
                    Simd(op) => {
                        native_simd(&mut g.a, *op, stack(h.saturating_sub(2)), stack(h - 1))
                    }
                    SimdLane(op, l) => native_lane(
                        &mut g.a,
                        *op,
                        *l as i32,
                        stack(h.saturating_sub(2)),
                        stack(h - 1),
                    ),
                    _ => false,
                };
                if native {
                    g.vs = all_slots(h + 1 - pops);
                } else {
                    // Through the interpreter's own code (simd::exec_instr), on the slots.
                    let base = h - pops;
                    g.a.mov_rr(true, RDI, R15);
                    g.a.mov_imm(RSI, ins as *const Instr as u64);
                    g.a.lea(RDX, stack(base));
                    g.call_helper(hp.simd);
                    checked(&mut g.a);
                    g.vs = all_slots(base + pushes);
                }
            }
            TruncSat(_) | TableGet(_) | TableSet(_) | TableSize(_) | TableGrow(_)
            | TableFill(_) | TableCopy(..) | TableInit(..) | ElemDrop(_) | MemoryInit(..)
            | DataDrop(_) | MemoryCopy(..) | MemoryFill(_) => {
                g.flush();
                let h = g.vs.len();
                let (pops, pushes) = store_op_arity(ins);
                let base = h - pops;
                g.a.mov_rr(true, RDI, R15);
                g.a.mov_imm(RSI, ins as *const Instr as u64);
                g.a.lea(RDX, stack(base));
                g.a.mov_imm(RCX, module as *const ModuleInst as u64);
                g.call_helper(hp.store_op);
                checked(&mut g.a);
                reload_mem(&mut g.a);
                g.vs = all_slots(base + pushes);
            }
            Num(op) => {
                if let Some(s) = g.num(*op, next) {
                    skip = s;
                } else {
                    let info = num_op(*op).ok_or("unknown numeric op")?;
                    let n = info.params.len();
                    g.flush();
                    let h = g.vs.len();
                    if !native_num(&mut g.a, *op, stack(h - n), stack(h - 1), &trap) {
                        g.a.mov_rr(true, RDI, R15);
                        g.a.mov_imm(RSI, *op as u64);
                        g.a.lea(RDX, stack(h - n));
                        g.call_helper(hp.num);
                        checked(&mut g.a);
                    }
                    g.vs = all_slots(h - n + 1);
                }
            }
        }
        max_h = max_h.max(g.vs.len() + 1);
    }

    // The function's end, reached by falling off it: results are on top of the stack.
    if live {
        g.flush();
        let h = g.vs.len();
        for (k, &v) in result_vec.iter().enumerate() {
            mov_slot(&mut g.a, SLOT * (nlocals + h - results + k), SLOT * k, v);
        }
    }
    let mut a = g.a;
    a.bind(epilogue);
    leave(&mut a, pad, &saved);
    a.ret();

    // On-stack replacement entries: the prologue, then every pinned local from
    // its slot (the interpreter wrote them all), then the loop's head, where
    // every operand is in its slot.
    let mut osr = Vec::new();
    for (pc, l) in osr_loops {
        osr.push((pc, a.code.len()));
        frame_at.push(enter(&mut a, &saved, pad, trap(TrapCode::Exhausted)));
        for (i, p) in g.pin.iter().enumerate() {
            if let Some(p) = p {
                a.load64(*p, mem(RBX, (SLOT * i) as i32));
            }
        }
        reload_mem(&mut a);
        a.jmp(l);
    }

    // Trap stubs: the code in ecx, then the shared exit.
    for (t, l) in &traps {
        a.bind(*l);
        a.mov_imm(RCX, *t as u64);
        a.mov_imm(RAX, hp.trap_exit);
        a.jmp_r(RAX);
    }
    let mut code = a.finish();
    let frame = (SLOT * (nlocals + max_h + 2)) as i32;
    for at in frame_at {
        code[at..at + 4].copy_from_slice(&frame.to_le_bytes());
    }
    Ok(Compiled { code, osr })
}

/// The prologue: saves r12 and rbp if pinned, keeps calls aligned, counts the
/// depth and checks the frame fits in the value stack. Returns where the
/// frame size goes (a disp32, patched once it is known).
fn enter(a: &mut Asm, saved: &[u8], pad: i32, exhausted: Label) -> usize {
    for &r in saved {
        a.push(r);
    }
    if pad != 0 {
        a.alu_ri(true, 5, RSP, pad);
    }
    a.load64(RAX, mem(R15, ctx_off::DEPTH));
    a.alu_ri(true, 0, RAX, 1);
    a.store64(mem(R15, ctx_off::DEPTH), RAX);
    a.alu_rm(true, 7, RAX, mem(R15, ctx_off::DEPTH_LIMIT));
    a.jcc(Cond::A, exhausted);
    // The frame must fit in the value stack: lea rax, [rbx + 8*frame]; cmp rax, end.
    let at = a.code.len() + 3;
    a.lea(RAX, mem(RBX, 0x7fff_0000));
    a.alu_rm(true, 7, RAX, mem(R15, ctx_off::VSTACK_END));
    a.jcc(Cond::A, exhausted);
    at
}

/// Undoes the prologue (the depth, the alignment, the saved registers): before
/// `ret`, or before a tail call's jump.
fn leave(a: &mut Asm, pad: i32, saved: &[u8]) {
    a.load64(RAX, mem(R15, ctx_off::DEPTH));
    a.alu_ri(true, 5, RAX, 1);
    a.store64(mem(R15, ctx_off::DEPTH), RAX);
    if pad != 0 {
        a.alu_ri(true, 0, RSP, pad);
    }
    for &r in saved.iter().rev() {
        a.pop(r);
    }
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

/// rax = the effective address of an access of `bytes` at the i32 already in
/// rax plus `offset`, after checking it fits in memory (r13 = its length).
fn bounds(a: &mut Asm, offset: u32, bytes: u32, oob: Label) {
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
