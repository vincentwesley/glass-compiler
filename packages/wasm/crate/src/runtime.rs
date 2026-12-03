//! The WebAssembly store, instantiation and a steppable interpreter.
//!
//! Execution keeps every piece of machine state explicit (value stack, call
//! frames with their locals, label stack, program counter) so the debugger can
//! stop after any single instruction and show exactly what the machine holds.

#[allow(unused_imports)]
use crate::prelude::*;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;

use crate::exec::{exec_num, load, store as store_mem};
use crate::module::*;
use crate::simd;

pub const PAGE: usize = 65536;
pub const MAX_PAGES: u32 = 65536;
/// Deep enough for real programs, shallow enough to stop runaway recursion quickly.
pub const MAX_FRAMES: usize = 1024;
/// The most elements a table may grow to (the spec's limit is 2^32 - 1; growing past this fails, as a host may).
pub const MAX_TABLE: u32 = 10_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Trap(pub String);

impl Trap {
    pub fn new(m: &str) -> Self {
        Trap(m.to_string())
    }
}

/// Why instantiation failed: a link error ("unlinkable") or a trap while initialising.
#[derive(Debug, Clone, PartialEq)]
pub enum InstantiateError {
    Unlinkable(String),
    Trap(Trap),
}

pub type HostFn = Rc<dyn Fn(&mut Store, &[Value]) -> Result<Vec<Value>, Trap>>;

pub enum FuncInst {
    Wasm {
        ty: FuncType,
        module: Rc<ModuleInst>,
        code: Rc<Func>,
        index: u32,
    },
    Host {
        ty: FuncType,
        name: String,
        f: HostFn,
    },
}

impl FuncInst {
    pub fn ty(&self) -> &FuncType {
        match self {
            FuncInst::Wasm { ty, .. } | FuncInst::Host { ty, .. } => ty,
        }
    }
}

/// A table of references: function addresses (funcref) or host references
/// (externref), each possibly null.
pub struct TableInst {
    pub ty: ValType,
    pub elems: Vec<Option<u32>>,
    pub max: Option<u32>,
}

impl TableInst {
    pub fn get(&self, i: usize) -> Option<Value> {
        self.elems.get(i).map(|r| ref_value(self.ty, *r))
    }
}

/// A reference of type `ty` as a value.
pub fn ref_value(ty: ValType, r: Option<u32>) -> Value {
    if ty == ValType::ExternRef {
        Value::ExternRef(r)
    } else {
        Value::FuncRef(r)
    }
}

/// The reference inside a reference value.
pub fn ref_of(v: Value) -> Option<u32> {
    match v {
        Value::FuncRef(r) | Value::ExternRef(r) => r,
        _ => unreachable!("validated: a reference"),
    }
}

/// table.init: copies `n` references from `seg[s..]` to `table[d..]`, or fails if either range is out of bounds.
pub fn table_init(
    table: &mut TableInst,
    seg: &ElemInst,
    d: u32,
    s: u32,
    n: u32,
) -> Result<(), Trap> {
    let (d, s, n) = (d as usize, s as usize, n as usize);
    if s.checked_add(n).is_none_or(|e| e > seg.items.len())
        || d.checked_add(n).is_none_or(|e| e > table.elems.len())
    {
        return Err(Trap::new("out of bounds table access"));
    }
    table.elems[d..d + n].copy_from_slice(&seg.items[s..s + n]);
    Ok(())
}

/// An element segment's references, until `elem.drop` (or instantiation, for active and declarative ones) empties it.
pub struct ElemInst {
    pub ty: ValType,
    pub items: Vec<Option<u32>>,
}

pub struct MemInst {
    pub data: Vec<u8>,
    pub max: Option<u32>,
}

impl MemInst {
    /// memory.grow: the old size in pages, or -1 (and no change) past the limit
    /// or when the host can't provide the memory.
    pub fn grow(&mut self, delta: u32) -> i32 {
        let old = self.pages();
        let limit = self.max.unwrap_or(MAX_PAGES).min(MAX_PAGES);
        match old.checked_add(delta) {
            Some(new) if new <= limit && grow_to(&mut self.data, new) => old as i32,
            _ => -1,
        }
    }

    pub fn pages(&self) -> u32 {
        (self.data.len() / PAGE) as u32
    }
}

pub struct GlobalInst {
    pub ty: GlobalType,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternVal {
    Func(u32),
    Table(u32),
    Memory(u32),
    Global(u32),
}

impl ExternVal {
    pub fn kind(&self) -> ExternKind {
        match self {
            ExternVal::Func(_) => ExternKind::Func,
            ExternVal::Table(_) => ExternKind::Table,
            ExternVal::Memory(_) => ExternKind::Memory,
            ExternVal::Global(_) => ExternKind::Global,
        }
    }
}

/// A module after instantiation: its index spaces mapped to store addresses.
/// A module's exports by name.
pub type Exports = BTreeMap<String, ExternVal>;

pub struct ModuleInst {
    pub types: Vec<FuncType>,
    pub funcs: Vec<u32>,
    pub tables: Vec<u32>,
    pub memories: Vec<u32>,
    pub globals: Vec<u32>,
    pub elems: Vec<u32>,
    pub datas: Vec<u32>,
    pub exports: BTreeMap<String, ExternVal>,
}

#[derive(Default)]
pub struct Store {
    pub funcs: Vec<FuncInst>,
    pub tables: Vec<TableInst>,
    pub memories: Vec<MemInst>,
    pub globals: Vec<GlobalInst>,
    pub elems: Vec<ElemInst>,
    /// Data segments' bytes, until `data.drop` (or instantiation, for active ones) empties them.
    pub datas: Vec<Vec<u8>>,
    /// Lines printed by host functions (the spectest `print*` imports, `pane.print`, `c.write`).
    pub output: Vec<String>,
    /// Bytes written after the last newline (`c.write`).
    pub pending: Vec<u8>,
    /// Set when a C program calls `exit` (see c_host.rs).
    pub exit_code: Option<i32>,
    /// When set, program output goes here as it is written, instead of into
    /// `output` and `pending` (Glass Kernel's `wasm` program writes it to the UART).
    pub echo: Option<fn(&[u8])>,
    /// When set, hot functions run as machine code (see jit/mod.rs).
    #[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
    pub jit: Option<alloc::boxed::Box<crate::jit::Jit>>,
}

/// `pages` of zeroed memory, or None if it doesn't fit in this machine's address space.
fn zeroed_bytes(pages: u32) -> Option<Vec<u8>> {
    let bytes = usize::try_from(pages as u64 * PAGE as u64).ok()?;
    let mut v = Vec::new();
    v.try_reserve_exact(bytes).ok()?;
    v.resize(bytes, 0);
    Some(v)
}

/// Grows memory to `pages`; false (and nothing changes) when the host can't provide it.
fn grow_to(data: &mut Vec<u8>, pages: u32) -> bool {
    let Ok(bytes) = usize::try_from(pages as u64 * PAGE as u64) else {
        return false;
    };
    if data
        .try_reserve_exact(bytes.saturating_sub(data.len()))
        .is_err()
    {
        return false;
    }
    data.resize(bytes, 0);
    true
}

fn table_fits(have: &TableInst, want: TableType) -> bool {
    let len = have.elems.len() as u32;
    have.ty == want.elem
        && len >= want.limits.min
        && match want.limits.max {
            None => true,
            Some(wmax) => have.max.is_some_and(|m| m <= wmax),
        }
}

fn memory_fits(have: &MemInst, want: Limits) -> bool {
    have.pages() >= want.min
        && match want.max {
            None => true,
            Some(wmax) => have.max.is_some_and(|m| m <= wmax),
        }
}

impl Store {
    pub fn add_host_func(&mut self, name: &str, ty: FuncType, f: HostFn) -> u32 {
        self.funcs.push(FuncInst::Host {
            ty,
            name: name.to_string(),
            f,
        });
        self.funcs.len() as u32 - 1
    }

    pub fn add_table(&mut self, t: TableType) -> u32 {
        self.tables.push(TableInst {
            ty: t.elem,
            elems: vec![None; t.limits.min as usize],
            max: t.limits.max,
        });
        self.tables.len() as u32 - 1
    }

    /// Allocates a memory. Fails (rather than aborting) when this machine can't
    /// hold it: 65,536 pages is 4 GiB, more than a 32-bit browser build can address.
    pub fn add_memory(&mut self, limits: Limits) -> Result<u32, Trap> {
        let data = zeroed_bytes(limits.min)
            .ok_or_else(|| Trap::new("out of memory: can't allocate the initial memory"))?;
        self.memories.push(MemInst {
            data,
            max: limits.max,
        });
        Ok(self.memories.len() as u32 - 1)
    }

    pub fn add_global(&mut self, ty: GlobalType, value: Value) -> u32 {
        self.globals.push(GlobalInst { ty, value });
        self.globals.len() as u32 - 1
    }

    /// Instantiates a validated module against `imports` (one per import, in order)
    /// and runs its start function.
    pub fn instantiate(
        &mut self,
        m: &Module,
        imports: &[ExternVal],
    ) -> Result<Rc<ModuleInst>, InstantiateError> {
        if imports.len() != m.imports.len() {
            return Err(InstantiateError::Unlinkable("unknown import".into()));
        }
        let mut inst = ModuleInst {
            types: m.types.clone(),
            funcs: Vec::new(),
            tables: Vec::new(),
            memories: Vec::new(),
            globals: Vec::new(),
            elems: Vec::new(),
            datas: Vec::new(),
            exports: BTreeMap::new(),
        };
        let bad = |what: &str| {
            Err(InstantiateError::Unlinkable(format!(
                "incompatible import type: {what}"
            )))
        };
        for (imp, ext) in m.imports.iter().zip(imports) {
            match (&imp.desc, *ext) {
                (ImportDesc::Func(t), ExternVal::Func(a)) => {
                    if *self.funcs[a as usize].ty() != m.types[*t as usize] {
                        return bad("function signature");
                    }
                    inst.funcs.push(a);
                }
                (ImportDesc::Table(t), ExternVal::Table(a)) => {
                    if !table_fits(&self.tables[a as usize], *t) {
                        return bad("table limits");
                    }
                    inst.tables.push(a);
                }
                (ImportDesc::Memory(l), ExternVal::Memory(a)) => {
                    if !memory_fits(&self.memories[a as usize], *l) {
                        return bad("memory limits");
                    }
                    inst.memories.push(a);
                }
                (ImportDesc::Global(g), ExternVal::Global(a)) => {
                    if self.globals[a as usize].ty != *g {
                        return bad("global type");
                    }
                    inst.globals.push(a);
                }
                _ => return bad("kind"),
            }
        }

        // Functions refer back to their instance, so build it in two steps.
        let first_func = self.funcs.len() as u32;
        for i in 0..m.funcs.len() {
            inst.funcs.push(first_func + i as u32);
        }
        for t in &m.tables {
            inst.tables.push(self.add_table(*t));
        }
        for l in &m.memories {
            inst.memories
                .push(self.add_memory(*l).map_err(InstantiateError::Trap)?);
        }
        for g in &m.globals {
            let v = self.eval_const(&inst, &g.init);
            inst.globals.push(self.add_global(g.ty, v));
        }
        // Segment instances (their expressions may name the instance's functions).
        for e in &m.elems {
            let items = e
                .init
                .iter()
                .map(|x| ref_of(self.eval_const(&inst, x)))
                .collect();
            self.elems.push(ElemInst { ty: e.ty, items });
            inst.elems.push(self.elems.len() as u32 - 1);
        }
        for d in &m.datas {
            self.datas.push(d.bytes.clone());
            inst.datas.push(self.datas.len() as u32 - 1);
        }
        for e in &m.exports {
            let v = match e.kind {
                ExternKind::Func => ExternVal::Func(inst.funcs[e.index as usize]),
                ExternKind::Table => ExternVal::Table(inst.tables[e.index as usize]),
                ExternKind::Memory => ExternVal::Memory(inst.memories[e.index as usize]),
                ExternKind::Global => ExternVal::Global(inst.globals[e.index as usize]),
            };
            inst.exports.insert(e.name.clone(), v);
        }
        let inst = Rc::new(inst);
        for (i, f) in m.funcs.iter().enumerate() {
            self.funcs.push(FuncInst::Wasm {
                ty: m.types[f.type_idx as usize].clone(),
                module: inst.clone(),
                code: Rc::new(f.clone()),
                index: (m.imported(ExternKind::Func) + i) as u32,
            });
        }

        // In order, active segments are copied in (as table.init / memory.init
        // would: one that does not fit traps, the earlier ones already written)
        // and then dropped, as declarative ones are.
        let trap = |m: &str| InstantiateError::Trap(Trap::new(m));
        for (i, e) in m.elems.iter().enumerate() {
            let a = inst.elems[i] as usize;
            match &e.mode {
                SegMode::Active { index, offset } => {
                    let Value::I32(off) = self.eval_const(&inst, offset) else {
                        unreachable!()
                    };
                    let n = self.elems[a].items.len();
                    let t = inst.tables[*index as usize] as usize;
                    table_init(&mut self.tables[t], &self.elems[a], off as u32, 0, n as u32)
                        .map_err(|_| trap("out of bounds table access"))?;
                    self.elems[a].items.clear();
                }
                SegMode::Declarative => self.elems[a].items.clear(),
                SegMode::Passive => {}
            }
        }
        for (i, d) in m.datas.iter().enumerate() {
            let a = inst.datas[i] as usize;
            if let SegMode::Active { index, offset } = &d.mode {
                let Value::I32(off) = self.eval_const(&inst, offset) else {
                    unreachable!()
                };
                let mem = &mut self.memories[inst.memories[*index as usize] as usize];
                let (at, n) = (off as u32 as usize, self.datas[a].len());
                if at as u64 + n as u64 > mem.data.len() as u64 {
                    return Err(trap("out of bounds memory access"));
                }
                mem.data[at..at + n].copy_from_slice(&self.datas[a]);
                self.datas[a].clear();
            }
        }
        if let Some(s) = m.start {
            self.invoke(inst.funcs[s as usize], &[])
                .map_err(InstantiateError::Trap)?;
        }
        Ok(inst)
    }

    fn eval_const(&self, inst: &ModuleInst, expr: &[Instr]) -> Value {
        match expr[0] {
            Instr::I32Const(v) => Value::I32(v),
            Instr::I64Const(v) => Value::I64(v),
            Instr::F32Const(v) => Value::F32(v),
            Instr::F64Const(v) => Value::F64(v),
            Instr::V128Const(v) => Value::V128(v),
            Instr::GlobalGet(x) => self.globals[inst.globals[x as usize] as usize].value,
            Instr::RefNull(t) => Value::default_of(t),
            Instr::RefFunc(f) => Value::FuncRef(Some(inst.funcs[f as usize])),
            _ => unreachable!("validated constant expression"),
        }
    }

    /// Calls a function to completion.
    pub fn invoke(&mut self, func: u32, args: &[Value]) -> Result<Vec<Value>, Trap> {
        let mut t = Thread::default();
        t.start(self, func, args)?;
        while !t.done() {
            t.step(self)?;
        }
        Ok(t.results())
    }
}

/// A label on the label stack.
#[derive(Clone, Debug)]
pub struct Label {
    /// Values a branch to this label carries.
    pub arity: usize,
    /// Where a branch goes: the loop instruction itself (re-entered), or the block's `end`.
    pub target: usize,
    pub is_loop: bool,
    /// Value-stack height when the label was entered.
    pub height: usize,
    /// The pc of the block, loop or if that opened it (for the debugger).
    pub start: usize,
}

#[derive(Clone)]
pub struct Frame {
    /// Store address of the function.
    pub func: u32,
    /// The function's index in its module's function index space.
    pub code_index: u32,
    pub module: Rc<ModuleInst>,
    pub code: Rc<Func>,
    pub pc: usize,
    pub locals: Vec<Value>,
    pub arity: usize,
    /// Label-stack and value-stack heights when the frame was entered.
    pub label_base: usize,
    pub stack_base: usize,
}

/// One thread of execution: everything the debugger shows.
#[derive(Default)]
pub struct Thread {
    pub stack: Vec<Value>,
    pub frames: Vec<Frame>,
    pub labels: Vec<Label>,
    pub steps: u64,
    /// The memory access made by the last step: (effective address, bytes, was it a write).
    pub last_mem: Option<(u64, u32, bool)>,
    results: Vec<Value>,
}

impl Thread {
    pub fn done(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn results(&self) -> Vec<Value> {
        self.results.clone()
    }

    /// Pushes the arguments and enters `func` (host functions run immediately).
    pub fn start(&mut self, store: &mut Store, func: u32, args: &[Value]) -> Result<(), Trap> {
        let ty = store.funcs[func as usize].ty().clone();
        if args.len() != ty.params.len() || args.iter().zip(&ty.params).any(|(a, t)| a.ty() != *t) {
            return Err(Trap::new("argument type mismatch"));
        }
        self.stack.extend_from_slice(args);
        self.call(store, func)?;
        if self.frames.is_empty() {
            self.results = self.stack.drain(..).collect();
        }
        Ok(())
    }

    fn call(&mut self, store: &mut Store, func: u32) -> Result<(), Trap> {
        // With the JIT on, a WebAssembly function may run as machine code instead.
        #[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
        if store.jit.is_some() && matches!(store.funcs[func as usize], FuncInst::Wasm { .. }) {
            if let Some(r) = crate::jit::try_call(store, func, &mut self.stack) {
                return r;
            }
        }
        self.call_interpreted(store, func)
    }

    fn call_interpreted(&mut self, store: &mut Store, func: u32) -> Result<(), Trap> {
        match &store.funcs[func as usize] {
            FuncInst::Host { ty, f, .. } => {
                let n = ty.params.len();
                let args: Vec<Value> = self.stack.split_off(self.stack.len() - n);
                let f = f.clone();
                let out = f(store, &args)?;
                self.stack.extend(out);
                Ok(())
            }
            FuncInst::Wasm {
                ty,
                module,
                code,
                index,
            } => {
                if self.frames.len() >= MAX_FRAMES {
                    return Err(Trap::new("call stack exhausted"));
                }
                let n = ty.params.len();
                let mut locals: Vec<Value> = self.stack.split_off(self.stack.len() - n);
                locals.extend(code.locals.iter().map(|t| Value::default_of(*t)));
                self.frames.push(Frame {
                    func,
                    code_index: *index,
                    module: module.clone(),
                    code: code.clone(),
                    pc: 0,
                    locals,
                    arity: ty.results.len(),
                    label_base: self.labels.len(),
                    stack_base: self.stack.len(),
                });
                Ok(())
            }
        }
    }

    /// Leaves the current function, keeping its results on the stack.
    fn return_from(&mut self) {
        let f = self.frames.pop().unwrap();
        let results = self.stack.split_off(self.stack.len() - f.arity);
        self.stack.truncate(f.stack_base);
        self.stack.extend(results);
        self.labels.truncate(f.label_base);
        if self.frames.is_empty() {
            self.results = self.stack.drain(..).collect();
        }
    }

    fn branch(&mut self, depth: u32) {
        // The function body is the outermost label: branching to it returns.
        let open = self.labels.len() - self.frames.last().unwrap().label_base;
        if depth as usize == open {
            self.return_from();
            return;
        }
        let idx = self.labels.len() - 1 - depth as usize;
        let label = self.labels[idx].clone();
        let vals = self.stack.split_off(self.stack.len() - label.arity);
        self.stack.truncate(label.height);
        self.stack.extend(vals);
        self.labels.truncate(idx);
        let frame = self.frames.last_mut().unwrap();
        // Loops are re-entered (their label is pushed again); blocks continue after their end.
        frame.pc = if label.is_loop {
            label.target
        } else {
            label.target + 1
        };
    }

    fn pop(&mut self) -> Value {
        self.stack.pop().expect("validated code never underflows")
    }
    fn pop_i32(&mut self) -> i32 {
        match self.pop() {
            Value::I32(v) => v,
            v => unreachable!("expected i32, got {v:?}"),
        }
    }

    /// Executes exactly one instruction of the innermost frame.
    pub fn step(&mut self, store: &mut Store) -> Result<(), Trap> {
        let frame = self.frames.last().unwrap();
        let pc = frame.pc;
        let code = frame.code.clone();
        let module = frame.module.clone();
        self.steps += 1;
        self.last_mem = None;
        let ins = &code.body[pc];
        self.frames.last_mut().unwrap().pc = pc + 1;
        use Instr::*;
        match ins {
            Unreachable => return Err(Trap::new("unreachable")),
            Nop => {}
            Block { ty, end } => {
                // A block's parameters stay on the stack, inside it.
                let (np, nr) = ty.arity(&module.types);
                self.labels.push(Label {
                    arity: nr,
                    target: *end as usize,
                    is_loop: false,
                    height: self.stack.len() - np,
                    start: pc,
                })
            }
            Loop { ty, .. } => {
                // A branch back to a loop carries its parameters.
                let (np, _) = ty.arity(&module.types);
                self.labels.push(Label {
                    arity: np,
                    target: pc,
                    is_loop: true,
                    height: self.stack.len() - np,
                    start: pc,
                })
            }
            If { ty, else_, end } => {
                let c = self.pop_i32();
                let (np, nr) = ty.arity(&module.types);
                let label = Label {
                    arity: nr,
                    target: *end as usize,
                    is_loop: false,
                    height: self.stack.len() - np,
                    start: pc,
                };
                if c != 0 {
                    self.labels.push(label);
                } else if else_ != end {
                    self.labels.push(label);
                    self.frames.last_mut().unwrap().pc = *else_ as usize + 1;
                } else {
                    self.frames.last_mut().unwrap().pc = *end as usize + 1;
                }
            }
            Else { end } => {
                // Reached the end of the then-branch: leave the if.
                self.labels.pop();
                self.frames.last_mut().unwrap().pc = *end as usize + 1;
            }
            End => {
                if self.labels.len() > self.frames.last().unwrap().label_base {
                    self.labels.pop();
                } else {
                    self.return_from();
                }
            }
            Br(l) => self.branch(*l),
            BrIf(l) => {
                if self.pop_i32() != 0 {
                    self.branch(*l);
                }
            }
            BrTable(ls, default) => {
                let i = self.pop_i32() as u32 as usize;
                let l = ls.get(i).copied().unwrap_or(*default);
                self.branch(l);
            }
            Return => self.return_from(),
            Call(x) => self.call(store, module.funcs[*x as usize])?,
            CallIndirect(t, x) => {
                let i = self.pop_i32() as u32 as usize;
                let table = &store.tables[module.tables[*x as usize] as usize];
                let Some(slot) = table.elems.get(i) else {
                    return Err(Trap::new("undefined element"));
                };
                let Some(f) = *slot else {
                    return Err(Trap::new(&format!("uninitialized element {i}")));
                };
                if *store.funcs[f as usize].ty() != module.types[*t as usize] {
                    return Err(Trap::new("indirect call type mismatch"));
                }
                self.call(store, f)?;
            }
            Drop => {
                self.pop();
            }
            Select | SelectT(_) => {
                let c = self.pop_i32();
                let b = self.pop();
                let a = self.pop();
                self.stack.push(if c != 0 { a } else { b });
            }
            LocalGet(x) => {
                let v = self.frames.last().unwrap().locals[*x as usize];
                self.stack.push(v);
            }
            LocalSet(x) => {
                let v = self.pop();
                self.frames.last_mut().unwrap().locals[*x as usize] = v;
            }
            LocalTee(x) => {
                let v = *self.stack.last().unwrap();
                self.frames.last_mut().unwrap().locals[*x as usize] = v;
            }
            GlobalGet(x) => self
                .stack
                .push(store.globals[module.globals[*x as usize] as usize].value),
            GlobalSet(x) => {
                let v = self.pop();
                store.globals[module.globals[*x as usize] as usize].value = v;
            }
            Instr::Load(op, arg) => {
                let addr = self.pop_i32();
                self.last_mem = Some((
                    addr as u32 as u64 + arg.offset as u64,
                    crate::opcodes::mem_op(*op).unwrap().bytes,
                    false,
                ));
                let mem = &store.memories[module.memories[0] as usize];
                let v = load(&mem.data, *op, addr, arg.offset)?;
                self.stack.push(v);
            }
            Instr::Store(op, arg) => {
                let v = self.pop();
                let addr = self.pop_i32();
                self.last_mem = Some((
                    addr as u32 as u64 + arg.offset as u64,
                    crate::opcodes::mem_op(*op).unwrap().bytes,
                    true,
                ));
                let mem = &mut store.memories[module.memories[0] as usize];
                store_mem(&mut mem.data, *op, addr, arg.offset, v)?;
            }
            MemorySize => {
                let mem = &store.memories[module.memories[0] as usize];
                self.stack.push(Value::I32(mem.pages() as i32));
            }
            MemoryGrow => {
                let delta = self.pop_i32() as u32;
                let r = store.memories[module.memories[0] as usize].grow(delta);
                self.stack.push(Value::I32(r));
            }
            I32Const(v) => self.stack.push(Value::I32(*v)),
            I64Const(v) => self.stack.push(Value::I64(*v)),
            F32Const(v) => self.stack.push(Value::F32(*v)),
            F64Const(v) => self.stack.push(Value::F64(*v)),
            RefNull(t) => self.stack.push(Value::default_of(*t)),
            RefIsNull => {
                let null = ref_of(self.pop()).is_none();
                self.stack.push(Value::I32(null as i32));
            }
            RefFunc(f) => self
                .stack
                .push(Value::FuncRef(Some(module.funcs[*f as usize]))),
            TruncSat(_) | TableGet(_) | TableSet(_) | TableSize(_) | TableGrow(_)
            | TableFill(_) | TableCopy(..) | TableInit(..) | ElemDrop(_) | MemoryInit(_)
            | DataDrop(_) | MemoryCopy | MemoryFill => {
                exec_store_op(store, &module, ins, &mut self.stack)?
            }
            Num(op) => exec_num(&mut self.stack, *op)?,
            V128Const(_) | Shuffle(_) | SimdLane(..) | Simd(_) => {
                simd::exec_instr(ins, &mut self.stack, None)?;
            }
            SimdMem(..) | SimdMemLane(..) => {
                let mem = &mut store.memories[module.memories[0] as usize].data;
                self.last_mem = simd::exec_instr(ins, &mut self.stack, Some(mem))?;
            }
        }
        Ok(())
    }
}

/// The WebAssembly 2.0 instructions that work on the store (tables, segments,
/// bulk memory) and saturating truncation, on an operand stack: shared by the
/// interpreter and the JIT's helper.
pub(crate) fn exec_store_op(
    store: &mut Store,
    module: &ModuleInst,
    ins: &Instr,
    stack: &mut Vec<Value>,
) -> Result<(), Trap> {
    use Instr::*;
    fn pop(stack: &mut Vec<Value>) -> Value {
        stack.pop().expect("validated: operand stack underflow")
    }
    fn pop_i32(stack: &mut Vec<Value>) -> i32 {
        match pop(stack) {
            Value::I32(v) => v,
            v => unreachable!("validated: expected i32, got {v}"),
        }
    }
    match ins {
        TruncSat(k) => crate::exec::exec_trunc_sat(stack, *k),
        TableGet(x) => {
            let i = pop_i32(stack) as u32 as usize;
            let t = &store.tables[module.tables[*x as usize] as usize];
            let v = t
                .get(i)
                .ok_or_else(|| Trap::new("out of bounds table access"))?;
            stack.push(v);
        }
        TableSet(x) => {
            let v = ref_of(pop(stack));
            let i = pop_i32(stack) as u32 as usize;
            let t = &mut store.tables[module.tables[*x as usize] as usize];
            *t.elems
                .get_mut(i)
                .ok_or_else(|| Trap::new("out of bounds table access"))? = v;
        }
        TableSize(x) => {
            let n = store.tables[module.tables[*x as usize] as usize]
                .elems
                .len();
            stack.push(Value::I32(n as i32));
        }
        TableGrow(x) => {
            let n = pop_i32(stack) as u32;
            let v = ref_of(pop(stack));
            let t = &mut store.tables[module.tables[*x as usize] as usize];
            let old = t.elems.len() as u32;
            let limit = t.max.unwrap_or(MAX_TABLE).min(MAX_TABLE);
            let r = match old.checked_add(n) {
                Some(new) if new <= limit => {
                    t.elems.resize(new as usize, v);
                    old as i32
                }
                _ => -1,
            };
            stack.push(Value::I32(r));
        }
        TableFill(x) => {
            let n = pop_i32(stack) as u32 as usize;
            let v = ref_of(pop(stack));
            let i = pop_i32(stack) as u32 as usize;
            let t = &mut store.tables[module.tables[*x as usize] as usize];
            if i.checked_add(n).is_none_or(|e| e > t.elems.len()) {
                return Err(Trap::new("out of bounds table access"));
            }
            t.elems[i..i + n].fill(v);
        }
        TableCopy(dx, sx) => {
            let n = pop_i32(stack) as u32 as usize;
            let s = pop_i32(stack) as u32 as usize;
            let d = pop_i32(stack) as u32 as usize;
            let (da, sa) = (
                module.tables[*dx as usize] as usize,
                module.tables[*sx as usize] as usize,
            );
            let (dl, sl) = (store.tables[da].elems.len(), store.tables[sa].elems.len());
            if s.checked_add(n).is_none_or(|e| e > sl) || d.checked_add(n).is_none_or(|e| e > dl) {
                return Err(Trap::new("out of bounds table access"));
            }
            let src: Vec<Option<u32>> = store.tables[sa].elems[s..s + n].to_vec();
            store.tables[da].elems[d..d + n].copy_from_slice(&src);
        }
        TableInit(x, e) => {
            let n = pop_i32(stack) as u32;
            let s = pop_i32(stack) as u32;
            let d = pop_i32(stack) as u32;
            let ta = module.tables[*x as usize] as usize;
            let ea = module.elems[*e as usize] as usize;
            let seg = ElemInst {
                ty: store.elems[ea].ty,
                items: core::mem::take(&mut store.elems[ea].items),
            };
            let r = table_init(&mut store.tables[ta], &seg, d, s, n);
            store.elems[ea].items = seg.items;
            r?;
        }
        ElemDrop(e) => store.elems[module.elems[*e as usize] as usize]
            .items
            .clear(),
        MemoryInit(x) => {
            let n = pop_i32(stack) as u32 as usize;
            let s = pop_i32(stack) as u32 as usize;
            let d = pop_i32(stack) as u32 as usize;
            let da = module.datas[*x as usize] as usize;
            let ma = module.memories[0] as usize;
            if s.checked_add(n).is_none_or(|e| e > store.datas[da].len())
                || d.checked_add(n)
                    .is_none_or(|e| e > store.memories[ma].data.len())
            {
                return Err(Trap::new("out of bounds memory access"));
            }
            let bytes = &store.datas[da][s..s + n];
            store.memories[ma].data[d..d + n].copy_from_slice(bytes);
        }
        DataDrop(x) => store.datas[module.datas[*x as usize] as usize].clear(),
        MemoryCopy => {
            let n = pop_i32(stack) as u32 as usize;
            let s = pop_i32(stack) as u32 as usize;
            let d = pop_i32(stack) as u32 as usize;
            let mem = &mut store.memories[module.memories[0] as usize].data;
            if s.checked_add(n).is_none_or(|e| e > mem.len())
                || d.checked_add(n).is_none_or(|e| e > mem.len())
            {
                return Err(Trap::new("out of bounds memory access"));
            }
            mem.copy_within(s..s + n, d);
        }
        MemoryFill => {
            let n = pop_i32(stack) as u32 as usize;
            let v = pop_i32(stack) as u8;
            let d = pop_i32(stack) as u32 as usize;
            let mem = &mut store.memories[module.memories[0] as usize].data;
            if d.checked_add(n).is_none_or(|e| e > mem.len()) {
                return Err(Trap::new("out of bounds memory access"));
            }
            mem[d..d + n].fill(v);
        }
        _ => unreachable!("not a store instruction"),
    }
    Ok(())
}
