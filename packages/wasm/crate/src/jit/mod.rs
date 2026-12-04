//! Glass Wasm's JIT: compiles hot WebAssembly functions to x86-64 machine code
//! (Linux, the command-line build only; the page stays an interpreter).
//!
//! - `x64.rs` encodes the instructions; `codegen.rs` turns a function into them.
//! - Code goes into memory mapped writable, then switched to executable (never
//!   both at once: W^X), through mmap and mprotect declared here from libc, so
//!   there are no dependencies.
//! - The interpreter calls a function's machine code once the function is hot
//!   (`threshold` calls); compiled code calls back into Rust helpers for what it
//!   does not do itself. A trap anywhere unwinds straight back to the entry with
//!   its code, and becomes the interpreter's own `Trap`, with the same message.
//! - Graded the way the interpreter is: the whole WebAssembly spec testsuite,
//!   with every function compiled before its first call (`spec --jit`).

pub mod codegen;
pub mod x64;

use alloc::boxed::Box;
use core::ffi::c_void;

use crate::module::{FuncType, HeapType, Instr, ValType, Value};
use crate::runtime::{FuncInst, ModuleInst, Store, Trap, MAX_FRAMES};
use x64::*;

/// Offsets of the context's fields, used by the generated code.
pub mod ctx_off {
    pub const ENTRY_RSP: i32 = 0;
    pub const MEM_BASE: i32 = 8;
    pub const MEM_LEN: i32 = 16;
    pub const DEPTH: i32 = 24;
    pub const DEPTH_LIMIT: i32 = 32;
    pub const VSTACK_END: i32 = 40;
    pub const CODE_TABLE: i32 = 48;
}

/// What compiled code shares with Rust. Layout fixed (ctx_off).
#[repr(C)]
pub struct Ctx {
    entry_rsp: u64,
    mem_base: u64,
    mem_len: u64,
    depth: u64,
    depth_limit: u64,
    vstack_end: u64,
    code_table: u64,
    // Not read by compiled code:
    store: *mut Store,
    jit: *mut Jit,
    /// The store address of the memory the running code uses (u32::MAX: none).
    mem_addr: u32,
    /// A trap raised in a helper, waiting to be returned.
    pending: Option<Trap>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum TrapCode {
    Unreachable = 1,
    DivByZero = 2,
    Overflow = 3,
    OutOfBounds = 4,
    Exhausted = 5,
    /// The trap is in `Ctx::pending`.
    Helper = 6,
}

impl TrapCode {
    fn message(c: u64) -> &'static str {
        match c {
            1 => "unreachable",
            2 => "integer divide by zero",
            3 => "integer overflow",
            4 => "out of bounds memory access",
            _ => "call stack exhausted",
        }
    }
}

// ---- executable memory, from libc ----

extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64)
        -> *mut c_void;
    fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
}
const PROT_READ: i32 = 1;
const PROT_WRITE: i32 = 2;
const PROT_EXEC: i32 = 4;
const MAP_PRIVATE: i32 = 2;
const MAP_ANONYMOUS: i32 = 0x20;
const CHUNK: usize = 16 << 20;

/// Code memory: one mapping, filled from the start, executable except while being written.
struct CodeMem {
    base: *mut u8,
    used: usize,
}

impl CodeMem {
    fn new() -> Result<CodeMem, String> {
        // SAFETY: an anonymous private mapping; the result is checked.
        let p = unsafe {
            mmap(
                core::ptr::null_mut(),
                CHUNK,
                PROT_READ | PROT_EXEC,
                MAP_PRIVATE | MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if p as isize == -1 || p.is_null() {
            return Err("mmap failed".into());
        }
        Ok(CodeMem {
            base: p as *mut u8,
            used: 0,
        })
    }

    /// Copies code in and returns its address.
    fn add(&mut self, code: &[u8]) -> Result<u64, String> {
        let start = (self.used + 15) & !15;
        if start + code.len() > CHUNK {
            return Err("the JIT's code memory is full".into());
        }
        let page = start & !4095;
        let end = (start + code.len() + 4095) & !4095;
        // SAFETY: [page, end) is inside the mapping; it is made writable, written, and made executable again.
        unsafe {
            let at = self.base.add(page) as *mut c_void;
            if mprotect(at, end - page, PROT_READ | PROT_WRITE) != 0 {
                return Err("mprotect failed".into());
            }
            core::ptr::copy_nonoverlapping(code.as_ptr(), self.base.add(start), code.len());
            if mprotect(at, end - page, PROT_READ | PROT_EXEC) != 0 {
                return Err("mprotect failed".into());
            }
        }
        self.used = start + code.len();
        Ok(self.base as u64 + start as u64)
    }
}

// ---- the JIT ----

/// Value-stack slots: 8 MiB.
const VSTACK: usize = 1 << 20;

pub struct Jit {
    ctx: Ctx,
    mem: CodeMem,
    /// Compiled code by store function address (0: not compiled).
    code: Vec<u64>,
    calls: Vec<u32>,
    /// Loop entries counted while interpreting, by function (on-stack replacement).
    loops: Vec<u32>,
    /// Each compiled function's loop entries: (instruction index, code address).
    osr: Vec<Vec<(usize, u64)>>,
    failed: Vec<bool>,
    threshold: u32,
    vstack: Vec<u64>,
    /// vstack's first slot (the Vec is never resized, so this stays valid).
    vbase: *mut u64,
    /// The first free value-stack slot.
    vsp: usize,
    /// Entering compiled code: (ctx, frame base, code) -> 0 or a trap code.
    enter: u64,
    helpers: codegen::Helpers,
    pub stats: Stats,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub compiled: u32,
    pub not_compiled: u32,
    pub code_bytes: usize,
    pub native_entries: u64,
    /// Interpreted calls moved into compiled code at a loop.
    pub osr_entries: u64,
}

impl Jit {
    /// A JIT that compiles a function once it has been called `threshold` times (0 or 1: at its first call).
    pub fn new(threshold: u32) -> Result<Box<Jit>, String> {
        let mut mem = CodeMem::new()?;
        let (enter, exit) = trampoline();
        let enter_at = mem.add(&enter)?;
        let exit_at = mem.add(&exit)?;
        let mut jit = Box::new(Jit {
            ctx: Ctx {
                entry_rsp: 0,
                mem_base: 0,
                mem_len: 0,
                depth: 0,
                depth_limit: MAX_FRAMES as u64,
                vstack_end: 0,
                code_table: 0,
                store: core::ptr::null_mut(),
                jit: core::ptr::null_mut(),
                mem_addr: u32::MAX,
                pending: None,
            },
            mem,
            code: Vec::new(),
            calls: Vec::new(),
            loops: Vec::new(),
            osr: Vec::new(),
            failed: Vec::new(),
            threshold: threshold.max(1),
            vstack: alloc::vec![0; VSTACK * SLOT / 8],
            vbase: core::ptr::null_mut(),
            vsp: 0,
            enter: enter_at,
            helpers: codegen::Helpers {
                num: helper_num as *const () as usize as u64,
                call: helper_call as *const () as usize as u64,
                call_indirect: helper_call_indirect as *const () as usize as u64,
                tail_indirect: helper_tail_indirect as *const () as usize as u64,
                global_get: helper_global_get as *const () as usize as u64,
                global_set: helper_global_set as *const () as usize as u64,
                memory_grow: helper_memory_grow as *const () as usize as u64,
                store_op: helper_store_op as *const () as usize as u64,
                simd: helper_simd as *const () as usize as u64,
                trap_exit: exit_at,
            },
            stats: Stats::default(),
        });
        let p: *mut Jit = &mut *jit;
        jit.ctx.jit = p;
        jit.vbase = jit.vstack.as_mut_ptr();
        jit.ctx.vstack_end = jit.vbase as u64 + (VSTACK * SLOT) as u64;
        Ok(jit)
    }

    fn grow_tables(&mut self, n: usize) {
        if self.code.len() < n {
            self.code.resize(n, 0);
            self.calls.resize(n, 0);
            self.loops.resize(n, 0);
            self.osr.resize(n, Vec::new());
            self.failed.resize(n, false);
        }
        self.ctx.code_table = self.code.as_ptr() as u64;
    }
}

/// The entry and exit stubs. Entry: save the callee-saved registers, remember
/// the stack pointer (a trap comes back to it), set up r15/rbx/r14/r13 and call
/// the function. Exit (a trap, code in ecx): back to that stack pointer and out.
fn trampoline() -> (Vec<u8>, Vec<u8>) {
    let mut a = Asm::new();
    for r in [RBX, RBP, R12, R13, R14, R15] {
        a.push(r);
    }
    a.alu_ri(true, 5, RSP, 8); // align: 6 pushes + the return address
    a.mov_rr(true, R15, RDI);
    a.mov_rr(true, RBX, RSI);
    a.store64(mem(R15, ctx_off::ENTRY_RSP), RSP);
    a.load64(R14, mem(R15, ctx_off::MEM_BASE));
    a.load64(R13, mem(R15, ctx_off::MEM_LEN));
    a.call_r(RDX);
    a.alu_rr(false, 6, RAX, RAX);
    let out = a.label();
    a.bind(out);
    a.alu_ri(true, 0, RSP, 8);
    for r in [R15, R14, R13, R12, RBP, RBX] {
        a.pop(r);
    }
    a.ret();
    let enter = a.finish();

    let mut x = Asm::new();
    // r15 is still the context.
    x.load64(RSP, mem(R15, ctx_off::ENTRY_RSP));
    x.mov_rr(false, RAX, RCX);
    x.alu_ri(true, 0, RSP, 8);
    for r in [R15, R14, R13, R12, RBP, RBX] {
        x.pop(r);
    }
    x.ret();
    (enter, x.finish())
}

/// Bytes per value-stack slot: room for a v128 (scalars use the low 8).
pub const SLOT: usize = 16;

/// Slot `k` counted from `p` (in u64 words, SLOT / 8 per slot).
///
/// # Safety
/// `p` points into the value stack with room for slot `k`.
unsafe fn slot_ptr(p: *mut u64, k: usize) -> *mut u64 {
    p.add(k * (SLOT / 8))
}

/// The value of type `t` in the slot at `p`.
///
/// # Safety
/// `p` points to a slot of the value stack.
unsafe fn read_slot(t: ValType, p: *mut u64) -> Value {
    match t {
        ValType::V128 => Value::V128(core::ptr::read_unaligned(p as *const [u8; 16])),
        _ => from_bits(t, *p),
    }
}

/// Stores `v` in the slot at `p`.
///
/// # Safety
/// `p` points to a slot of the value stack.
unsafe fn write_slot(p: *mut u64, v: Value) {
    match v {
        // One 16-byte store, so compiled code's 16-byte loads of it forward.
        Value::V128(b) => core::ptr::write_unaligned(p as *mut [u8; 16], b),
        _ => *p = to_bits(v),
    }
}

pub fn to_bits(v: Value) -> u64 {
    match v {
        Value::I32(x) => x as u32 as u64,
        Value::I64(x) => x as u64,
        Value::F32(x) => x as u64,
        Value::F64(x) => x,
        // References: the address plus one, so null is 0.
        Value::FuncRef(r) | Value::ExternRef(r) | Value::ExnRef(r) | Value::AnyRef(r) => {
            r.map_or(0, |a| a as u64 + 1)
        }
        Value::V128(_) => unreachable!("a v128 takes a whole slot: write_slot"),
    }
}

pub fn from_bits(t: ValType, b: u64) -> Value {
    match t {
        ValType::I32 => Value::I32(b as u32 as i32),
        ValType::I64 => Value::I64(b as i64),
        ValType::F32 => Value::F32(b as u32),
        ValType::F64 => Value::F64(b),
        ValType::Ref(r) => {
            let a = b.checked_sub(1).map(|a| a as u32);
            match r.heap.top() {
                HeapType::Extern => Value::ExternRef(a),
                HeapType::Exn => Value::ExnRef(a),
                HeapType::Any => Value::AnyRef(a),
                _ => Value::FuncRef(a),
            }
        }
        ValType::V128 => unreachable!("a v128 takes a whole slot: read_slot"),
    }
}

/// Points the context at a memory (or none) and loads its base and length.
fn set_memory(store: &Store, ctx: &mut Ctx, addr: u32) {
    ctx.mem_addr = addr;
    match store.memories.get(addr as usize) {
        Some(m) => {
            ctx.mem_base = m.data.as_ptr() as u64;
            ctx.mem_len = m.data.len() as u64;
        }
        None => {
            ctx.mem_base = 0;
            ctx.mem_len = 0;
        }
    }
}

// Compiled code re-enters Rust (helpers), which re-enters the interpreter, which
// re-enters compiled code: the JIT's state is reached from several places at once.
// So no `&mut Jit` is ever held across such a call: the state is reached through a
// raw pointer, one statement at a time. (Holding one let the compiler assume the
// value-stack pointer could not change, and drop a write to it: found by the spec
// testsuite, in call_indirect.wast.)

/// Called by the interpreter for every call to a WebAssembly function when the
/// JIT is on: runs it natively (compiling it first once it is hot) and returns
/// Some(result), or None to let the interpreter run it.
pub fn try_call(
    store: &mut Store,
    func: u32,
    stack: &mut alloc::vec::Vec<Value>,
) -> Option<Result<(), Trap>> {
    let jp: *mut Jit = &mut **store.jit.as_mut()?;
    let f = func as usize;
    // SAFETY (for every `*jp` below): the Jit is boxed in the store and outlives
    // this call; each access is a short borrow, never held across a call into code.
    unsafe {
        (*jp).grow_tables(store.funcs.len());
        if (&(*jp).code)[f] == 0 {
            if (&(*jp).failed)[f] {
                return None;
            }
            (&mut (*jp).calls)[f] += 1;
            if (&(*jp).calls)[f] < (*jp).threshold {
                return None;
            }
            if let Err(_e) = compile(store, &mut *jp, func) {
                #[cfg(feature = "std")]
                if std::env::var_os("GLASS_JIT_WHY").is_some() {
                    std::eprintln!("jit: {_e}");
                }
                (&mut (*jp).failed)[f] = true;
                (*jp).stats.not_compiled += 1;
                return None;
            }
        }
    }
    let ty = store.funcs[f].ty().clone();
    let args = stack.split_off(stack.len() - ty.params.len());
    let code = unsafe { (&(*jp).code)[f] };
    let r = run(store, jp, func, code, &ty, &args);
    Some(r.map(|out| stack.extend(out)))
}

/// Loop entries in one interpreted call before it moves into compiled code.
pub const OSR_AFTER: u32 = 1000;

/// On-stack replacement, asked by the interpreter each time it enters loop
/// `pc` of `func`: once the function's loops have been entered OSR_AFTER
/// times, compiles it (if it can be) and returns the code that starts it at
/// that loop.
pub fn osr_entry(store: &mut Store, func: u32, pc: usize) -> Option<u64> {
    let jp: *mut Jit = &mut **store.jit.as_mut()?;
    let f = func as usize;
    // SAFETY: as in try_call.
    unsafe {
        (*jp).grow_tables(store.funcs.len());
        if (&(*jp).code)[f] == 0 {
            if (&(*jp).failed)[f] {
                return None;
            }
            (&mut (*jp).loops)[f] += 1;
            if (&(*jp).loops)[f] < OSR_AFTER {
                return None;
            }
            if compile(store, &mut *jp, func).is_err() {
                (&mut (*jp).failed)[f] = true;
                (*jp).stats.not_compiled += 1;
                return None;
            }
        }
        let entries: &Vec<(usize, u64)> = &(&(*jp).osr)[f];
        entries.iter().find(|e| e.0 == pc).map(|e| e.1)
    }
}

/// Runs `func` from an on-stack-replacement entry: `values` are its locals,
/// then its operand stack at the loop. Returns the function's results.
pub fn run_osr(
    store: &mut Store,
    func: u32,
    entry: u64,
    values: &[Value],
) -> Result<alloc::vec::Vec<Value>, Trap> {
    let jp: *mut Jit = &mut **store.jit.as_mut().expect("osr_entry found the JIT");
    let ty = store.funcs[func as usize].ty().clone();
    // SAFETY: as in try_call.
    unsafe { (*jp).stats.osr_entries += 1 };
    run(store, jp, func, entry, &ty, values)
}

fn compile(store: &Store, j: &mut Jit, func: u32) -> Result<(), String> {
    let FuncInst::Wasm {
        ty, module, code, ..
    } = &store.funcs[func as usize]
    else {
        return Err("a host function".into());
    };
    let c = codegen::compile(
        store,
        module,
        code,
        ty.params.len(),
        ty.results.len(),
        &j.helpers,
    )?;
    // GLASS_JIT_DUMP=dir writes each function's machine code there (for objdump).
    if let Some(dir) = std::env::var_os("GLASS_JIT_DUMP") {
        let _ = std::fs::write(
            std::path::Path::new(&dir).join(alloc::format!("f{func}.bin")),
            &c.code,
        );
    }
    let at = j.mem.add(&c.code)?;
    j.code[func as usize] = at;
    j.osr[func as usize] = c
        .osr
        .iter()
        .map(|&(pc, off)| (pc, at + off as u64))
        .collect();
    j.stats.compiled += 1;
    j.stats.code_bytes += c.code.len();
    Ok(())
}

/// Runs compiled function `func` with `args`, on the value stack above whatever
/// is already there (a run can nest: compiled code → helper → interpreter → compiled code).
fn run(
    store: &mut Store,
    jp: *mut Jit,
    func: u32,
    code: u64,
    ty: &FuncType,
    args: &[Value],
) -> Result<alloc::vec::Vec<Value>, Trap> {
    let mem_addr = match &store.funcs[func as usize] {
        FuncInst::Wasm { module, .. } => module.memories.first().copied().unwrap_or(u32::MAX),
        FuncInst::Host { .. } => u32::MAX,
    };
    // SAFETY: see try_call.
    unsafe {
        let base = (*jp).vsp;
        if base + args.len().max(ty.results.len()) + 64 > VSTACK {
            return Err(Trap::new("call stack exhausted"));
        }
        let vstack = (*jp).vbase;
        for (k, v) in args.iter().enumerate() {
            write_slot(slot_ptr(vstack, base + k), *v);
        }
        let ctx: *mut Ctx = core::ptr::addr_of_mut!((*jp).ctx);
        let saved = (
            (*ctx).entry_rsp,
            (*ctx).depth,
            (*ctx).mem_addr,
            (*ctx).store,
        );
        (*ctx).store = store;
        (*ctx).jit = jp;
        set_memory(&*store, &mut *ctx, mem_addr);
        (*jp).stats.native_entries += 1;
        let enter: extern "sysv64" fn(*mut Ctx, *mut u64, u64) -> u64 =
            core::mem::transmute((*jp).enter as usize);
        let status = enter(ctx, slot_ptr(vstack, base), code);
        (*ctx).entry_rsp = saved.0;
        (*ctx).depth = saved.1;
        (*ctx).store = saved.3;
        set_memory(&*store, &mut *ctx, saved.2);
        match status {
            0 => Ok(ty
                .results
                .iter()
                .enumerate()
                .map(|(k, t)| read_slot(*t, slot_ptr(vstack, base + k)))
                .collect()),
            6 => Err((*ctx).pending.take().unwrap_or_else(|| Trap::new("trap"))),
            c => Err(Trap::new(TrapCode::message(c))),
        }
    }
}

// ---- helpers, called from compiled code ----
//
// Each gets the context, an argument, and a pointer to value-stack slots, and
// returns 0 or TrapCode::Helper (with the trap in ctx.pending). They refresh the
// context's memory fields, since what they run may grow or move memory.

fn fail(ctx: *mut Ctx, t: Trap) -> u64 {
    // SAFETY: the context compiled code was entered with.
    unsafe { (*ctx).pending = Some(t) };
    TrapCode::Helper as u64
}

/// Any numeric instruction compiled code does not do itself, by the interpreter's exec_num.
extern "sysv64" fn helper_num(ctx: *mut Ctx, op: u64, slots: *mut u64) -> u64 {
    let info = crate::opcodes::num_op(op as u8).unwrap();
    let n = info.params.len();
    // SAFETY: the operands are the top n slots of the caller's frame.
    let mut stack: alloc::vec::Vec<Value> = (0..n)
        .map(|k| unsafe { read_slot(info.params[k], slot_ptr(slots, k)) })
        .collect();
    match crate::exec::exec_num(&mut stack, op as u8) {
        Ok(()) => {
            unsafe { write_slot(slots, stack[0]) };
            0
        }
        Err(t) => fail(ctx, t),
    }
}

/// Calls store function `func` (a host function, another instance's, or one not
/// compiled yet) through the interpreter, which may in turn run compiled code.
extern "sysv64" fn helper_call(ctx: *mut Ctx, func: u64, slots: *mut u64) -> u64 {
    // SAFETY: the context's store is the one the code is running in.
    let store: &Store = unsafe { &*(*ctx).store };
    let ty = store.funcs[func as usize].ty().clone();
    call_through(ctx, func as u32, &ty, slots)
}

fn call_through(ctx: *mut Ctx, func: u32, ty: &FuncType, slots: *mut u64) -> u64 {
    let (np, nr) = (ty.params.len(), ty.results.len());
    // SAFETY: the arguments are the top np slots, and the results go to the same
    // place; the Jit and the store are reached by raw pointer, as in try_call.
    unsafe {
        let jp = (*ctx).jit;
        let sp = (*ctx).store;
        let args: alloc::vec::Vec<Value> = ty
            .params
            .iter()
            .enumerate()
            .map(|(k, t)| read_slot(*t, slot_ptr(slots, k)))
            .collect();
        let saved_vsp = (*jp).vsp;
        (*jp).vsp = (slots as usize - (*jp).vbase as usize) / SLOT + np.max(nr);
        let mem = (*ctx).mem_addr;
        let r = (&mut *sp).invoke(func, &args);
        (*jp).vsp = saved_vsp;
        set_memory(&*sp, &mut *ctx, mem);
        match r {
            Ok(out) => {
                for (k, v) in out.into_iter().enumerate() {
                    write_slot(slot_ptr(slots, k), v);
                }
                0
            }
            Err(t) => fail(ctx, t),
        }
    }
}

/// call_indirect: the table index is the slot after the arguments.
extern "sysv64" fn helper_call_indirect(
    ctx: *mut Ctx,
    type_idx: u64,
    slots: *mut u64,
    module: u64,
) -> u64 {
    // SAFETY: the module outlives its compiled code (the store keeps it); the store is the running one.
    let module = unsafe { &*(module as *const ModuleInst) };
    let store = unsafe { &*(*ctx).store };
    let (type_idx, table_idx) = (type_idx as u32, (type_idx >> 32) as u32);
    let ty = module.types[type_idx as usize].clone();
    let i = unsafe { *slot_ptr(slots, ty.params.len()) } as u32 as usize;
    let table = &store.tables[module.tables[table_idx as usize] as usize];
    let Some(slot) = table.elems.get(i) else {
        return fail(ctx, Trap::new("undefined element"));
    };
    let Some(f) = *slot else {
        return fail(ctx, Trap::new(&alloc::format!("uninitialized element {i}")));
    };
    if !crate::module::TypeCtx::sub_def(
        store,
        store.func_type_id(f),
        module.type_ids[type_idx as usize],
    ) {
        return fail(ctx, Trap::new("indirect call type mismatch"));
    }
    call_through(ctx, f, &ty, slots)
}

/// The table entry a call_indirect would call, checked the same way; for
/// return_call_indirect. Writes, after the table index, the function's
/// compiled code if it is compiled and in the same instance (so compiled code
/// can jump to it), else 0, then the function's address.
extern "sysv64" fn helper_tail_indirect(
    ctx: *mut Ctx,
    type_idx: u64,
    slots: *mut u64,
    module: u64,
) -> u64 {
    // SAFETY: as in helper_call_indirect; the two slots written are inside the
    // caller's frame (it counts them).
    let module_ref = unsafe { &*(module as *const ModuleInst) };
    let store = unsafe { &*(*ctx).store };
    let (type_idx, table_idx) = (type_idx as u32, (type_idx >> 32) as u32);
    let np = module_ref.types[type_idx as usize].params.len();
    let i = unsafe { *slot_ptr(slots, np) } as u32 as usize;
    let table = &store.tables[module_ref.tables[table_idx as usize] as usize];
    let Some(slot) = table.elems.get(i) else {
        return fail(ctx, Trap::new("undefined element"));
    };
    let Some(f) = *slot else {
        return fail(ctx, Trap::new(&alloc::format!("uninitialized element {i}")));
    };
    if !crate::module::TypeCtx::sub_def(
        store,
        store.func_type_id(f),
        module_ref.type_ids[type_idx as usize],
    ) {
        return fail(ctx, Trap::new("indirect call type mismatch"));
    }
    let same = matches!(&store.funcs[f as usize], FuncInst::Wasm { module: m, .. } if core::ptr::eq(m.as_ref(), module_ref));
    let code = if same {
        unsafe {
            let code: &Vec<u64> = &(*(*ctx).jit).code;
            code.get(f as usize).copied().unwrap_or(0)
        }
    } else {
        0
    };
    unsafe {
        *slot_ptr(slots, np) = code;
        *slot_ptr(slots, np + 1) = f as u64;
    }
    0
}

// SAFETY (these three): the slot is in the caller's frame; the store is the running one.
extern "sysv64" fn helper_global_get(ctx: *mut Ctx, global: u64, slot: *mut u64) -> u64 {
    unsafe {
        let store: &Store = &*(*ctx).store;
        write_slot(slot, store.globals[global as usize].value);
    }
    0
}

extern "sysv64" fn helper_global_set(ctx: *mut Ctx, global: u64, slot: *mut u64) -> u64 {
    unsafe {
        let store: &mut Store = &mut *(*ctx).store;
        let g = &mut store.globals[global as usize];
        g.value = read_slot(g.ty.ty, slot);
    }
    0
}

extern "sysv64" fn helper_memory_grow(ctx: *mut Ctx, mem: u64, slot: *mut u64) -> u64 {
    unsafe {
        let store: &mut Store = &mut *(*ctx).store;
        let r = store.memories[mem as usize].grow(*slot as u32 as u64);
        *slot = r as u32 as u64;
        set_memory(store, &mut *ctx, mem as u32);
    }
    0
}

/// Table, segment and bulk-memory instructions and saturating truncation, by the
/// interpreter's exec_store_op: `ins` points into the compiled function's body.
extern "sysv64" fn helper_store_op(ctx: *mut Ctx, ins: u64, slots: *mut u64, module: u64) -> u64 {
    use Instr::*;
    use ValType::I32;
    // SAFETY: the module (which owns the body `ins` points into) outlives its
    // compiled code; the operands are slots of the caller's frame; the store is the running one.
    unsafe {
        let ins = &*(ins as *const Instr);
        let module = &*(module as *const ModuleInst);
        let store: &mut crate::runtime::Store = &mut *(*ctx).store;
        let elem = |x: &u32| store.tables[module.tables[*x as usize] as usize].ty;
        let (params, result): (alloc::vec::Vec<ValType>, Option<ValType>) = match ins {
            TruncSat(k) => {
                let (_, from, to) = crate::opcodes::TRUNC_SAT[*k as usize];
                (alloc::vec![from], Some(to))
            }
            TableGet(x) => (alloc::vec![I32], Some(elem(x))),
            TableSet(x) => (alloc::vec![I32, elem(x)], None),
            TableSize(_) => (alloc::vec![], Some(I32)),
            TableGrow(x) => (alloc::vec![elem(x), I32], Some(I32)),
            TableFill(x) => (alloc::vec![I32, elem(x), I32], None),
            ElemDrop(_) | DataDrop(_) => (alloc::vec![], None),
            _ => (alloc::vec![I32, I32, I32], None),
        };
        let mut stack: alloc::vec::Vec<Value> = params
            .iter()
            .enumerate()
            .map(|(k, t)| read_slot(*t, slot_ptr(slots, k)))
            .collect();
        let r = crate::runtime::exec_store_op(store, module, ins, &mut stack);
        let mem = (*ctx).mem_addr;
        set_memory(store, &mut *ctx, mem);
        match r {
            Ok(()) => {
                if result.is_some() {
                    write_slot(slots, stack[0]);
                }
                0
            }
            Err(t) => fail(ctx, t),
        }
    }
}

/// A SIMD instruction by the interpreter's simd::exec_instr: `ins` points into
/// the compiled function's body, `slots` at its operands (results go there too).
extern "sysv64" fn helper_simd(ctx: *mut Ctx, ins: u64, slots: *mut u64) -> u64 {
    // SAFETY: as helper_store_op: the body outlives the code, the slots are the
    // caller's, and the store and its memory are the running ones.
    unsafe {
        let ins = &*(ins as *const Instr);
        let mut stack: alloc::vec::Vec<Value> = crate::simd::operand_types(ins)
            .iter()
            .enumerate()
            .map(|(k, t)| read_slot(*t, slot_ptr(slots, k)))
            .collect();
        let mem = if matches!(ins, Instr::SimdMem(..) | Instr::SimdMemLane(..)) {
            let store: &mut crate::runtime::Store = &mut *(*ctx).store;
            Some(&mut store.memories[(*ctx).mem_addr as usize].data[..])
        } else {
            None
        };
        match crate::simd::exec_instr(ins, &mut stack, mem) {
            Ok(_) => {
                for (k, v) in stack.into_iter().enumerate() {
                    write_slot(slot_ptr(slots, k), v);
                }
                0
            }
            Err(t) => fail(ctx, t),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::spec::Runner;

    /// Runs a script with the JIT (compiling after `threshold` calls) and returns failures.
    fn run(script: &str, threshold: u32) -> alloc::vec::Vec<alloc::string::String> {
        let mut r = Runner::new();
        r.store.jit = Some(super::Jit::new(threshold).unwrap());
        let res = r.run_script(script);
        assert!(res.passed > 0, "nothing ran");
        res.failures
            .iter()
            .map(|f| alloc::format!("line {}: {}", f.line, f.message))
            .collect()
    }

    const SCRIPT: &str = r#"
(module
  (memory 1)
  (global $g (mut i32) (i32.const 10))
  (table 2 funcref)
  (elem (i32.const 0) $sq $neg)
  (type $un (func (param i32) (result i32)))
  (func $sq (type $un) (i32.mul (local.get 0) (local.get 0)))
  (func $neg (type $un) (i32.sub (i32.const 0) (local.get 0)))
  (func (export "ind") (param i32 i32) (result i32) (call_indirect (type $un) (local.get 1) (local.get 0)))
  (func $fact (export "fact") (param i64) (result i64)
    (if (result i64) (i64.eqz (local.get 0)) (then (i64.const 1))
      (else (i64.mul (local.get 0) (call $fact (i64.sub (local.get 0) (i64.const 1)))))))
  (func (export "glob") (param i32) (result i32) (global.set $g (i32.add (global.get $g) (local.get 0))) (global.get $g))
  (func (export "mem") (param i32 i32) (result i32) (i32.store16 (local.get 0) (local.get 1)) (i32.load16_s (local.get 0)))
  (func (export "grow") (result i32) (drop (memory.grow (i32.const 1))) (i32.store (i32.const 70000) (i32.const 7)) (i32.load (i32.const 70000)))
  (func (export "div") (param i32 i32) (result i32) (i32.div_s (local.get 0) (local.get 1)))
  (func (export "rem") (param i64 i64) (result i64) (i64.rem_s (local.get 0) (local.get 1)))
  (func (export "sel") (param i32) (result i32) (select (i32.const 1) (i32.const 2) (local.get 0)))
  (func (export "tbl") (param i32) (result i32)
    (block $c (block $b (block $a (br_table $a $b $c (local.get 0))) (return (i32.const 100))) (return (i32.const 200))) (i32.const 300))
  (func (export "fl") (param f64 f64) (result i32) (f64.lt (local.get 0) (local.get 1)))
  (func (export "flne") (param f32 f32) (result i32) (f32.ne (local.get 0) (local.get 1)))
  (func (export "flop") (param f64) (result f64) (f64.div (f64.mul (local.get 0) (f64.const 3)) (f64.const 2)))
  (func (export "sqrt") (param f64) (result f64) (f64.sqrt (local.get 0)))
  (func $deep (export "deep") (param i32) (result i32) (i32.add (i32.const 1) (call $deep (local.get 0))))
  (func (export "oob") (result i32) (i32.load (i32.const 200000)))
  (func (export "unr") (unreachable))
)
(assert_return (invoke "ind" (i32.const 0) (i32.const 7)) (i32.const 49))
(assert_return (invoke "ind" (i32.const 1) (i32.const 7)) (i32.const -7))
(assert_trap (invoke "ind" (i32.const 5) (i32.const 7)) "undefined element")
(assert_return (invoke "fact" (i64.const 20)) (i64.const 2432902008176640000))
(assert_return (invoke "glob" (i32.const 5)) (i32.const 15))
(assert_return (invoke "glob" (i32.const 5)) (i32.const 20))
(assert_return (invoke "mem" (i32.const 8) (i32.const 0xffff)) (i32.const -1))
(assert_return (invoke "grow") (i32.const 7))
(assert_return (invoke "div" (i32.const -7) (i32.const 2)) (i32.const -3))
(assert_trap (invoke "div" (i32.const 1) (i32.const 0)) "integer divide by zero")
(assert_trap (invoke "div" (i32.const 0x80000000) (i32.const -1)) "integer overflow")
(assert_return (invoke "rem" (i64.const 0x8000000000000000) (i64.const -1)) (i64.const 0))
(assert_return (invoke "rem" (i64.const -7) (i64.const 2)) (i64.const -1))
(assert_return (invoke "sel" (i32.const 0)) (i32.const 2))
(assert_return (invoke "sel" (i32.const 9)) (i32.const 1))
(assert_return (invoke "tbl" (i32.const 0)) (i32.const 100))
(assert_return (invoke "tbl" (i32.const 1)) (i32.const 200))
(assert_return (invoke "tbl" (i32.const 99)) (i32.const 300))
(assert_return (invoke "fl" (f64.const 1) (f64.const 2)) (i32.const 1))
(assert_return (invoke "fl" (f64.const nan) (f64.const 2)) (i32.const 0))
(assert_return (invoke "flne" (f32.const nan) (f32.const nan)) (i32.const 1))
(assert_return (invoke "flop" (f64.const 0.1)) (f64.const 0.15000000000000002))
(assert_return (invoke "sqrt" (f64.const 2)) (f64.const 1.4142135623730951))
(assert_exhaustion (invoke "deep" (i32.const 0)) "call stack exhausted")
(assert_trap (invoke "oob") "out of bounds memory access")
(assert_trap (invoke "unr") "unreachable")
(assert_return (invoke "fact" (i64.const 5)) (i64.const 120))
"#;

    #[test]
    fn compiled_from_the_first_call() {
        assert_eq!(
            run(SCRIPT, 1),
            alloc::vec::Vec::<alloc::string::String>::new()
        );
    }

    /// With a threshold, compiled and interpreted functions call each other both ways.
    #[test]
    fn mixed_with_the_interpreter() {
        for t in [2, 3, 5] {
            assert_eq!(
                run(SCRIPT, t),
                alloc::vec::Vec::<alloc::string::String>::new(),
                "threshold {t}"
            );
        }
    }

    #[test]
    fn every_function_compiles_and_runs_natively() {
        let mut r = Runner::new();
        r.store.jit = Some(super::Jit::new(1).unwrap());
        r.run_script(SCRIPT);
        let s = &r.store.jit.as_ref().unwrap().stats;
        assert_eq!(s.not_compiled, 0);
        assert!(s.compiled >= 18, "{s:?}");
    }

    /// v128 values in every place a value can be: parameters, results, locals,
    /// globals, calls both ways, branches, select, memory; native and helper ops.
    const SIMD_SCRIPT: &str = r#"
(module
  (memory 1)
  (global $g (mut v128) (v128.const i32x4 1 2 3 4))
  (func $add (export "add") (param v128 v128) (result v128) (i32x4.add (local.get 0) (local.get 1)))
  (func (export "via-call") (param i32) (result i32)
    (i32x4.extract_lane 2 (call $add (i32x4.splat (local.get 0)) (global.get $g))))
  (func (export "glob") (result v128)
    (global.set $g (i32x4.mul (global.get $g) (global.get $g))) (global.get $g))
  (func (export "br") (param i32) (result v128)
    (block (result v128)
      (br_if 0 (v128.const i64x2 7 8) (local.get 0))
      (drop)
      (v128.const i64x2 9 10)))
  (func (export "sel") (param i32) (result v128)
    (select (v128.const i8x16 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1) (v128.const f32x4 1 2 3 4) (local.get 0)))
  (func (export "mem") (param i32) (result v128) (local v128)
    (v128.store offset=16 (local.get 0) (f32x4.mul (v128.const f32x4 1.5 2 -3 4) (v128.const f32x4 2 2 2 2)))
    (local.set 1 (v128.load offset=16 (local.get 0)))
    (local.get 1))
  (func (export "lanes") (param i32) (result i64)
    (i64x2.extract_lane 1 (i64x2.replace_lane 1 (v128.const i64x2 0 0) (i64.extend_i32_s (local.get 0)))))
  (func (export "helped") (param v128) (result v128) (i8x16.popcnt (i8x16.shuffle 15 14 13 12 11 10 9 8 7 6 5 4 3 2 1 0 (local.get 0) (local.get 0))))
  (func (export "bits") (param v128 v128 v128) (result v128) (v128.bitselect (local.get 0) (local.get 1) (local.get 2)))
  (func (export "cmp") (param v128 v128) (result v128) (f64x2.ge (local.get 0) (local.get 1)))
  (func (export "oob") (result v128) (v128.load (i32.const 65530)))
)
(assert_return (invoke "via-call" (i32.const 10)) (i32.const 13))
(assert_return (invoke "add" (v128.const i32x4 1 2 3 4) (v128.const i32x4 -1 -2 -3 -4)) (v128.const i32x4 0 0 0 0))
(assert_return (invoke "glob") (v128.const i32x4 1 4 9 16))
(assert_return (invoke "glob") (v128.const i32x4 1 16 81 256))
(assert_return (invoke "br" (i32.const 1)) (v128.const i64x2 7 8))
(assert_return (invoke "br" (i32.const 0)) (v128.const i64x2 9 10))
(assert_return (invoke "sel" (i32.const 1)) (v128.const i8x16 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1))
(assert_return (invoke "sel" (i32.const 0)) (v128.const f32x4 1 2 3 4))
(assert_return (invoke "mem" (i32.const 100)) (v128.const f32x4 3 4 -6 8))
(assert_return (invoke "lanes" (i32.const -5)) (i64.const -5))
(assert_return (invoke "helped" (v128.const i8x16 0 1 3 7 15 31 63 127 255 0 0 0 0 0 0 0)) (v128.const i8x16 0 0 0 0 0 0 0 8 7 6 5 4 3 2 1 0))
(assert_return (invoke "bits" (v128.const i64x2 -1 0) (v128.const i64x2 0 -1) (v128.const i64x2 0xff 0xff)) (v128.const i64x2 0xff 0xffffffffffffff00))
(assert_return (invoke "cmp" (v128.const f64x2 2 nan) (v128.const f64x2 1 1)) (v128.const i64x2 -1 0))
(assert_trap (invoke "oob") "out of bounds memory access")
"#;

    #[test]
    fn simd_compiled_and_mixed() {
        for t in [1, 2, 3] {
            assert_eq!(
                run(SIMD_SCRIPT, t),
                alloc::vec::Vec::<alloc::string::String>::new(),
                "threshold {t}"
            );
        }
        let mut r = Runner::new();
        r.store.jit = Some(super::Jit::new(1).unwrap());
        r.run_script(SIMD_SCRIPT);
        assert_eq!(r.store.jit.as_ref().unwrap().stats.not_compiled, 0);
    }

    /// Where the register cache (M17) can go wrong: a local read before it
    /// changes, more values in flight than registers, pinned locals across
    /// calls, comparisons branched on directly, and `x = x op y` in place.
    const REGS_SCRIPT: &str = r#"
(module
  (memory 1)
  (func (export "swap") (param i32 i32) (result i32 i32)
    (local.get 0) (local.get 1) (local.set 0) (local.set 1) (local.get 0) (local.get 1))
  (func (export "tee") (param i32) (result i32)
    (i32.add (local.get 0) (local.tee 0 (i32.const 5))))
  (func (export "alias") (param i32) (result i32)
    (local.get 0)
    (local.set 0 (i32.add (local.get 0) (i32.const 1)))
    (i32.sub (local.get 0)))
  (func (export "double") (param i64) (result i64)
    (local.set 0 (i64.add (local.get 0) (local.get 0))) (local.get 0))
  (func (export "pressure") (param $x i32) (result i32)
    (i32.add (i32.mul (local.get $x) (i32.const 1))
    (i32.add (i32.mul (local.get $x) (i32.const 2))
    (i32.add (i32.mul (local.get $x) (i32.const 3))
    (i32.add (i32.mul (local.get $x) (i32.const 4))
    (i32.add (i32.mul (local.get $x) (i32.const 5))
    (i32.add (i32.mul (local.get $x) (i32.const 6)) (i32.load (i32.const 0)))))))))
  (func $sq (param i32) (result i32) (i32.mul (local.get 0) (local.get 0)))
  ;; six hot locals (four pinned, two of them in caller-saved registers), a call in the loop
  (func (export "calls") (param $n i32) (result i64)
    (local $i i32) (local $a i32) (local $b i32) (local $c i64) (local $d i64)
    (loop $l
      (local.set $a (i32.add (local.get $a) (call $sq (local.get $i))))
      (local.set $b (i32.xor (local.get $b) (local.get $i)))
      (local.set $c (i64.add (local.get $c) (i64.extend_i32_u (local.get $a))))
      (local.set $d (i64.sub (local.get $d) (i64.extend_i32_s (local.get $b))))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.lt_u (local.get $i) (local.get $n))))
    (i64.add (i64.mul (local.get $c) (i64.const 1000)) (local.get $d)))
  (func (export "carry") (param i32) (result i32)
    (block (result i32)
      (br_if 0 (i32.const 7) (i32.lt_s (local.get 0) (i32.const 10)))
      (drop) (i32.const 8)))
  (func (export "not-lt") (param i32 i32) (result i32)
    (if (result i32) (i32.eqz (i32.lt_u (local.get 0) (local.get 1)))
      (then (i32.const 1)) (else (i32.const 0))))
  (func (export "flt") (param f64 f64) (result i32)
    (block (br_if 0 (f64.lt (local.get 0) (local.get 1))) (return (i32.const 0))) (i32.const 1))
  (func (export "fnge") (param f32 f32) (result i32) (i32.eqz (f32.ge (local.get 0) (local.get 1))))
  (func (export "farith") (param f32) (result f32)
    (f32.sub (f32.mul (local.get 0) (f32.const 3)) (f32.div (local.get 0) (f32.const 2))))
  (func (export "widths") (param i64) (result i64)
    (i64.add (i64.extend_i32_s (i32.wrap_i64 (local.get 0)))
      (i64.extend_i32_s (i32.wrap_i64 (i64.const 0x1_8000_0000)))))
  (func (export "cmp-stored") (param i32) (result i32)
    (local $t i32)
    (local.set $t (i32.gt_s (local.get 0) (i32.const 0)))
    (i32.add (local.get $t) (memory.size)))
  (func (export "null") (param externref) (result i32)
    (block (br_if 0 (ref.is_null (local.get 0))) (return (i32.const 0))) (i32.const 1))
  (func (export "shifts") (param i32 i64) (result i64)
    (i64.add (i64.extend_i32_u (i32.rotl (local.get 0) (i32.const 4)))
      (i64.shr_s (local.get 1) (i64.extend_i32_u (local.get 0)))))
  (data (i32.const 0) "\64\00\00\00")
)
(assert_return (invoke "swap" (i32.const 1) (i32.const 2)) (i32.const 2) (i32.const 1))
(assert_return (invoke "tee" (i32.const 10)) (i32.const 15))
(assert_return (invoke "alias" (i32.const 41)) (i32.const -1))
(assert_return (invoke "double" (i64.const 21)) (i64.const 42))
(assert_return (invoke "pressure" (i32.const 2)) (i32.const 142))
(assert_return (invoke "calls" (i32.const 100)) (i64.const 8332497500))
(assert_return (invoke "carry" (i32.const 3)) (i32.const 7))
(assert_return (invoke "carry" (i32.const 30)) (i32.const 8))
(assert_return (invoke "not-lt" (i32.const 1) (i32.const 2)) (i32.const 0))
(assert_return (invoke "not-lt" (i32.const -1) (i32.const 2)) (i32.const 1))
(assert_return (invoke "flt" (f64.const 1) (f64.const 2)) (i32.const 1))
(assert_return (invoke "flt" (f64.const nan) (f64.const 2)) (i32.const 0))
(assert_return (invoke "fnge" (f32.const nan) (f32.const 1)) (i32.const 1))
(assert_return (invoke "fnge" (f32.const 2) (f32.const 1)) (i32.const 0))
(assert_return (invoke "farith" (f32.const 2)) (f32.const 5))
(assert_return (invoke "widths" (i64.const 0x1_ffff_fffe)) (i64.const -2147483650))
(assert_return (invoke "cmp-stored" (i32.const 5)) (i32.const 2))
(assert_return (invoke "cmp-stored" (i32.const -5)) (i32.const 1))
(assert_return (invoke "null" (ref.null extern)) (i32.const 1))
(assert_return (invoke "null" (ref.extern 1)) (i32.const 0))
(assert_return (invoke "shifts" (i32.const 0x10000001) (i64.const -256)) (i64.const -111))
"#;

    #[test]
    fn registers_hold_values_correctly() {
        for t in [1, 2] {
            assert_eq!(
                run(REGS_SCRIPT, t),
                alloc::vec::Vec::<alloc::string::String>::new(),
                "threshold {t}"
            );
        }
        // The same answers from the interpreter alone.
        let mut r = Runner::new();
        let res = r.run_script(REGS_SCRIPT);
        assert!(res.failures.is_empty(), "{:?}", res.failures);
    }

    /// Tail calls (M18) a million deep, which only fit in constant native
    /// stack: to itself, between two functions, through a table, to another
    /// instance and to a host function.
    const TAIL_SCRIPT: &str = r#"
(module $other
  (func (export "id") (param i64) (result i64) (local.get 0)))
(register "other" $other)
(module
  (import "other" "id" (func $id (param i64) (result i64)))
  (import "spectest" "print_i32" (func $print (param i32)))
  (type $t (func (param i64 i64) (result i64)))
  (table funcref (elem $even-i $odd-i))
  (func $count (export "count") (param i64 i64) (result i64)
    (if (result i64) (i64.eqz (local.get 0)) (then (local.get 1))
      (else (return_call $count (i64.sub (local.get 0) (i64.const 1))
                                (i64.add (local.get 1) (i64.const 2))))))
  (func $even (export "even") (param i64) (result i32)
    (if (result i32) (i64.eqz (local.get 0)) (then (i32.const 1))
      (else (return_call $odd (i64.sub (local.get 0) (i64.const 1))))))
  (func $odd (param i64) (result i32)
    (if (result i32) (i64.eqz (local.get 0)) (then (i32.const 0))
      (else (return_call $even (i64.sub (local.get 0) (i64.const 1))))))
  (func $even-i (type $t)
    (if (result i64) (i64.eqz (local.get 0)) (then (local.get 1))
      (else (return_call_indirect (type $t)
        (i64.sub (local.get 0) (i64.const 1)) (i64.add (local.get 1) (i64.const 1)) (i32.const 1)))))
  (func $odd-i (type $t)
    (if (result i64) (i64.eqz (local.get 0)) (then (i64.sub (i64.const 0) (local.get 1)))
      (else (return_call_indirect (type $t)
        (i64.sub (local.get 0) (i64.const 1)) (i64.add (local.get 1) (i64.const 1)) (i32.const 0)))))
  (func (export "indirect") (param i64) (result i64)
    (return_call_indirect (type $t) (local.get 0) (i64.const 0) (i32.const 0)))
  (func (export "bad") (param i32) (result i64)
    (return_call_indirect (type $t) (i64.const 1) (i64.const 0) (local.get 0)))
  (func (export "away") (param i64) (result i64) (return_call $id (local.get 0)))
  (func (export "host") (param i32) (return_call $print (local.get 0)))
)
(assert_return (invoke "count" (i64.const 1000000) (i64.const 0)) (i64.const 2000000))
(assert_return (invoke "even" (i64.const 1000001)) (i32.const 0))
(assert_return (invoke "indirect" (i64.const 1000000)) (i64.const 1000000))
(assert_return (invoke "indirect" (i64.const 1000001)) (i64.const -1000001))
(assert_trap (invoke "bad" (i32.const 9)) "undefined element")
(assert_return (invoke "away" (i64.const 42)) (i64.const 42))
(assert_return (invoke "host" (i32.const 7)))
"#;

    #[test]
    fn tail_calls_run_in_constant_stack() {
        for t in [1, 2] {
            assert_eq!(
                run(TAIL_SCRIPT, t),
                alloc::vec::Vec::<alloc::string::String>::new(),
                "threshold {t}"
            );
        }
        let mut r = Runner::new();
        r.store.jit = Some(super::Jit::new(1).unwrap());
        r.run_script(TAIL_SCRIPT);
        assert_eq!(r.store.jit.as_ref().unwrap().stats.not_compiled, 0);
    }

    /// On-stack replacement (M19): each function here is called once, so only a
    /// long loop can move it into compiled code, with whatever is live then:
    /// locals of every type, operands under the loop, the loop's parameters,
    /// open blocks, memory, a caller still interpreted, and a later trap.
    const OSR_SCRIPT: &str = r#"
(module
  (memory 1)
  (func (export "sum") (param $n i32) (result i64)
    (local $i i32) (local $s i64) (local $f f64) (local $v v128)
    (local.set $v (v128.const i32x4 1 2 3 4))
    (loop $l
      (local.set $s (i64.add (local.get $s) (i64.extend_i32_u (local.get $i))))
      (local.set $f (f64.add (local.get $f) (f64.const 0.5)))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.lt_u (local.get $i) (local.get $n))))
    (i64.add (local.get $s)
      (i64.add (i64.trunc_f64_s (local.get $f)) (i64.extend_i32_u (i32x4.extract_lane 3 (local.get $v))))))
  (func (export "under") (param $n i32) (result i32)
    (i32.const 1000000)
    (block $out (result i32)
      (i32.const 3)
      (i32.const 0)
      (loop $l (param i32) (result i32)
        (local.set $n (i32.sub (local.get $n) (i32.const 1)))
        (if (i32.eqz (local.get $n)) (then (br $out (i32.const 7))))
        (i32.add (i32.const 2))
        (br $l))
      (i32.mul))
    (i32.add))
  (func $fill (param $n i32)
    (local $i i32)
    (loop $l
      (i32.store8 (local.get $i) (local.get $i))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.lt_u (local.get $i) (local.get $n)))))
  (func (export "caller") (param $n i32) (result i32)
    (call $fill (local.get $n))
    (i32.add (i32.load8_u (i32.const 250)) (i32.const 1)))
  (func (export "trap") (param $n i32) (result i32)
    (local $i i32)
    (loop $l
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.lt_u (local.get $i) (local.get $n))))
    (i32.div_u (local.get $i) (i32.const 0)))
)
(assert_return (invoke "sum" (i32.const 5000)) (i64.const 12500004))
(assert_return (invoke "under" (i32.const 3000)) (i32.const 1000007))
(assert_return (invoke "caller" (i32.const 4000)) (i32.const 251))
(assert_trap (invoke "trap" (i32.const 3000)) "integer divide by zero")
"#;

    #[test]
    fn long_loops_move_into_compiled_code() {
        // Never compiled at a call: only on-stack replacement compiles.
        let mut r = Runner::new();
        r.store.jit = Some(super::Jit::new(u32::MAX).unwrap());
        let res = r.run_script(OSR_SCRIPT);
        assert!(res.failures.is_empty(), "{:?}", res.failures);
        let s = &r.store.jit.as_ref().unwrap().stats;
        assert_eq!(s.osr_entries, 4, "{s:?}");
        // And the interpreter alone agrees.
        let res = Runner::new().run_script(OSR_SCRIPT);
        assert!(res.failures.is_empty(), "{:?}", res.failures);
    }

    #[test]
    fn the_benchmarks_agree_with_the_interpreter() {
        for b in crate::bench::BENCHES {
            let small = crate::bench::Bench {
                arg: b.arg.min(20),
                ..*b
            };
            let i = crate::bench::run(&small, crate::bench::Engine::Interpreter).unwrap();
            let j = crate::bench::run(&small, crate::bench::Engine::Jit).unwrap();
            let o = crate::bench::run(&small, crate::bench::Engine::Osr).unwrap();
            assert_eq!(i.result, j.result, "{}", b.name);
            assert_eq!(i.result, o.result, "{}", b.name);
        }
    }
}
