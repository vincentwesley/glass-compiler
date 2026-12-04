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
/// The trap an exception travels as until a `try_table` catches it.
pub const UNCAUGHT: &str = "uncaught exception";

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
        /// Its canonical type index.
        type_id: u32,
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
    /// The top of its element type's hierarchy (func, extern, exn or any).
    pub top: HeapType,
    pub elems: Vec<Option<u32>>,
    pub max: Option<u64>,
    /// A 64-bit table (table64): indices and sizes are i64.
    pub is64: bool,
}

impl TableInst {
    /// A size or index as this table's index type.
    pub fn index_value(&self, n: u64) -> Value {
        if self.is64 {
            Value::I64(n as i64)
        } else {
            Value::I32(n as i32)
        }
    }

    pub fn get(&self, i: usize) -> Option<Value> {
        self.elems.get(i).map(|r| ref_value(self.top, *r))
    }
}

/// A reference in the hierarchy with top `top` as a value.
pub fn ref_value(top: HeapType, r: Option<u32>) -> Value {
    match top {
        HeapType::Extern => Value::ExternRef(r),
        HeapType::Exn => Value::ExnRef(r),
        HeapType::Any => Value::AnyRef(r),
        _ => Value::FuncRef(r),
    }
}

/// The reference inside a reference value.
pub fn ref_of(v: Value) -> Option<u32> {
    match v {
        Value::FuncRef(r) | Value::ExternRef(r) | Value::ExnRef(r) | Value::AnyRef(r) => r,
        _ => unreachable!("validated: a reference"),
    }
}

/// table.init: copies `n` references from `seg[s..]` to `table[d..]`, or fails if either range is out of bounds.
pub fn table_init(
    table: &mut TableInst,
    seg: &ElemInst,
    d: usize,
    s: usize,
    n: usize,
) -> Result<(), Trap> {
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
    pub max: Option<u64>,
    /// A 64-bit memory: addresses and sizes are i64.
    pub is64: bool,
    /// A shared memory: `memory.atomic.wait` may block on it.
    pub shared: bool,
}

impl MemInst {
    /// memory.grow: the old size in pages, or -1 (and no change) past the limit
    /// or when the host can't provide the memory.
    pub fn grow(&mut self, delta: u64) -> i64 {
        let old = self.pages() as u64;
        let cap = if self.is64 {
            MAX_PAGES64
        } else {
            MAX_PAGES as u64
        };
        let limit = self.max.unwrap_or(cap).min(cap);
        match old.checked_add(delta) {
            Some(new) if new <= limit && grow_to(&mut self.data, new) => old as i64,
            _ => -1,
        }
    }

    pub fn pages(&self) -> u32 {
        (self.data.len() / PAGE) as u32
    }

    /// A size or address as this memory's index type.
    pub fn index_value(&self, n: u64) -> Value {
        if self.is64 {
            Value::I64(n as i64)
        } else {
            Value::I32(n as i32)
        }
    }
}

/// The most pages a 64-bit memory may declare (2^48, so its size in bytes fits 64 bits).
pub const MAX_PAGES64: u64 = 1 << 48;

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
    Tag(u32),
}

impl ExternVal {
    pub fn kind(&self) -> ExternKind {
        match self {
            ExternVal::Func(_) => ExternKind::Func,
            ExternVal::Table(_) => ExternKind::Table,
            ExternVal::Memory(_) => ExternKind::Memory,
            ExternVal::Global(_) => ExternKind::Global,
            ExternVal::Tag(_) => ExternKind::Tag,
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
    pub tags: Vec<u32>,
    pub exports: BTreeMap<String, ExternVal>,
    /// Each module type's canonical index in the store.
    pub type_ids: Vec<u32>,
}

/// A heap slot's type once its object is freed.
pub const FREED: u32 = u32::MAX;

/// What the collector has done, for the debugger.
#[derive(Clone, Copy, Debug, Default)]
pub struct GcStats {
    pub collections: u64,
    pub freed: u64,
    /// Live objects after the last collection.
    pub live: usize,
    /// A collection is due once this many objects are live.
    pub next: usize,
    /// Set by an allocation that reached `next`; the running thread collects
    /// after its current instruction.
    pub wanted: bool,
}

/// The heap size below which the collector never runs.
pub const GC_MIN: usize = 1024;

/// A struct or array on the heap: its canonical type and its fields (or
/// elements; packed ones are kept as i32s already wrapped).
pub struct Obj {
    pub ty: u32,
    pub fields: Vec<Value>,
}

/// A thrown exception: its tag (a store address) and payload.
pub struct ExnInst {
    pub tag: u32,
    pub fields: Vec<Value>,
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
    /// Every function type seen, by its canonical key (see [`type_key`]): two
    /// modules' types are the same type exactly when they get the same index.
    pub type_keys: BTreeMap<String, u32>,
    /// The canonical types, by canonical index (supertypes and field types
    /// refer to canonical indices too).
    pub type_defs: Vec<SubType>,
    /// Exception tags, by their (canonical) type: each is a distinct identity.
    pub tags: Vec<FuncType>,
    /// Each tag's canonical type index.
    pub tag_types: Vec<u32>,
    /// Every exception thrown so far (an exnref is an index here).
    pub exns: Vec<ExnInst>,
    /// Structs and arrays (garbage collection). A freed slot has type
    /// [`FREED`] and is listed in `heap_free` for reuse.
    pub heap: Vec<Obj>,
    pub heap_free: Vec<u32>,
    /// The collector's counters, and when it next runs.
    pub gc: GcStats,
    /// How many `invoke`s are running: a collection happens only in the
    /// outermost thread, the one whose roots are all known.
    pub depth: u32,
    /// `anyref`s converted to `externref` (`extern.convert_any`): an externref
    /// of 2^31 + i holds `boxes[i]`.
    pub boxes: Vec<u32>,
    /// The exception in flight while an "uncaught exception" trap unwinds.
    pub pending_exn: Option<u32>,
    /// Threads blocked in `memory.atomic.wait`, oldest first (`notify` wakes
    /// them in that order), and the next ticket to hand out.
    pub waiters: Vec<Waiter>,
    pub next_ticket: u64,
    /// Threads asked for by the `thread` host's `spawn` (function, argument),
    /// not yet started, and how many it has started in all.
    pub spawned: Vec<(u32, Value)>,
    pub threads_started: u32,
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
fn zeroed_bytes(pages: u64) -> Option<Vec<u8>> {
    let bytes = usize::try_from(pages.checked_mul(PAGE as u64)?).ok()?;
    let mut v = Vec::new();
    v.try_reserve_exact(bytes).ok()?;
    v.resize(bytes, 0);
    Some(v)
}

/// Grows memory to `pages`; false (and nothing changes) when the host can't provide it.
fn grow_to(data: &mut Vec<u8>, pages: u64) -> bool {
    let Some(bytes) = pages
        .checked_mul(PAGE as u64)
        .and_then(|b| usize::try_from(b).ok())
    else {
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
    let len = have.elems.len() as u64;
    have.ty == want.elem
        && have.is64 == want.limits.is64
        && len >= want.limits.min
        && match want.limits.max {
            None => true,
            Some(wmax) => have.max.is_some_and(|m| m <= wmax),
        }
}

fn memory_fits(have: &MemInst, want: Limits) -> bool {
    have.pages() as u64 >= want.min
        && have.is64 == want.is64
        && have.shared == want.shared
        && match want.max {
            None => true,
            Some(wmax) => have.max.is_some_and(|m| m <= wmax),
        }
}

impl TypeCtx for Store {
    fn kind(&self, x: u32) -> CompKind {
        self.type_defs
            .get(x as usize)
            .map_or(CompKind::Func, |d| d.comp.kind())
    }

    fn sub_def(&self, x: u32, y: u32) -> bool {
        let mut at = Some(x);
        while let Some(z) = at {
            if z == y {
                return true;
            }
            at = self.type_defs.get(z as usize).and_then(|d| d.sup);
        }
        false
    }
}

impl Store {
    /// The canonical index of a plain function type (final, its own group).
    pub fn intern_func_type(&mut self, ft: &FuncType) -> u32 {
        let key = group_key(core::slice::from_ref(ft), &[SubType::func(0)], 0, 1, &|k| k);
        if let Some(&id) = self.type_keys.get(&key) {
            return id;
        }
        let id = self.type_defs.len() as u32;
        self.type_keys.insert(key, id);
        self.type_defs.push(SubType::func(id));
        id
    }

    /// A function's canonical type index.
    pub fn func_type_id(&self, f: u32) -> u32 {
        match &self.funcs[f as usize] {
            FuncInst::Wasm { module, code, .. } => module.type_ids[code.type_idx as usize],
            FuncInst::Host { type_id, .. } => *type_id,
        }
    }

    pub fn add_host_func(&mut self, name: &str, ty: FuncType, f: HostFn) -> u32 {
        let type_id = self.intern_func_type(&ty);
        self.funcs.push(FuncInst::Host {
            ty,
            type_id,
            name: name.to_string(),
            f,
        });
        self.funcs.len() as u32 - 1
    }

    pub fn add_table(&mut self, t: TableType) -> u32 {
        let top = t
            .elem
            .ref_type()
            .map_or(HeapType::Func, |r| r.heap.top_in(self));
        self.tables.push(TableInst {
            ty: t.elem,
            top,
            elems: vec![None; t.limits.min as usize],
            max: t.limits.max,
            is64: t.limits.is64,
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
            is64: limits.is64,
            shared: limits.shared,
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
        // Canonical type indices, shared by every module in this store; the
        // instance's types refer to each other by them.
        let defs = m.all_defs();
        let n = defs.len() as u32;
        let mut gids: Vec<u32> = vec![0; n as usize];
        let mut i = 0;
        while i < n {
            let (start, len) = defs[i as usize].group;
            let end = start + len.max(1);
            let key = group_key(&m.types, &defs, start, end - start, &|k| gids[k as usize]);
            let (base, new) = match self.type_keys.get(&key) {
                Some(&b) => (b, false),
                None => (self.type_defs.len() as u32, true),
            };
            for k in start..end {
                gids[k as usize] = base + (k - start);
            }
            if new {
                self.type_keys.insert(key, base);
                for k in start..end {
                    let d = &defs[k as usize];
                    self.type_defs.push(SubType {
                        is_final: d.is_final,
                        sup: d.sup.map(|x| gids[x as usize]),
                        comp: map_comp(&d.comp, &|x| gids[x as usize]),
                        group: (base, end - start),
                    });
                }
            }
            i = end;
        }
        let canon = |t: ValType| map_types(t, &|k| gids[k as usize]);
        let mut inst = ModuleInst {
            types: m
                .types
                .iter()
                .map(|ft| map_func_type(ft, &|k| gids[k as usize]))
                .collect(),
            funcs: Vec::new(),
            tables: Vec::new(),
            memories: Vec::new(),
            globals: Vec::new(),
            elems: Vec::new(),
            datas: Vec::new(),
            tags: Vec::new(),
            exports: BTreeMap::new(),
            type_ids: gids.clone(),
        };
        let bad = |what: &str| {
            Err(InstantiateError::Unlinkable(format!(
                "incompatible import type: {what}"
            )))
        };
        for (imp, ext) in m.imports.iter().zip(imports) {
            match (&imp.desc, *ext) {
                (ImportDesc::Func(t), ExternVal::Func(a)) => {
                    if !self.sub_def(self.func_type_id(a), gids[*t as usize]) {
                        return bad("function signature");
                    }
                    inst.funcs.push(a);
                }
                (ImportDesc::Table(t), ExternVal::Table(a)) => {
                    let t = TableType {
                        elem: canon(t.elem),
                        ..*t
                    };
                    if !table_fits(&self.tables[a as usize], t) {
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
                    // A constant global may be of a subtype; a mutable one must match.
                    let have = self.globals[a as usize].ty;
                    let want = canon(g.ty);
                    let fits = have.mutable == g.mutable
                        && val_sub(have.ty, want, &*self)
                        && (!g.mutable || val_sub(want, have.ty, &*self));
                    if !fits {
                        return bad("global type");
                    }
                    inst.globals.push(a);
                }
                (ImportDesc::Tag(t), ExternVal::Tag(a)) => {
                    if self.tag_types[a as usize] != gids[*t as usize] {
                        return bad("tag type");
                    }
                    inst.tags.push(a);
                }
                _ => return bad("kind"),
            }
        }

        // Functions refer back to their instance, so build it in two steps.
        let first_func = self.funcs.len() as u32;
        for i in 0..m.funcs.len() {
            inst.funcs.push(first_func + i as u32);
        }
        for (i, t) in m.tables.iter().enumerate() {
            let a = self.add_table(TableType {
                elem: canon(t.elem),
                ..*t
            });
            // Its initial value (3.0), which may read imported globals.
            if let Some(Some(init)) = m.table_inits.get(i) {
                let r = ref_of(self.eval_const(&inst, init));
                self.tables[a as usize].elems.fill(r);
            }
            inst.tables.push(a);
        }
        for &t in &m.tags {
            self.tags.push(inst.types[t as usize].clone());
            self.tag_types.push(gids[t as usize]);
            inst.tags.push(self.tags.len() as u32 - 1);
        }
        for l in &m.memories {
            inst.memories
                .push(self.add_memory(*l).map_err(InstantiateError::Trap)?);
        }
        for g in &m.globals {
            let v = self.eval_const(&inst, &g.init);
            let ty = GlobalType {
                ty: canon(g.ty.ty),
                ..g.ty
            };
            inst.globals.push(self.add_global(ty, v));
        }
        // Segment instances (their expressions may name the instance's functions).
        for e in &m.elems {
            let items = e
                .init
                .iter()
                .map(|x| ref_of(self.eval_const(&inst, x)))
                .collect();
            self.elems.push(ElemInst {
                ty: canon(e.ty),
                items,
            });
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
                ExternKind::Tag => ExternVal::Tag(inst.tags[e.index as usize]),
            };
            inst.exports.insert(e.name.clone(), v);
        }
        let inst = Rc::new(inst);
        for (i, f) in m.funcs.iter().enumerate() {
            self.funcs.push(FuncInst::Wasm {
                ty: inst.types[f.type_idx as usize].clone(),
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
                    // The offset is i64 for a 64-bit table.
                    let off = crate::exec::addr_of(self.eval_const(&inst, offset));
                    let off = usize::try_from(off).unwrap_or(usize::MAX);
                    let n = self.elems[a].items.len();
                    let t = inst.tables[*index as usize] as usize;
                    table_init(&mut self.tables[t], &self.elems[a], off, 0, n)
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
                let off = crate::exec::addr_of(self.eval_const(&inst, offset));
                let mem = &mut self.memories[inst.memories[*index as usize] as usize];
                let n = self.datas[a].len();
                if off
                    .checked_add(n as u64)
                    .is_none_or(|e| e > mem.data.len() as u64)
                {
                    return Err(trap("out of bounds memory access"));
                }
                let at = off as usize;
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

    fn eval_const(&mut self, inst: &ModuleInst, expr: &[Instr]) -> Value {
        let mut stack: Vec<Value> = Vec::new();
        for ins in expr {
            let v = match *ins {
                Instr::I32Const(v) => Value::I32(v),
                Instr::I64Const(v) => Value::I64(v),
                Instr::F32Const(v) => Value::F32(v),
                Instr::F64Const(v) => Value::F64(v),
                Instr::V128Const(v) => Value::V128(v),
                Instr::GlobalGet(x) => self.globals[inst.globals[x as usize] as usize].value,
                Instr::RefNull(t) => self.default_in(inst, t),
                Instr::RefFunc(f) => Value::FuncRef(Some(inst.funcs[f as usize])),
                // Extended constants: integer add, sub and mul wrap, so they cannot trap.
                Instr::Num(op) => {
                    let b = stack.pop().unwrap();
                    let a = stack.pop().unwrap();
                    match (a, b) {
                        (Value::I32(a), Value::I32(b)) => Value::I32(match op {
                            0x6a => a.wrapping_add(b),
                            0x6b => a.wrapping_sub(b),
                            _ => a.wrapping_mul(b),
                        }),
                        (Value::I64(a), Value::I64(b)) => Value::I64(match op {
                            0x7c => a.wrapping_add(b),
                            0x7d => a.wrapping_sub(b),
                            _ => a.wrapping_mul(b),
                        }),
                        _ => unreachable!("validated constant expression"),
                    }
                }
                Instr::End => break,
                ref gc => {
                    // Allocations and conversions; the validator allows no trap here.
                    self.gc_op(inst, gc, &mut stack)
                        .expect("validated constant expression");
                    continue;
                }
            };
            stack.push(v);
        }
        stack.pop().unwrap()
    }

    /// The default (zero or null) value of a module's value type.
    pub fn default_in(&self, inst: &ModuleInst, t: ValType) -> Value {
        match t {
            ValType::Ref(r) => {
                let h = match r.heap {
                    HeapType::Type(x) => {
                        HeapType::Type(inst.type_ids.get(x as usize).copied().unwrap_or(x))
                    }
                    h => h,
                };
                Value::null(h.top_in(self))
            }
            _ => Value::default_of(t),
        }
    }

    fn alloc(&mut self, ty: u32, fields: Vec<Value>) -> Result<Value, Trap> {
        if self.live_objects() >= self.gc.next.max(GC_MIN) {
            self.gc.wanted = true;
        }
        if let Some(a) = self.heap_free.pop() {
            self.heap[a as usize] = Obj { ty, fields };
            return Ok(Value::AnyRef(Some(a)));
        }
        if self.heap.len() >= HOST_TAG as usize {
            return Err(Trap::new("out of memory: too many objects"));
        }
        self.heap.push(Obj { ty, fields });
        Ok(Value::AnyRef(Some(self.heap.len() as u32 - 1)))
    }

    pub fn live_objects(&self) -> usize {
        self.heap.len() - self.heap_free.len()
    }

    /// Mark and sweep: frees every object not reachable from `roots` (a
    /// thread's values) or from the store (globals, tables, element segments,
    /// exceptions, boxed externrefs). Objects never move, so a freed slot is
    /// reused by a later allocation.
    pub fn collect<'a>(&mut self, roots: impl Iterator<Item = &'a Value>) {
        let mut marked = vec![false; self.heap.len()];
        let mut work: Vec<u32> = Vec::new();
        let any = |p: Option<u32>, work: &mut Vec<u32>| {
            if let Some(AnyRef::Object(a)) = p.map(any_ref) {
                work.push(a);
            }
        };
        let value = |v: &Value, work: &mut Vec<u32>| {
            if let Value::AnyRef(p) = v {
                any(*p, work);
            }
        };
        for v in roots {
            value(v, &mut work);
        }
        for g in &self.globals {
            value(&g.value, &mut work);
        }
        for t in self.tables.iter().filter(|t| t.top == HeapType::Any) {
            t.elems.iter().for_each(|&r| any(r, &mut work));
        }
        for e in &self.elems {
            if e.ty
                .ref_type()
                .is_some_and(|r| r.heap.top_in(self) == HeapType::Any)
            {
                e.items.iter().for_each(|&r| any(r, &mut work));
            }
        }
        for x in &self.exns {
            x.fields.iter().for_each(|v| value(v, &mut work));
        }
        self.boxes.iter().for_each(|&p| any(Some(p), &mut work));
        while let Some(a) = work.pop() {
            if core::mem::replace(&mut marked[a as usize], true) {
                continue;
            }
            for v in &self.heap[a as usize].fields {
                value(v, &mut work);
            }
        }
        let mut freed = 0;
        for (a, o) in self.heap.iter_mut().enumerate() {
            if !marked[a] && o.ty != FREED {
                *o = Obj {
                    ty: FREED,
                    fields: Vec::new(),
                };
                self.heap_free.push(a as u32);
                freed += 1;
            }
        }
        // Lowest addresses are reused first, so a run's addresses don't depend on history.
        self.heap_free.sort_unstable_by(|a, b| b.cmp(a));
        self.gc.collections += 1;
        self.gc.freed += freed;
        self.gc.live = self.live_objects();
        self.gc.next = (self.gc.live * 2).max(GC_MIN);
        self.gc.wanted = false;
    }

    /// The object a struct or array reference points at.
    fn object(&self, v: Value, what: &str) -> Result<usize, Trap> {
        match ref_of(v).map(any_ref) {
            Some(AnyRef::Object(a)) => Ok(a as usize),
            _ => Err(Trap(format!("null {what} reference"))),
        }
    }

    fn fields_of(&self, gid: u32) -> &[FieldType] {
        match &self.type_defs[gid as usize].comp {
            CompType::Struct(fs) => fs,
            CompType::Array(f) => core::slice::from_ref(f),
            CompType::Func => &[],
        }
    }

    /// A module's reference type with its defined type made canonical.
    pub fn canon_ref(&self, inst: &ModuleInst, r: RefType) -> RefType {
        match r.heap {
            HeapType::Type(x) => RefType {
                nullable: r.nullable,
                heap: HeapType::Type(inst.type_ids[x as usize]),
            },
            _ => r,
        }
    }

    /// Whether a value is of reference type `r` (canonical): ref.test.
    pub fn ref_matches(&self, v: Value, r: RefType) -> bool {
        let Some(p) = ref_of(v) else {
            return r.nullable;
        };
        let h = r.heap;
        match v {
            Value::FuncRef(_) => match h {
                HeapType::Func => true,
                HeapType::Type(t) => self.sub_def(self.func_type_id(p), t),
                _ => false,
            },
            Value::ExternRef(_) => h == HeapType::Extern,
            Value::ExnRef(_) => h == HeapType::Exn,
            _ => match any_ref(p) {
                AnyRef::I31(_) => matches!(h, HeapType::I31 | HeapType::Eq | HeapType::Any),
                AnyRef::Host(_) => h == HeapType::Any,
                AnyRef::Object(a) => {
                    let g = self.heap[a as usize].ty;
                    match h {
                        HeapType::Type(t) => self.sub_def(g, t),
                        HeapType::Any | HeapType::Eq => true,
                        HeapType::Struct => self.kind(g) == CompKind::Struct,
                        HeapType::Array => self.kind(g) == CompKind::Array,
                        _ => false,
                    }
                }
            },
        }
    }

    /// Bytes of a data segment as `n` array elements from offset `s`.
    fn data_elems(
        &self,
        inst: &ModuleInst,
        d: u32,
        st: Storage,
        s: u64,
        n: u64,
    ) -> Result<Vec<Value>, Trap> {
        let bytes = &self.datas[inst.datas[d as usize] as usize];
        let size: u64 = match st {
            Storage::I8 => 1,
            Storage::I16 => 2,
            Storage::Val(ValType::I64 | ValType::F64) => 8,
            Storage::Val(ValType::V128) => 16,
            _ => 4,
        };
        let end = n.checked_mul(size).and_then(|b| b.checked_add(s));
        if end.is_none_or(|e| e > bytes.len() as u64) {
            return Err(Trap::new("out of bounds memory access"));
        }
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            let at = (s + i * size) as usize;
            let mut b = [0u8; 16];
            b[..size as usize].copy_from_slice(&bytes[at..at + size as usize]);
            let lo = u64::from_le_bytes(b[..8].try_into().unwrap());
            out.push(match st.unpacked() {
                ValType::I64 => Value::I64(lo as i64),
                ValType::F32 => Value::F32(lo as u32),
                ValType::F64 => Value::F64(lo),
                ValType::V128 => Value::V128(b),
                _ => Value::I32(lo as u32 as i32),
            });
        }
        Ok(out)
    }

    /// Elements of an element segment as references.
    fn elem_refs(&self, inst: &ModuleInst, e: u32, s: u64, n: u64) -> Result<Vec<Value>, Trap> {
        let seg = &self.elems[inst.elems[e as usize] as usize];
        if s.checked_add(n)
            .is_none_or(|end| end > seg.items.len() as u64)
        {
            return Err(Trap::new("out of bounds table access"));
        }
        let top = seg
            .ty
            .ref_type()
            .map_or(HeapType::Func, |r| r.heap.top_in(self));
        Ok(seg.items[s as usize..(s + n) as usize]
            .iter()
            .map(|&r| ref_value(top, r))
            .collect())
    }

    /// Checks `[i, i + n)` lies within an array of `len` elements.
    fn array_range(len: usize, i: u64, n: u64) -> Result<(), Trap> {
        if i.checked_add(n).is_none_or(|e| e > len as u64) {
            return Err(Trap::new("out of bounds array access"));
        }
        Ok(())
    }

    /// Runs one garbage-collection instruction (all but the casting branches)
    /// on `stack`.
    pub fn gc_op(
        &mut self,
        inst: &ModuleInst,
        ins: &Instr,
        stack: &mut Vec<Value>,
    ) -> Result<(), Trap> {
        use Instr::*;
        let gid = |x: &u32| inst.type_ids[*x as usize];
        let pop = |stack: &mut Vec<Value>| stack.pop().expect("validated");
        let pop_u = |stack: &mut Vec<Value>| match stack.pop() {
            Some(Value::I32(v)) => v as u32 as u64,
            _ => unreachable!("validated: i32"),
        };
        match ins {
            RefEq => {
                let b = ref_of(pop(stack));
                let a = ref_of(pop(stack));
                stack.push(Value::I32((a == b) as i32));
            }
            StructNew(x) => {
                let g = gid(x);
                let fs: Vec<Storage> = self.fields_of(g).iter().map(|f| f.storage).collect();
                let vals = stack.split_off(stack.len() - fs.len());
                let vals = vals.into_iter().zip(&fs).map(|(v, s)| s.pack(v)).collect();
                let r = self.alloc(g, vals)?;
                stack.push(r);
            }
            StructNewDefault(x) => {
                let g = gid(x);
                let vals = self
                    .fields_of(g)
                    .iter()
                    .map(|f| self.default_of_storage(f.storage))
                    .collect();
                let r = self.alloc(g, vals)?;
                stack.push(r);
            }
            StructGet(_, i, signed) => {
                let a = self.object(pop(stack), "structure")?;
                let o = &self.heap[a];
                let st = self.fields_of(o.ty)[*i as usize].storage;
                stack.push(st.unpack(o.fields[*i as usize], signed.unwrap_or(false)));
            }
            StructSet(_, i) => {
                let v = pop(stack);
                let a = self.object(pop(stack), "structure")?;
                let st = self.fields_of(self.heap[a].ty)[*i as usize].storage;
                self.heap[a].fields[*i as usize] = st.pack(v);
            }
            ArrayNew(x) | ArrayNewDefault(x) => {
                let g = gid(x);
                let st = self.fields_of(g)[0].storage;
                let n = pop_u(stack);
                let v = if matches!(ins, ArrayNew(_)) {
                    st.pack(pop(stack))
                } else {
                    self.default_of_storage(st)
                };
                if n > (1 << 28) {
                    return Err(Trap::new("out of memory: array too large"));
                }
                let r = self.alloc(g, vec![v; n as usize])?;
                stack.push(r);
            }
            ArrayNewFixed(x, n) => {
                let g = gid(x);
                let st = self.fields_of(g)[0].storage;
                let vals = stack.split_off(stack.len() - *n as usize);
                let r = self.alloc(g, vals.into_iter().map(|v| st.pack(v)).collect())?;
                stack.push(r);
            }
            ArrayNewData(x, d) => {
                let g = gid(x);
                let st = self.fields_of(g)[0].storage;
                let n = pop_u(stack);
                let s = pop_u(stack);
                let vals = self.data_elems(inst, *d, st, s, n)?;
                let r = self.alloc(g, vals)?;
                stack.push(r);
            }
            ArrayNewElem(x, e) => {
                let g = gid(x);
                let n = pop_u(stack);
                let s = pop_u(stack);
                let vals = self.elem_refs(inst, *e, s, n)?;
                let r = self.alloc(g, vals)?;
                stack.push(r);
            }
            ArrayGet(_, signed) => {
                let i = pop_u(stack);
                let a = self.object(pop(stack), "array")?;
                let o = &self.heap[a];
                Self::array_range(o.fields.len(), i, 1)?;
                let st = self.fields_of(o.ty)[0].storage;
                stack.push(st.unpack(o.fields[i as usize], signed.unwrap_or(false)));
            }
            ArraySet(_) => {
                let v = pop(stack);
                let i = pop_u(stack);
                let a = self.object(pop(stack), "array")?;
                Self::array_range(self.heap[a].fields.len(), i, 1)?;
                let st = self.fields_of(self.heap[a].ty)[0].storage;
                self.heap[a].fields[i as usize] = st.pack(v);
            }
            ArrayLen => {
                let a = self.object(pop(stack), "array")?;
                stack.push(Value::I32(self.heap[a].fields.len() as i32));
            }
            ArrayFill(_) => {
                let n = pop_u(stack);
                let v = pop(stack);
                let i = pop_u(stack);
                let a = self.object(pop(stack), "array")?;
                Self::array_range(self.heap[a].fields.len(), i, n)?;
                let st = self.fields_of(self.heap[a].ty)[0].storage;
                self.heap[a].fields[i as usize..(i + n) as usize].fill(st.pack(v));
            }
            ArrayCopy(..) => {
                let n = pop_u(stack);
                let s = pop_u(stack);
                let src = self.object(pop(stack), "array")?;
                let d = pop_u(stack);
                let dst = self.object(pop(stack), "array")?;
                Self::array_range(self.heap[dst].fields.len(), d, n)?;
                Self::array_range(self.heap[src].fields.len(), s, n)?;
                let vals: Vec<Value> = self.heap[src].fields[s as usize..(s + n) as usize].to_vec();
                self.heap[dst].fields[d as usize..(d + n) as usize].copy_from_slice(&vals);
            }
            ArrayInitData(_, seg) | ArrayInitElem(_, seg) => {
                let n = pop_u(stack);
                let s = pop_u(stack);
                let d = pop_u(stack);
                let a = self.object(pop(stack), "array")?;
                Self::array_range(self.heap[a].fields.len(), d, n)?;
                let vals = if matches!(ins, ArrayInitData(..)) {
                    let st = self.fields_of(self.heap[a].ty)[0].storage;
                    self.data_elems(inst, *seg, st, s, n)?
                } else {
                    self.elem_refs(inst, *seg, s, n)?
                };
                self.heap[a].fields[d as usize..(d + n) as usize].copy_from_slice(&vals);
            }
            RefTest(r) => {
                let r = self.canon_ref(inst, *r);
                let v = pop(stack);
                stack.push(Value::I32(self.ref_matches(v, r) as i32));
            }
            RefCast(r) => {
                let r = self.canon_ref(inst, *r);
                let v = *stack.last().expect("validated");
                if !self.ref_matches(v, r) {
                    return Err(Trap::new("cast failure"));
                }
            }
            AnyConvertExtern => {
                let v = match ref_of(pop(stack)) {
                    None => None,
                    Some(h) if h >= I31_TAG => Some(self.boxes[(h - I31_TAG) as usize]),
                    Some(h) => Some(h | HOST_TAG),
                };
                stack.push(Value::AnyRef(v));
            }
            ExternConvertAny => {
                let v = match ref_of(pop(stack)) {
                    None => None,
                    Some(p) => match any_ref(p) {
                        AnyRef::Host(h) => Some(h),
                        _ => {
                            self.boxes.push(p);
                            Some(I31_TAG + self.boxes.len() as u32 - 1)
                        }
                    },
                };
                stack.push(Value::ExternRef(v));
            }
            RefI31 => {
                let v = pop_u(stack) as u32;
                stack.push(Value::AnyRef(Some(I31_TAG | (v & !I31_TAG))));
            }
            I31Get(signed) => match ref_of(pop(stack)).map(any_ref) {
                Some(AnyRef::I31(v)) => stack.push(Value::I32(if *signed {
                    ((v << 1) as i32) >> 1
                } else {
                    v as i32
                })),
                _ => return Err(Trap::new("null i31 reference")),
            },
            _ => unreachable!("not a garbage-collection instruction"),
        }
        Ok(())
    }

    fn default_of_storage(&self, st: Storage) -> Value {
        match st {
            Storage::Val(ValType::Ref(r)) => Value::null(r.heap.top_in(self)),
            s => Value::default_of(s.unpacked()),
        }
    }

    /// Calls a function to completion.
    pub fn invoke(&mut self, func: u32, args: &[Value]) -> Result<Vec<Value>, Trap> {
        self.depth += 1;
        let r = self.run_thread(func, args);
        self.depth -= 1;
        r
    }

    fn run_thread(&mut self, func: u32, args: &[Value]) -> Result<Vec<Value>, Trap> {
        let mut t = Thread::default();
        t.start(self, func, args)?;
        while !t.done() {
            t.step_inline(self)?;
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

/// A thread blocked in `memory.atomic.wait` on a shared memory's address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiter {
    pub ticket: u64,
    /// The memory's store address and the byte address waited on.
    pub mem: u32,
    pub addr: usize,
    /// Set by `notify`: the thread resumes with 0 ("ok") at its next step.
    pub woken: bool,
}

/// Why a thread is not running: the wait it is blocked in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub ticket: u64,
    /// Nanoseconds; negative waits for ever.
    pub timeout: i64,
}

impl Store {
    /// `memory.atomic.notify`: wakes up to `count` threads waiting on `addr`,
    /// oldest first, and says how many.
    pub fn notify(&mut self, mem: u32, addr: usize, count: u32) -> u32 {
        let mut n = 0;
        for w in &mut self.waiters {
            if n == count {
                break;
            }
            if w.mem == mem && w.addr == addr && !w.woken {
                w.woken = true;
                n += 1;
            }
        }
        n
    }

    fn waiter(&self, ticket: u64) -> Option<usize> {
        self.waiters.iter().position(|w| w.ticket == ticket)
    }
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
    /// Started by the outermost `invoke` (or by the debugger): its values are
    /// all the roots there are, so it may collect.
    outer: bool,
    /// Run by a scheduler beside other threads (see spec.rs and debug.rs):
    /// a wait blocks until another thread notifies it, and the scheduler, not
    /// this thread, collects garbage, with every thread's roots. A thread
    /// alone can't be notified, so its waits end at once.
    pub scheduled: bool,
    /// Set while blocked in `memory.atomic.wait`.
    pub waiting: Option<Waiting>,
}

impl Thread {
    /// A thread run by a scheduler beside others (see `scheduled`).
    pub fn scheduled() -> Self {
        Thread {
            scheduled: true,
            ..Thread::default()
        }
    }

    pub fn done(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn results(&self) -> Vec<Value> {
        self.results.clone()
    }

    /// Pushes the arguments and enters `func` (host functions run immediately).
    pub fn start(&mut self, store: &mut Store, func: u32, args: &[Value]) -> Result<(), Trap> {
        self.outer = store.depth <= 1;
        let ty = store.funcs[func as usize].ty().clone();
        if args.len() != ty.params.len() || args.iter().zip(&ty.params).any(|(a, t)| !a.fits(*t)) {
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
                locals.extend(code.locals.iter().map(|t| store.default_in(module, *t)));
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

    /// The function `call_indirect` (type `t`, table `x`) would call: pops the index and checks it.
    fn indirect(
        &mut self,
        store: &Store,
        module: &ModuleInst,
        t: u32,
        x: u32,
    ) -> Result<u32, Trap> {
        let i = usize::try_from(crate::exec::addr_of(self.pop())).unwrap_or(usize::MAX);
        let table = &store.tables[module.tables[x as usize] as usize];
        let Some(slot) = table.elems.get(i) else {
            return Err(Trap::new("undefined element"));
        };
        let Some(f) = *slot else {
            return Err(Trap::new(&format!("uninitialized element {i}")));
        };
        if !store.sub_def(store.func_type_id(f), module.type_ids[t as usize]) {
            return Err(Trap::new("indirect call type mismatch"));
        }
        Ok(f)
    }

    /// A tail call: the current frame is left first, so the callee takes its place and the
    /// frame stack does not grow.
    fn tail_call(&mut self, store: &mut Store, func: u32) -> Result<(), Trap> {
        let n = store.funcs[func as usize].ty().params.len();
        let args = self.stack.split_off(self.stack.len() - n);
        let f = self.frames.pop().unwrap();
        self.stack.truncate(f.stack_base);
        self.labels.truncate(f.label_base);
        self.stack.extend(args);
        self.call(store, func)?;
        if self.frames.is_empty() {
            self.results = self.stack.drain(..).collect();
        }
        Ok(())
    }

    /// On-stack replacement at loop `pc` of the current frame (DECISIONS S43):
    /// if the JIT has an entry there, the frame's locals and operands move into
    /// the compiled code, which runs the rest of the call, and the frame is
    /// left with its results.
    #[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
    #[inline(never)]
    fn osr(&mut self, store: &mut Store, pc: usize) -> Option<Result<(), Trap>> {
        let func = self.frames.last().unwrap().func;
        let entry = crate::jit::osr_entry(store, func, pc)?;
        let f = self.frames.pop().unwrap();
        let mut values = f.locals;
        values.extend(self.stack.drain(f.stack_base..));
        self.labels.truncate(f.label_base);
        Some(crate::jit::run_osr(store, func, entry, &values).map(|out| {
            self.stack.extend(out);
            if self.frames.is_empty() {
                self.results = self.stack.drain(..).collect();
            }
        }))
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

    /// Executes exactly one instruction of the innermost frame. A thrown
    /// exception is caught here: the thread unwinds to the nearest `try_table`
    /// with a matching catch clause, or, with none in this thread, the
    /// "uncaught exception" trap goes on to whoever started it.
    pub fn step(&mut self, store: &mut Store) -> Result<(), Trap> {
        self.step_inline(store)
    }

    /// `step`, inlined into `Store::invoke`'s loop: the interpreter's hot path
    /// (every other caller shares the one out-of-line copy, `step`).
    #[inline(always)]
    fn step_inline(&mut self, store: &mut Store) -> Result<(), Trap> {
        if self.waiting.is_some() {
            self.resume(store);
            return Ok(());
        }
        let r = match self.step_one(store) {
            Err(t) if t.0 == UNCAUGHT && store.pending_exn.is_some() => self.unwind(store, t),
            r => r,
        };
        if store.gc.wanted && self.outer && !self.scheduled {
            self.collect(store);
        }
        r
    }

    /// An atomic memory instruction (see atomic.rs). Kept out of line so the
    /// interpreter's hot loop stays small.
    #[inline(never)]
    fn atomic(
        &mut self,
        store: &mut Store,
        module: &ModuleInst,
        op: u8,
        arg: &MemArg,
    ) -> Result<(), Trap> {
        use crate::atomic::{atomic_range, exec, wait_value, Kind};
        let o = crate::atomic::op(op).unwrap();
        let ma = module.memories[arg.mem as usize];
        let int = |v: Value| match v {
            Value::I32(x) => x as u32 as u64,
            Value::I64(x) => x as u64,
            _ => unreachable!("validated: an integer operand"),
        };
        match o.kind {
            Kind::Notify => {
                let count = int(self.pop()) as u32;
                let addr = crate::exec::addr_of(self.pop());
                let len = store.memories[ma as usize].data.len();
                let r = atomic_range(len, addr, arg.offset, o.bytes)?;
                self.last_mem = Some((r.start as u64, o.bytes, false));
                let n = store.notify(ma, r.start, count);
                self.stack.push(Value::I32(n as i32));
            }
            Kind::Wait => {
                let timeout = match self.pop() {
                    Value::I64(t) => t,
                    _ => unreachable!("validated: an i64 timeout"),
                };
                let expected = int(self.pop());
                let addr = crate::exec::addr_of(self.pop());
                let mem = &store.memories[ma as usize];
                let (at, now) = wait_value(&mem.data, o, addr, arg.offset)?;
                self.last_mem = Some((at as u64, o.bytes, false));
                if !mem.shared {
                    return Err(Trap::new("expected shared memory"));
                }
                if now != expected {
                    self.stack.push(Value::I32(1)); // "not-equal"
                } else if !self.scheduled {
                    // Alone, nothing can notify it: a timeout passes, and a wait for ever never ends.
                    if timeout < 0 {
                        return Err(Trap::new(
                            "deadlock: memory.atomic.wait for ever, with no other thread to notify it",
                        ));
                    }
                    self.stack.push(Value::I32(2)); // "timed-out"
                } else {
                    let ticket = store.next_ticket;
                    store.next_ticket += 1;
                    store.waiters.push(Waiter {
                        ticket,
                        mem: ma,
                        addr: at,
                        woken: false,
                    });
                    self.waiting = Some(Waiting { ticket, timeout });
                }
            }
            _ => {
                let n = match o.kind {
                    Kind::Load => 0,
                    Kind::Cmpxchg => 2,
                    _ => 1,
                };
                let mut args = [Value::I32(0); 2];
                for k in (0..n).rev() {
                    args[k] = self.pop();
                }
                let addr = crate::exec::addr_of(self.pop());
                let mem = &mut store.memories[ma as usize].data;
                self.last_mem =
                    Some((addr.wrapping_add(arg.offset), o.bytes, o.kind != Kind::Load));
                if let Some(v) = exec(mem, o, addr, arg.offset, &args[..n])? {
                    self.stack.push(v);
                }
            }
        }
        Ok(())
    }

    /// A blocked thread's step: resume with "ok" once notified, else make no progress.
    #[cold]
    #[inline(never)]
    fn resume(&mut self, store: &mut Store) {
        let w = self.waiting.unwrap();
        if let Some(i) = store.waiter(w.ticket).filter(|&i| store.waiters[i].woken) {
            store.waiters.remove(i);
            self.waiting = None;
            self.stack.push(Value::I32(0));
        }
    }

    /// Blocked in a wait that no `notify` has ended yet.
    pub fn blocked(&self, store: &Store) -> bool {
        self.waiting
            .and_then(|w| store.waiter(w.ticket))
            .is_some_and(|i| !store.waiters[i].woken)
    }

    /// Ends this thread's wait with 2 ("timed-out"): the scheduler's call,
    /// when no thread can run and this one's wait has a timeout.
    pub fn time_out(&mut self, store: &mut Store) {
        if let Some(w) = self.waiting.take() {
            if let Some(i) = store.waiter(w.ticket) {
                store.waiters.remove(i);
            }
            self.stack.push(Value::I32(2));
        }
    }

    /// The values this thread holds, for a collection made by a scheduler.
    pub fn roots(&self) -> impl Iterator<Item = &Value> {
        let locals = self.frames.iter().flat_map(|f| f.locals.iter());
        self.stack.iter().chain(locals).chain(self.results.iter())
    }

    /// Collects garbage, with this thread's values as the roots.
    pub fn collect(&self, store: &mut Store) {
        store.collect(self.roots());
    }

    fn unwind(&mut self, store: &mut Store, trap: Trap) -> Result<(), Trap> {
        let exn = store.pending_exn.unwrap();
        let tag = store.exns[exn as usize].tag;
        while let Some(frame) = self.frames.last() {
            let (code, module, base) = (frame.code.clone(), frame.module.clone(), frame.label_base);
            while self.labels.len() > base {
                let label = self.labels.pop().unwrap();
                let Instr::TryTable { catches, .. } = &code.body[label.start] else {
                    continue;
                };
                let hit = catches.iter().find(|k| match k.tag() {
                    Some(x) => module.tags[x as usize] == tag,
                    None => true,
                });
                if let Some(k) = hit {
                    self.stack.truncate(label.height);
                    if k.tag().is_some() {
                        let fields = store.exns[exn as usize].fields.clone();
                        self.stack.extend(fields);
                    }
                    if k.with_ref() {
                        self.stack.push(Value::ExnRef(Some(exn)));
                    }
                    store.pending_exn = None;
                    // The catch label counts from outside the try_table.
                    self.branch(k.label());
                    return Ok(());
                }
            }
            let f = self.frames.pop().unwrap();
            self.stack.truncate(f.stack_base);
        }
        Err(trap)
    }

    #[inline(always)]
    fn step_one(&mut self, store: &mut Store) -> Result<(), Trap> {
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
            TryTable { ty, end, .. } => {
                // Runs as a block; its catch clauses are read when unwinding.
                let (np, nr) = ty.arity(&module.types);
                self.labels.push(Label {
                    arity: nr,
                    target: *end as usize,
                    is_loop: false,
                    height: self.stack.len() - np,
                    start: pc,
                })
            }
            Throw(x) => {
                let tag = module.tags[*x as usize];
                let n = store.tags[tag as usize].params.len();
                let fields = self.stack.split_off(self.stack.len() - n);
                store.exns.push(ExnInst { tag, fields });
                store.pending_exn = Some(store.exns.len() as u32 - 1);
                return Err(Trap::new(UNCAUGHT));
            }
            ThrowRef => match self.pop() {
                Value::ExnRef(Some(e)) => {
                    store.pending_exn = Some(e);
                    return Err(Trap::new(UNCAUGHT));
                }
                _ => return Err(Trap::new("null exception reference")),
            },
            Loop { ty, .. } => {
                // A long-running loop may move into compiled code.
                #[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
                if store.jit.is_some() && !self.scheduled {
                    if let Some(r) = self.osr(store, pc) {
                        return r;
                    }
                }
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
                let f = self.indirect(store, &module, *t, *x)?;
                self.call(store, f)?;
            }
            ReturnCall(x) => self.tail_call(store, module.funcs[*x as usize])?,
            ReturnCallIndirect(t, x) => {
                let f = self.indirect(store, &module, *t, *x)?;
                self.tail_call(store, f)?;
            }
            CallRef(_) | ReturnCallRef(_) => {
                let Some(f) = ref_of(self.pop()) else {
                    return Err(Trap::new("null function reference"));
                };
                if matches!(ins, CallRef(_)) {
                    self.call(store, f)?;
                } else {
                    self.tail_call(store, f)?;
                }
            }
            RefAsNonNull => {
                if self.stack.last().unwrap().is_null() {
                    return Err(Trap::new("null reference"));
                }
            }
            BrOnNull(l) => {
                if self.stack.last().unwrap().is_null() {
                    self.pop();
                    self.branch(*l);
                }
            }
            BrOnNonNull(l) => {
                if self.stack.last().unwrap().is_null() {
                    self.pop();
                } else {
                    self.branch(*l);
                }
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
                let addr = crate::exec::addr_of(self.pop());
                self.last_mem = Some((
                    addr.wrapping_add(arg.offset),
                    crate::opcodes::mem_op(*op).unwrap().bytes,
                    false,
                ));
                let mem = &store.memories[module.memories[arg.mem as usize] as usize];
                let v = load(&mem.data, *op, addr, arg.offset)?;
                self.stack.push(v);
            }
            Instr::Store(op, arg) => {
                let v = self.pop();
                let addr = crate::exec::addr_of(self.pop());
                self.last_mem = Some((
                    addr.wrapping_add(arg.offset),
                    crate::opcodes::mem_op(*op).unwrap().bytes,
                    true,
                ));
                let mem = &mut store.memories[module.memories[arg.mem as usize] as usize];
                store_mem(&mut mem.data, *op, addr, arg.offset, v)?;
            }
            Atomic(op, arg) => self.atomic(store, &module, *op, arg)?,
            AtomicFence => {}
            MemorySize(m) => {
                let mem = &store.memories[module.memories[*m as usize] as usize];
                self.stack.push(mem.index_value(mem.pages() as u64));
            }
            MemoryGrow(m) => {
                let mem = &mut store.memories[module.memories[*m as usize] as usize];
                let delta = crate::exec::addr_of(self.stack.pop().unwrap());
                let r = mem.grow(delta);
                self.stack.push(mem.index_value(r as u64));
            }
            I32Const(v) => self.stack.push(Value::I32(*v)),
            I64Const(v) => self.stack.push(Value::I64(*v)),
            F32Const(v) => self.stack.push(Value::F32(*v)),
            F64Const(v) => self.stack.push(Value::F64(*v)),
            RefNull(t) => self.stack.push(store.default_in(&module, *t)),
            BrOnCast(l, _, to) | BrOnCastFail(l, _, to) => {
                let to = store.canon_ref(&module, *to);
                let hit = store.ref_matches(*self.stack.last().unwrap(), to);
                if hit == matches!(ins, BrOnCast(..)) {
                    self.branch(*l);
                }
            }
            RefEq | StructNew(_) | StructNewDefault(_) | StructGet(..) | StructSet(..)
            | ArrayNew(_) | ArrayNewDefault(_) | ArrayNewFixed(..) | ArrayNewData(..)
            | ArrayNewElem(..) | ArrayGet(..) | ArraySet(_) | ArrayLen | ArrayFill(_)
            | ArrayCopy(..) | ArrayInitData(..) | ArrayInitElem(..) | RefTest(_) | RefCast(_)
            | AnyConvertExtern | ExternConvertAny | RefI31 | I31Get(_) => {
                store.gc_op(&module, ins, &mut self.stack)?
            }
            RefIsNull => {
                let null = ref_of(self.pop()).is_none();
                self.stack.push(Value::I32(null as i32));
            }
            RefFunc(f) => self
                .stack
                .push(Value::FuncRef(Some(module.funcs[*f as usize]))),
            TruncSat(_) | TableGet(_) | TableSet(_) | TableSize(_) | TableGrow(_)
            | TableFill(_) | TableCopy(..) | TableInit(..) | ElemDrop(_) | MemoryInit(..)
            | DataDrop(_) | MemoryCopy(..) | MemoryFill(_) => {
                exec_store_op(store, &module, ins, &mut self.stack)?
            }
            Num(op) => exec_num(&mut self.stack, *op)?,
            V128Const(_) | Shuffle(_) | SimdLane(..) | Simd(_) => {
                simd::exec_instr(ins, &mut self.stack, None)?;
            }
            SimdMem(_, arg) | SimdMemLane(_, arg, _) => {
                let mem = &mut store.memories[module.memories[arg.mem as usize] as usize].data;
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
    /// An index, offset or length: i32, or i64 for a 64-bit memory or table. One too large for
    /// this machine becomes usize::MAX, which is always out of bounds.
    fn pop_idx(stack: &mut Vec<Value>) -> usize {
        usize::try_from(crate::exec::addr_of(pop(stack))).unwrap_or(usize::MAX)
    }
    match ins {
        TruncSat(k) => crate::exec::exec_trunc_sat(stack, *k),
        TableGet(x) => {
            let i = pop_idx(stack);
            let t = &store.tables[module.tables[*x as usize] as usize];
            let v = t
                .get(i)
                .ok_or_else(|| Trap::new("out of bounds table access"))?;
            stack.push(v);
        }
        TableSet(x) => {
            let v = ref_of(pop(stack));
            let i = pop_idx(stack);
            let t = &mut store.tables[module.tables[*x as usize] as usize];
            *t.elems
                .get_mut(i)
                .ok_or_else(|| Trap::new("out of bounds table access"))? = v;
        }
        TableSize(x) => {
            let t = &store.tables[module.tables[*x as usize] as usize];
            stack.push(t.index_value(t.elems.len() as u64));
        }
        TableGrow(x) => {
            let n = crate::exec::addr_of(pop(stack));
            let v = ref_of(pop(stack));
            let t = &mut store.tables[module.tables[*x as usize] as usize];
            let old = t.elems.len() as u64;
            let limit = t.max.unwrap_or(MAX_TABLE as u64).min(MAX_TABLE as u64);
            let r = match old.checked_add(n) {
                Some(new) if new <= limit => {
                    t.elems.resize(new as usize, v);
                    old as i64
                }
                _ => -1,
            };
            stack.push(t.index_value(r as u64));
        }
        TableFill(x) => {
            let n = pop_idx(stack);
            let v = ref_of(pop(stack));
            let i = pop_idx(stack);
            let t = &mut store.tables[module.tables[*x as usize] as usize];
            if i.checked_add(n).is_none_or(|e| e > t.elems.len()) {
                return Err(Trap::new("out of bounds table access"));
            }
            t.elems[i..i + n].fill(v);
        }
        TableCopy(dx, sx) => {
            let n = pop_idx(stack);
            let s = pop_idx(stack);
            let d = pop_idx(stack);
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
            let n = pop_idx(stack);
            let s = pop_idx(stack);
            let d = pop_idx(stack);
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
        MemoryInit(x, m) => {
            let n = pop_idx(stack);
            let s = pop_idx(stack);
            let d = crate::exec::addr_of(pop(stack)) as usize;
            let da = module.datas[*x as usize] as usize;
            let ma = module.memories[*m as usize] as usize;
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
        MemoryCopy(dm, sm) => {
            // With memory64 the length is i64 if either memory is 64-bit.
            let n = crate::exec::addr_of(pop(stack));
            let s = crate::exec::addr_of(pop(stack));
            let d = crate::exec::addr_of(pop(stack));
            let (da, sa) = (
                module.memories[*dm as usize] as usize,
                module.memories[*sm as usize] as usize,
            );
            let fits = |at: u64, len: usize| at.checked_add(n).is_some_and(|e| e <= len as u64);
            if !fits(s, store.memories[sa].data.len()) || !fits(d, store.memories[da].data.len()) {
                return Err(Trap::new("out of bounds memory access"));
            }
            let (s, d, n) = (s as usize, d as usize, n as usize);
            if da == sa {
                store.memories[da].data.copy_within(s..s + n, d);
            } else {
                let bytes = store.memories[sa].data[s..s + n].to_vec();
                store.memories[da].data[d..d + n].copy_from_slice(&bytes);
            }
        }
        MemoryFill(m) => {
            let n = crate::exec::addr_of(pop(stack));
            let v = pop_i32(stack) as u8;
            let d = crate::exec::addr_of(pop(stack));
            let mem = &mut store.memories[module.memories[*m as usize] as usize].data;
            if d.checked_add(n).is_none_or(|e| e > mem.len() as u64) {
                return Err(Trap::new("out of bounds memory access"));
            }
            let (d, n) = (d as usize, n as usize);
            if d.checked_add(n).is_none_or(|e| e > mem.len()) {
                return Err(Trap::new("out of bounds memory access"));
            }
            mem[d..d + n].fill(v);
        }
        _ => unreachable!("not a store instruction"),
    }
    Ok(())
}
