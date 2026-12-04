//! Module validation for WebAssembly 2.0 (without SIMD), following the
//! algorithm in the spec's appendix: an operand stack of (possibly unknown)
//! types and a stack of control frames, each with its parameter and result
//! types (multi-value). Messages use the testsuite's wording ("type mismatch", …).

use crate::module::*;
use crate::opcodes::{mem_op, num_op, TRUNC_SAT};
#[allow(unused_imports)]
use crate::prelude::*;
use crate::simd::{simd_op, Kind as SimdKind};
use alloc::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub struct ValidationError {
    pub message: String,
    /// Function index (in the function index space) and instruction index, when inside code.
    pub func: Option<u32>,
    pub instr: Option<usize>,
}

type Result<T> = core::result::Result<T, ValidationError>;

fn err<T>(message: &str) -> Result<T> {
    Err(ValidationError {
        message: message.into(),
        func: None,
        instr: None,
    })
}

const MAX_PAGES: u64 = 65536;
const MAX_PAGES64: u64 = 1 << 48;
const MAX_TABLE32: u64 = u32::MAX as u64;

/// The function indices named outside function bodies (in element segments,
/// exports and global initialisers): the only ones `ref.func` may take.
fn declared_refs(m: &Module) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    let mut scan = |expr: &[Instr]| {
        for i in expr {
            if let Instr::RefFunc(f) = i {
                out.insert(*f);
            }
        }
    };
    for e in &m.elems {
        for x in &e.init {
            scan(x);
        }
    }
    for g in &m.globals {
        scan(&g.init);
    }
    for e in &m.exports {
        if e.kind == ExternKind::Func {
            out.insert(e.index);
        }
    }
    out
}

/// The module's types: which are equivalent, and subtyping between value types.
struct Types {
    /// Each type's canonical index: its position in the first recursion group
    /// equivalent to its own.
    canon: Vec<u32>,
    defs: Vec<SubType>,
}

impl TypeCtx for Types {
    fn kind(&self, x: u32) -> CompKind {
        self.defs
            .get(x as usize)
            .map_or(CompKind::Func, |d| d.comp.kind())
    }

    fn sub_def(&self, x: u32, y: u32) -> bool {
        let want = self.canon.get(y as usize);
        let mut at = Some(x);
        while let Some(z) = at {
            if self.canon.get(z as usize) == want {
                return true;
            }
            at = self.defs.get(z as usize).and_then(|d| d.sup);
        }
        false
    }
}

/// Every value type a defined type mentions.
fn def_valtypes(ft: &FuncType, d: &SubType) -> Vec<ValType> {
    let mut v: Vec<ValType> = ft.params.iter().chain(&ft.results).copied().collect();
    match &d.comp {
        CompType::Func => {}
        CompType::Struct(fs) => v.extend(fs.iter().map(|f| f.storage.unpacked())),
        CompType::Array(f) => v.push(f.storage.unpacked()),
    }
    v
}

impl Types {
    fn new(m: &Module) -> Result<Types> {
        let defs = m.all_defs();
        let n = defs.len() as u32;
        let mut canon: Vec<u32> = vec![0; n as usize];
        let mut keys: BTreeMap<String, u32> = BTreeMap::new();
        let mut i = 0;
        while i < n {
            let (start, len) = defs[i as usize].group;
            let end = start + len.max(1);
            // A type may refer to anything in its own group and before it; a
            // supertype must come before the type itself.
            for k in start..end {
                let d = &defs[k as usize];
                for t in def_valtypes(&m.types[k as usize], d) {
                    if type_index(t).is_some_and(|x| x >= end) {
                        return err("unknown type");
                    }
                }
                if d.sup.is_some_and(|x| x >= k) {
                    return err("unknown type");
                }
            }
            let key = group_key(&m.types, &defs, start, end - start, &|k| canon[k as usize]);
            let base = *keys.entry(key).or_insert(start);
            for k in start..end {
                canon[k as usize] = base + (k - start);
            }
            i = end;
        }
        let tys = Types { canon, defs };
        for k in 0..n {
            let d = &tys.defs[k as usize];
            let Some(s) = d.sup else { continue };
            let sd = &tys.defs[s as usize];
            if sd.is_final
                || !tys.comp_sub(
                    &m.types[k as usize],
                    &d.comp,
                    &m.types[s as usize],
                    &sd.comp,
                )
            {
                return err("sub type");
            }
        }
        Ok(tys)
    }

    /// Whether a type's structure may extend its declared supertype's.
    fn comp_sub(&self, af: &FuncType, a: &CompType, bf: &FuncType, b: &CompType) -> bool {
        match (a, b) {
            (CompType::Func, CompType::Func) => {
                self.subs(&bf.params, &af.params) && self.subs(&af.results, &bf.results)
            }
            (CompType::Struct(x), CompType::Struct(y)) => {
                x.len() >= y.len() && x.iter().zip(y).all(|(p, q)| self.field_sub(*p, *q))
            }
            (CompType::Array(x), CompType::Array(y)) => self.field_sub(*x, *y),
            _ => false,
        }
    }

    fn storage_sub(&self, a: Storage, b: Storage) -> bool {
        match (a, b) {
            (Storage::Val(x), Storage::Val(y)) => self.sub(x, y),
            _ => a == b,
        }
    }

    /// A mutable field must keep its type; an immutable one may narrow it.
    pub fn field_sub(&self, a: FieldType, b: FieldType) -> bool {
        a.mutable == b.mutable
            && self.storage_sub(a.storage, b.storage)
            && (!a.mutable || self.storage_sub(b.storage, a.storage))
    }

    /// Checks a value type names only types that exist.
    fn check(&self, t: ValType) -> Result<()> {
        if type_index(t).is_some_and(|k| k as usize >= self.canon.len()) {
            return err("unknown type");
        }
        Ok(())
    }

    fn check_all(&self, ts: &[ValType]) -> Result<()> {
        ts.iter().try_for_each(|&t| self.check(t))
    }

    fn sub(&self, a: ValType, b: ValType) -> bool {
        val_sub(a, b, self)
    }

    fn subs(&self, a: &[ValType], b: &[ValType]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| self.sub(x, y))
    }
}

/// The defined type a value type refers to, if any.
fn type_index(t: ValType) -> Option<u32> {
    match t {
        ValType::Ref(RefType {
            heap: HeapType::Type(k),
            ..
        }) => Some(k),
        _ => None,
    }
}

pub fn validate(m: &Module) -> Result<()> {
    let tys = Types::new(m)?;
    // Function, table, memory and global types in index order.
    let mut funcs: Vec<u32> = Vec::new();
    let mut tables: Vec<TableType> = Vec::new();
    let mut memories: Vec<Limits> = Vec::new();
    let mut globals: Vec<GlobalType> = Vec::new();
    let mut tags: Vec<u32> = Vec::new();
    for imp in &m.imports {
        match imp.desc {
            ImportDesc::Func(t) => {
                if t as usize >= m.types.len() {
                    return err("unknown type");
                }
                funcs.push(t);
            }
            ImportDesc::Table(t) => {
                tys.check(t.elem)?;
                tables.push(t)
            }
            ImportDesc::Memory(l) => memories.push(l),
            ImportDesc::Global(g) => {
                tys.check(g.ty)?;
                globals.push(g)
            }
            ImportDesc::Tag(t) => tags.push(t),
        }
    }
    // A tag's type is a function type with no results: its params are the payload.
    tags.extend(m.tags.iter().copied());
    for &t in &tags {
        match m.types.get(t as usize) {
            None => return err("unknown type"),
            Some(ft) if !ft.results.is_empty() => return err("non-empty tag result type"),
            Some(_) => {}
        }
    }
    for f in &m.funcs {
        if f.type_idx as usize >= m.types.len() {
            return err("unknown type");
        }
        funcs.push(f.type_idx);
    }
    tables.extend(m.tables.iter().copied());
    memories.extend(m.memories.iter().copied());
    for t in &tables {
        tys.check(t.elem)?;
        if !t.limits.is64
            && (t.limits.min > MAX_TABLE32 || t.limits.max.is_some_and(|x| x > MAX_TABLE32))
        {
            return err("table size must be at most 2^32-1");
        }
        if let Some(max) = t.limits.max {
            if t.limits.min > max {
                return err("size minimum must not be greater than maximum");
            }
        }
        if t.limits.shared {
            return err("tables cannot be shared");
        }
    }
    for mem in &memories {
        let cap = if mem.is64 { MAX_PAGES64 } else { MAX_PAGES };
        if mem.min > cap || mem.max.is_some_and(|x| x > cap) {
            return err(if mem.is64 {
                "memory size must be at most 2^48 pages"
            } else {
                "memory size must be at most 65536 pages (4GiB)"
            });
        }
        if let Some(max) = mem.max {
            if mem.min > max {
                return err("size minimum must not be greater than maximum");
            }
        }
        if mem.shared && mem.max.is_none() {
            return err("shared memory must have maximum");
        }
    }

    // Globals: initialisers may read the globals before them (imported or not).
    for g in &m.globals {
        tys.check(g.ty.ty)?;
        const_expr(&g.init, g.ty.ty, &globals, &funcs, &tys)?;
        globals.push(g.ty);
    }
    // A defined table's initial value: a constant expression, needed when its
    // references can't be null.
    // The table section comes before the globals: only imported ones are visible.
    let imported_globals = globals.len() - m.globals.len();
    for (i, t) in m.tables.iter().enumerate() {
        match m.table_inits.get(i).and_then(|x| x.as_ref()) {
            Some(init) => const_expr(init, t.elem, &globals[..imported_globals], &funcs, &tys)?,
            None if !t.elem.defaultable() => return err("type mismatch"),
            None => {}
        }
    }

    let refs = declared_refs(m);
    let module_ctx = ModuleCtx {
        m,
        funcs: &funcs,
        tables: &tables,
        memories: &memories,
        globals: &globals,
        refs: &refs,
        tys: &tys,
        tags: &tags,
    };
    for e in &m.elems {
        match &e.mode {
            SegMode::Active { index, offset } => {
                let Some(t) = tables.get(*index as usize) else {
                    return err("unknown table");
                };
                const_expr(offset, t.limits.index_type(), &globals, &funcs, &tys)?;
                if !tys.sub(e.ty, t.elem) {
                    return err("type mismatch");
                }
            }
            SegMode::Passive | SegMode::Declarative => {}
        }
        tys.check(e.ty)?;
        for x in &e.init {
            const_expr(x, e.ty, &globals, &funcs, &tys)?;
        }
    }
    for d in &m.datas {
        if let SegMode::Active { index, offset } = &d.mode {
            let Some(mem) = memories.get(*index as usize) else {
                return err("unknown memory");
            };
            const_expr(offset, mem.index_type(), &globals, &funcs, &tys)?;
        }
    }
    let imported_funcs = funcs.len() - m.funcs.len();
    for (i, f) in m.funcs.iter().enumerate() {
        let func_index = (imported_funcs + i) as u32;
        validate_func(&module_ctx, f).map_err(|mut e| {
            e.func = Some(func_index);
            e
        })?;
    }

    if let Some(s) = m.start {
        let Some(&t) = funcs.get(s as usize) else {
            return err("unknown function");
        };
        let ft = &m.types[t as usize];
        if !ft.params.is_empty() || !ft.results.is_empty() {
            return err("start function");
        }
    }
    let mut names = BTreeSet::new();
    for e in &m.exports {
        if !names.insert(e.name.as_str()) {
            return err("duplicate export name");
        }
        let ok = match e.kind {
            ExternKind::Func => (e.index as usize) < funcs.len(),
            ExternKind::Table => (e.index as usize) < tables.len(),
            ExternKind::Memory => (e.index as usize) < memories.len(),
            ExternKind::Global => (e.index as usize) < globals.len(),
            ExternKind::Tag => (e.index as usize) < tags.len(),
        };
        if !ok {
            return err(&format!("unknown {}", e.kind.name()));
        }
    }
    Ok(())
}

/// A constant expression (WebAssembly 3.0's extended form): constants, `global.get` of an
/// immutable global, `ref.null`, `ref.func`, and `i32`/`i64` `add`, `sub` and `mul`, leaving
/// exactly one value of type `ty`.
fn const_expr(
    expr: &[Instr],
    ty: ValType,
    globals: &[GlobalType],
    funcs: &[u32],
    tys: &Types,
) -> Result<()> {
    use ValType::*;
    let mut stack: Vec<ValType> = Vec::new();
    for ins in expr {
        let t = match ins {
            Instr::I32Const(_) => I32,
            Instr::I64Const(_) => I64,
            Instr::F32Const(_) => F32,
            Instr::F64Const(_) => F64,
            Instr::V128Const(_) => V128,
            Instr::RefNull(t) => {
                tys.check(*t)?;
                *t
            }
            Instr::RefFunc(f) => match funcs.get(*f as usize) {
                Some(&t) => ValType::non_null(HeapType::Type(t)),
                None => return err("unknown function"),
            },
            Instr::GlobalGet(x) => match globals.get(*x as usize) {
                Some(g) if g.mutable => return err("constant expression required"),
                Some(g) => g.ty,
                None => return err("unknown global"),
            },
            Instr::Num(op) if EXTENDED_CONST.contains(op) => {
                let t = if *op < 0x7c { I32 } else { I64 };
                for _ in 0..2 {
                    if stack.pop() != Some(t) {
                        return err("type mismatch");
                    }
                }
                t
            }
            Instr::StructNew(x) | Instr::StructNewDefault(x) => {
                let Some(CompType::Struct(fs)) = tys.defs.get(*x as usize).map(|d| &d.comp) else {
                    return err("type mismatch");
                };
                let need: Vec<ValType> = fs.iter().map(|f| f.storage.unpacked()).collect();
                if matches!(ins, Instr::StructNew(_)) {
                    const_pop(&mut stack, &need, tys)?;
                } else if !need.iter().all(|t| t.defaultable()) {
                    return err("type mismatch");
                }
                ValType::non_null(HeapType::Type(*x))
            }
            Instr::ArrayNew(x) | Instr::ArrayNewDefault(x) | Instr::ArrayNewFixed(x, _) => {
                let Some(CompType::Array(f)) = tys.defs.get(*x as usize).map(|d| &d.comp) else {
                    return err("type mismatch");
                };
                let t = f.storage.unpacked();
                match ins {
                    Instr::ArrayNew(_) => const_pop(&mut stack, &[t, I32], tys)?,
                    Instr::ArrayNewDefault(_) if t.defaultable() => {
                        const_pop(&mut stack, &[I32], tys)?
                    }
                    Instr::ArrayNewFixed(_, n) => {
                        const_pop(&mut stack, &vec![t; *n as usize], tys)?
                    }
                    _ => return err("type mismatch"),
                }
                ValType::non_null(HeapType::Type(*x))
            }
            Instr::RefI31 => {
                const_pop(&mut stack, &[I32], tys)?;
                ValType::non_null(HeapType::I31)
            }
            Instr::AnyConvertExtern | Instr::ExternConvertAny => {
                let (from, to) = if matches!(ins, Instr::AnyConvertExtern) {
                    (HeapType::Extern, HeapType::Any)
                } else {
                    (HeapType::Any, HeapType::Extern)
                };
                let nullable = match stack.pop() {
                    Some(t @ Ref(r)) if tys.sub(t, ValType::null_ref(from)) => r.nullable,
                    _ => return err("type mismatch"),
                };
                Ref(RefType { nullable, heap: to })
            }
            Instr::End => break,
            _ => return err("constant expression required"),
        };
        stack.push(t);
    }
    match stack.as_slice() {
        [t] if tys.sub(*t, ty) => Ok(()),
        _ => err("type mismatch"),
    }
}

/// Pops `want` (in stack order) off a constant expression's stack.
fn const_pop(stack: &mut Vec<ValType>, want: &[ValType], tys: &Types) -> Result<()> {
    for &w in want.iter().rev() {
        match stack.pop() {
            Some(t) if tys.sub(t, w) => {}
            _ => return err("type mismatch"),
        }
    }
    Ok(())
}

/// The arithmetic constant expressions may use: i32.add, sub, mul and i64.add, sub, mul.
pub const EXTENDED_CONST: [u8; 6] = [0x6a, 0x6b, 0x6c, 0x7c, 0x7d, 0x7e];

struct ModuleCtx<'a> {
    m: &'a Module,
    funcs: &'a [u32],
    tables: &'a [TableType],
    memories: &'a [Limits],
    globals: &'a [GlobalType],
    refs: &'a BTreeSet<u32>,
    tys: &'a Types,
    tags: &'a [u32],
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Block,
    Loop,
    If,
    Else,
}

struct Ctrl {
    kind: Kind,
    params: Vec<ValType>,
    results: Vec<ValType>,
    height: usize,
    unreachable: bool,
    /// How many local initialisations were logged when the block opened: those
    /// after it are undone when it ends.
    init_mark: usize,
}

struct FuncCheck<'a> {
    ops: Vec<Option<ValType>>,
    ctrls: Vec<Ctrl>,
    locals: Vec<ValType>,
    results: &'a [ValType],
    tys: &'a Types,
    /// Whether each local is set (non-nullable references start unset).
    inits: Vec<bool>,
    /// Locals set since a block opened, in order.
    init_log: Vec<usize>,
}

impl FuncCheck<'_> {
    fn push(&mut self, t: Option<ValType>) {
        self.ops.push(t);
    }

    fn push_all(&mut self, ts: &[ValType]) {
        for &t in ts {
            self.ops.push(Some(t));
        }
    }

    fn pop(&mut self) -> Result<Option<ValType>> {
        let c = self.ctrls.last().unwrap();
        if self.ops.len() == c.height {
            if c.unreachable {
                return Ok(None);
            }
            return err("type mismatch");
        }
        Ok(self.ops.pop().unwrap())
    }

    fn pop_expect(&mut self, want: ValType) -> Result<()> {
        match self.pop()? {
            Some(t) if !self.tys.sub(t, want) => err("type mismatch"),
            _ => Ok(()),
        }
    }

    /// Pops a reference of any type (`None`: unknown, in unreachable code).
    fn pop_ref(&mut self) -> Result<Option<RefType>> {
        match self.pop()? {
            Some(ValType::Ref(r)) => Ok(Some(r)),
            Some(_) => err("type mismatch"),
            None => Ok(None),
        }
    }

    fn pop_all(&mut self, want: &[ValType]) -> Result<()> {
        for &t in want.iter().rev() {
            self.pop_expect(t)?;
        }
        Ok(())
    }

    /// The types a branch to label `depth` carries: a loop's parameters, else the results.
    fn label_types(&self, depth: u32) -> Result<Vec<ValType>> {
        let n = self.ctrls.len();
        if depth as usize >= n {
            return err("unknown label");
        }
        let c = &self.ctrls[n - 1 - depth as usize];
        Ok(if c.kind == Kind::Loop {
            c.params.clone()
        } else {
            c.results.clone()
        })
    }

    fn set_unreachable(&mut self) {
        let c = self.ctrls.last_mut().unwrap();
        self.ops.truncate(c.height);
        c.unreachable = true;
    }

    fn push_ctrl(&mut self, kind: Kind, params: Vec<ValType>, results: Vec<ValType>) {
        let height = self.ops.len();
        let p = params.clone();
        self.ctrls.push(Ctrl {
            kind,
            params,
            results,
            height,
            unreachable: false,
            init_mark: self.init_log.len(),
        });
        self.push_all(&p);
    }

    /// Checks the stack holds exactly the frame's results, then pops the frame.
    fn end_frame(&mut self) -> Result<Ctrl> {
        let results = self.ctrls.last().unwrap().results.clone();
        self.pop_all(&results)?;
        if self.ops.len() != self.ctrls.last().unwrap().height {
            return err("type mismatch");
        }
        let frame = self.ctrls.pop().unwrap();
        // Locals set inside the block are unset again after it.
        for x in self.init_log.drain(frame.init_mark..) {
            self.inits[x] = false;
        }
        Ok(frame)
    }
}

fn validate_func(mc: &ModuleCtx, f: &Func) -> Result<()> {
    let ft = &mc.m.types[f.type_idx as usize];
    mc.tys.check_all(&f.locals)?;
    let mut locals = ft.params.clone();
    locals.extend_from_slice(&f.locals);
    let inits = (0..locals.len())
        .map(|i| i < ft.params.len() || locals[i].defaultable())
        .collect();
    let mut c = FuncCheck {
        ops: Vec::new(),
        ctrls: Vec::new(),
        locals,
        results: &ft.results,
        tys: mc.tys,
        inits,
        init_log: Vec::new(),
    };
    // The function body is the outermost block.
    c.ctrls.push(Ctrl {
        kind: Kind::Block,
        params: vec![],
        results: ft.results.clone(),
        height: 0,
        unreachable: false,
        init_mark: 0,
    });

    for (pc, ins) in f.body.iter().enumerate() {
        step(mc, &mut c, ins).map_err(|mut e| {
            e.instr = Some(pc);
            e
        })?;
        if c.ctrls.is_empty() && pc + 1 != f.body.len() {
            return Err(ValidationError {
                message: "instructions after the function's end".into(),
                func: None,
                instr: Some(pc + 1),
            });
        }
    }
    if !c.ctrls.is_empty() {
        return err("missing end");
    }
    Ok(())
}

fn block_sig(mc: &ModuleCtx, ty: &BlockType) -> Result<(Vec<ValType>, Vec<ValType>)> {
    match ty {
        BlockType::Type(i) if *i as usize >= mc.m.types.len() => return err("unknown type"),
        BlockType::Value(t) => mc.tys.check(*t)?,
        _ => {}
    }
    Ok(ty.sig(&mc.m.types))
}

fn table(mc: &ModuleCtx, x: u32) -> Result<TableType> {
    mc.tables
        .get(x as usize)
        .copied()
        .map_or_else(|| err("unknown table"), Ok)
}

fn memory(mc: &ModuleCtx, x: u32) -> Result<Limits> {
    mc.memories
        .get(x as usize)
        .copied()
        .map_or_else(|| err("unknown memory"), Ok)
}

/// The address type of memory `arg.mem`, once the offset is known to fit it.
fn mem_arg(mc: &ModuleCtx, arg: &MemArg) -> Result<ValType> {
    let lim = memory(mc, arg.mem)?;
    if !lim.is64 && arg.offset > u32::MAX as u64 {
        return err("offset out of range");
    }
    Ok(lim.index_type())
}

/// The smaller of two index types: i32 unless both are i64.
fn min_index(a: ValType, b: ValType) -> ValType {
    if a == ValType::I64 && b == ValType::I64 {
        ValType::I64
    } else {
        ValType::I32
    }
}

fn data(mc: &ModuleCtx, d: u32) -> Result<()> {
    // Binary modules declare the count (the decoder requires it for these
    // instructions); text modules count their data segments.
    let n =
        mc.m.data_count
            .map(|n| n as usize)
            .unwrap_or(mc.m.datas.len());
    if d as usize >= n {
        return err("unknown data segment");
    }
    Ok(())
}

fn elem(mc: &ModuleCtx, e: u32) -> Result<ValType> {
    mc.m.elems
        .get(e as usize)
        .map(|e| e.ty)
        .map_or_else(|| err("unknown elem segment"), Ok)
}

fn struct_fields<'a>(c: &'a FuncCheck, x: u32) -> Result<&'a [FieldType]> {
    match c.tys.defs.get(x as usize).map(|d| &d.comp) {
        None => err("unknown type"),
        Some(CompType::Struct(fs)) => Ok(fs),
        Some(_) => err("type mismatch"),
    }
}

fn array_field(c: &FuncCheck, x: u32) -> Result<FieldType> {
    match c.tys.defs.get(x as usize).map(|d| &d.comp) {
        None => err("unknown type"),
        Some(CompType::Array(f)) => Ok(*f),
        Some(_) => err("type mismatch"),
    }
}

fn mutable(f: FieldType) -> Result<FieldType> {
    if f.mutable {
        Ok(f)
    } else {
        err("immutable field")
    }
}

/// `array.new_data` and `array.init_data` copy bytes: numbers and vectors only.
fn numeric(f: FieldType) -> Result<FieldType> {
    if f.storage.unpacked().is_ref() {
        err("array type is not numeric or vector")
    } else {
        Ok(f)
    }
}

/// The checks `.get_s`/`.get_u` (packed only) and `.get` (not packed) share.
fn packed_ok(f: FieldType, signed: Option<bool>) -> Result<()> {
    if f.storage.is_packed() != signed.is_some() {
        return err("type mismatch");
    }
    Ok(())
}

fn ref_to(x: u32, nullable: bool) -> ValType {
    ValType::Ref(RefType {
        nullable,
        heap: HeapType::Type(x),
    })
}

fn elem_into(c: &FuncCheck, mc: &ModuleCtx, e: u32, f: FieldType) -> Result<()> {
    let et = elem(mc, e)?;
    if !c.tys.sub(et, f.storage.unpacked()) {
        return err("type mismatch");
    }
    Ok(())
}

fn step(mc: &ModuleCtx, c: &mut FuncCheck, ins: &Instr) -> Result<()> {
    use Instr::*;
    use ValType::I32;
    match ins {
        Unreachable => c.set_unreachable(),
        Nop => {}
        Block { ty, .. } | Loop { ty, .. } => {
            let kind = if matches!(ins, Block { .. }) {
                Kind::Block
            } else {
                Kind::Loop
            };
            let (params, results) = block_sig(mc, ty)?;
            c.pop_all(&params)?;
            c.push_ctrl(kind, params, results);
        }
        If { ty, .. } => {
            c.pop_expect(I32)?;
            let (params, results) = block_sig(mc, ty)?;
            c.pop_all(&params)?;
            c.push_ctrl(Kind::If, params, results);
        }
        Else { .. } => {
            if c.ctrls.last().map(|x| x.kind) != Some(Kind::If) {
                return err("else without if");
            }
            let frame = c.end_frame()?;
            c.push_ctrl(Kind::Else, frame.params, frame.results);
        }
        End => {
            let frame = c.end_frame()?;
            if frame.kind == Kind::If && !c.tys.subs(&frame.params, &frame.results) {
                // An `if` without `else` passes its parameters through as its results.
                return err("type mismatch");
            }
            c.push_all(&frame.results);
        }
        TryTable { ty, catches, .. } => {
            let (params, results) = block_sig(mc, ty)?;
            // Catch labels are relative to the block around the try_table.
            for k in catches.iter() {
                let mut carried = match k.tag() {
                    Some(x) => {
                        let Some(&t) = mc.tags.get(x as usize) else {
                            return err("unknown tag");
                        };
                        mc.m.types[t as usize].params.clone()
                    }
                    None => Vec::new(),
                };
                if k.with_ref() {
                    carried.push(ValType::non_null(HeapType::Exn));
                }
                let lt = c.label_types(k.label())?;
                if !c.tys.subs(&carried, &lt) {
                    return err("type mismatch");
                }
            }
            c.pop_all(&params)?;
            c.push_ctrl(Kind::Block, params, results);
        }
        Throw(x) => {
            let Some(&t) = mc.tags.get(*x as usize) else {
                return err("unknown tag");
            };
            let p = mc.m.types[t as usize].params.clone();
            c.pop_all(&p)?;
            c.set_unreachable();
        }
        ThrowRef => {
            c.pop_expect(ValType::EXNREF)?;
            c.set_unreachable();
        }
        Br(l) => {
            let t = c.label_types(*l)?;
            c.pop_all(&t)?;
            c.set_unreachable();
        }
        BrIf(l) => {
            c.pop_expect(I32)?;
            let t = c.label_types(*l)?;
            c.pop_all(&t)?;
            c.push_all(&t);
        }
        BrTable(labels, default) => {
            c.pop_expect(I32)?;
            let t = c.label_types(*default)?;
            for &l in labels.iter() {
                let lt = c.label_types(l)?;
                if lt.len() != t.len() {
                    return err("type mismatch");
                }
                // Each target checks the operands against its own types.
                let saved = c.ops.clone();
                c.pop_all(&lt)?;
                c.ops = saved;
            }
            c.pop_all(&t)?;
            c.set_unreachable();
        }
        Return => {
            let r = c.results.to_vec();
            c.pop_all(&r)?;
            c.set_unreachable();
        }
        Call(x) => {
            let Some(&t) = mc.funcs.get(*x as usize) else {
                return err("unknown function");
            };
            let ft = &mc.m.types[t as usize];
            c.pop_all(&ft.params)?;
            c.push_all(&ft.results);
        }
        ReturnCall(x) => {
            let Some(&t) = mc.funcs.get(*x as usize) else {
                return err("unknown function");
            };
            let ft = &mc.m.types[t as usize];
            // The callee's results become this function's.
            if !c.tys.subs(&ft.results, c.results) {
                return err("type mismatch");
            }
            c.pop_all(&ft.params)?;
            c.set_unreachable();
        }
        ReturnCallIndirect(t, x) => {
            let tt = table(mc, *x)?;
            if !c.tys.sub(tt.elem, ValType::FUNCREF) {
                return err("type mismatch");
            }
            let Some(ft) = mc.m.types.get(*t as usize) else {
                return err("unknown type");
            };
            if !c.tys.subs(&ft.results, c.results) {
                return err("type mismatch");
            }
            c.pop_expect(tt.limits.index_type())?;
            c.pop_all(&ft.params)?;
            c.set_unreachable();
        }
        CallRef(t) | ReturnCallRef(t) => {
            let Some(ft) = mc.m.types.get(*t as usize) else {
                return err("unknown type");
            };
            c.pop_expect(ValType::null_ref(HeapType::Type(*t)))?;
            c.pop_all(&ft.params)?;
            if matches!(ins, CallRef(_)) {
                c.push_all(&ft.results);
            } else {
                if !c.tys.subs(&ft.results, c.results) {
                    return err("type mismatch");
                }
                c.set_unreachable();
            }
        }
        RefEq => {
            let eq = ValType::null_ref(HeapType::Eq);
            c.pop_expect(eq)?;
            c.pop_expect(eq)?;
            c.push(Some(I32));
        }
        StructNew(x) => {
            let ts: Vec<ValType> = struct_fields(c, *x)?
                .iter()
                .map(|f| f.storage.unpacked())
                .collect();
            c.pop_all(&ts)?;
            c.push(Some(ref_to(*x, false)));
        }
        StructNewDefault(x) => {
            if !struct_fields(c, *x)?
                .iter()
                .all(|f| f.storage.unpacked().defaultable())
            {
                return err("type mismatch");
            }
            c.push(Some(ref_to(*x, false)));
        }
        StructGet(x, i, signed) => {
            let Some(&f) = struct_fields(c, *x)?.get(*i as usize) else {
                return err("unknown field");
            };
            packed_ok(f, *signed)?;
            c.pop_expect(ref_to(*x, true))?;
            c.push(Some(f.storage.unpacked()));
        }
        StructSet(x, i) => {
            let Some(&f) = struct_fields(c, *x)?.get(*i as usize) else {
                return err("unknown field");
            };
            mutable(f)?;
            c.pop_expect(f.storage.unpacked())?;
            c.pop_expect(ref_to(*x, true))?;
        }
        ArrayNew(x) => {
            let f = array_field(c, *x)?;
            c.pop_all(&[f.storage.unpacked(), I32])?;
            c.push(Some(ref_to(*x, false)));
        }
        ArrayNewDefault(x) => {
            if !array_field(c, *x)?.storage.unpacked().defaultable() {
                return err("type mismatch");
            }
            c.pop_expect(I32)?;
            c.push(Some(ref_to(*x, false)));
        }
        ArrayNewFixed(x, n) => {
            let t = array_field(c, *x)?.storage.unpacked();
            for _ in 0..*n {
                c.pop_expect(t)?;
            }
            c.push(Some(ref_to(*x, false)));
        }
        ArrayNewData(x, d) => {
            numeric(array_field(c, *x)?)?;
            data(mc, *d)?;
            c.pop_all(&[I32, I32])?;
            c.push(Some(ref_to(*x, false)));
        }
        ArrayNewElem(x, e) => {
            let f = array_field(c, *x)?;
            elem_into(c, mc, *e, f)?;
            c.pop_all(&[I32, I32])?;
            c.push(Some(ref_to(*x, false)));
        }
        ArrayGet(x, signed) => {
            let f = array_field(c, *x)?;
            packed_ok(f, *signed)?;
            c.pop_all(&[ref_to(*x, true), I32])?;
            c.push(Some(f.storage.unpacked()));
        }
        ArraySet(x) => {
            let f = mutable(array_field(c, *x)?)?;
            c.pop_all(&[ref_to(*x, true), I32, f.storage.unpacked()])?;
        }
        ArrayLen => {
            c.pop_expect(ValType::null_ref(HeapType::Array))?;
            c.push(Some(I32));
        }
        ArrayFill(x) => {
            let f = mutable(array_field(c, *x)?)?;
            c.pop_all(&[ref_to(*x, true), I32, f.storage.unpacked(), I32])?;
        }
        ArrayCopy(x, y) => {
            let fx = mutable(array_field(c, *x)?)?;
            let fy = array_field(c, *y)?;
            let ok = match (fy.storage, fx.storage) {
                (Storage::Val(a), Storage::Val(b)) => c.tys.sub(a, b),
                (a, b) => a == b,
            };
            if !ok {
                return err("type mismatch");
            }
            c.pop_all(&[ref_to(*x, true), I32, ref_to(*y, true), I32, I32])?;
        }
        ArrayInitData(x, d) => {
            numeric(mutable(array_field(c, *x)?)?)?;
            data(mc, *d)?;
            c.pop_all(&[ref_to(*x, true), I32, I32, I32])?;
        }
        ArrayInitElem(x, e) => {
            let f = mutable(array_field(c, *x)?)?;
            elem_into(c, mc, *e, f)?;
            c.pop_all(&[ref_to(*x, true), I32, I32, I32])?;
        }
        RefTest(rt) | RefCast(rt) => {
            c.tys.check(ValType::Ref(*rt))?;
            let top = rt.heap.top_in(c.tys);
            if let Some(r) = c.pop_ref()? {
                if r.heap.top_in(c.tys) != top {
                    return err("type mismatch");
                }
            }
            c.push(Some(if matches!(ins, RefTest(_)) {
                I32
            } else {
                ValType::Ref(*rt)
            }));
        }
        BrOnCast(l, from, to) | BrOnCastFail(l, from, to) => {
            c.tys.check(ValType::Ref(*from))?;
            c.tys.check(ValType::Ref(*to))?;
            if !c.tys.sub(ValType::Ref(*to), ValType::Ref(*from)) {
                return err("type mismatch");
            }
            // What is left when the cast fails: `from` minus `to`.
            let rest = RefType {
                nullable: from.nullable && !to.nullable,
                heap: from.heap,
            };
            let (taken, kept) = if matches!(ins, BrOnCast(..)) {
                (*to, rest)
            } else {
                (rest, *to)
            };
            let mut t = c.label_types(*l)?;
            let Some(last) = t.pop() else {
                return err("type mismatch");
            };
            if !c.tys.sub(ValType::Ref(taken), last) {
                return err("type mismatch");
            }
            c.pop_expect(ValType::Ref(*from))?;
            c.pop_all(&t)?;
            c.push_all(&t);
            c.push(Some(ValType::Ref(kept)));
        }
        AnyConvertExtern | ExternConvertAny => {
            let (from, to) = if matches!(ins, AnyConvertExtern) {
                (HeapType::Extern, HeapType::Any)
            } else {
                (HeapType::Any, HeapType::Extern)
            };
            let r = c.pop_ref()?;
            if let Some(r) = r {
                if !c.tys.sub(ValType::Ref(r), ValType::null_ref(from)) {
                    return err("type mismatch");
                }
            }
            c.push(Some(ValType::Ref(RefType {
                nullable: r.is_none_or(|r| r.nullable),
                heap: to,
            })));
        }
        RefI31 => {
            c.pop_expect(I32)?;
            c.push(Some(ValType::non_null(HeapType::I31)));
        }
        I31Get(_) => {
            c.pop_expect(ValType::null_ref(HeapType::I31))?;
            c.push(Some(I32));
        }
        RefAsNonNull => match c.pop_ref()? {
            Some(r) => c.push(Some(ValType::non_null(r.heap))),
            None => c.push(None),
        },
        BrOnNull(l) => {
            let r = c.pop_ref()?;
            let t = c.label_types(*l)?;
            c.pop_all(&t)?;
            c.push_all(&t);
            c.push(r.map(|r| ValType::non_null(r.heap)));
        }
        BrOnNonNull(l) => {
            let r = c.pop_ref()?;
            let mut t = c.label_types(*l)?;
            // The label takes the reference, non-null, as its last value.
            let Some(last) = t.pop() else {
                return err("type mismatch");
            };
            if !last.is_ref() {
                return err("type mismatch");
            }
            if let Some(r) = r {
                if !c.tys.sub(ValType::non_null(r.heap), last) {
                    return err("type mismatch");
                }
            }
            c.pop_all(&t)?;
            c.push_all(&t);
        }
        CallIndirect(t, x) => {
            let tt = table(mc, *x)?;
            if !c.tys.sub(tt.elem, ValType::FUNCREF) {
                return err("type mismatch");
            }
            let Some(ft) = mc.m.types.get(*t as usize) else {
                return err("unknown type");
            };
            c.pop_expect(tt.limits.index_type())?;
            c.pop_all(&ft.params)?;
            c.push_all(&ft.results);
        }
        Drop => {
            c.pop()?;
        }
        Select => {
            c.pop_expect(I32)?;
            let a = c.pop()?;
            let b = c.pop()?;
            // Without a type, select only takes numbers.
            if a.is_some_and(|t| t.is_ref()) || b.is_some_and(|t| t.is_ref()) {
                return err("type mismatch");
            }
            match (a, b) {
                (Some(x), Some(y)) if x != y => return err("type mismatch"),
                (Some(x), _) | (None, Some(x)) => c.push(Some(x)),
                (None, None) => c.push(None),
            }
        }
        SelectT(ts) => {
            let [t] = ts.as_slice() else {
                return err("invalid result arity");
            };
            c.tys.check(*t)?;
            c.pop_expect(I32)?;
            c.pop_expect(*t)?;
            c.pop_expect(*t)?;
            c.push(Some(*t));
        }
        LocalGet(x) | LocalSet(x) | LocalTee(x) => {
            let Some(&t) = c.locals.get(*x as usize) else {
                return err("unknown local");
            };
            let x = *x as usize;
            match ins {
                LocalGet(_) => {
                    if !c.inits[x] {
                        return err("uninitialized local");
                    }
                    c.push(Some(t))
                }
                _ => {
                    c.pop_expect(t)?;
                    if !c.inits[x] {
                        c.inits[x] = true;
                        c.init_log.push(x);
                    }
                    if matches!(ins, LocalTee(_)) {
                        c.push(Some(t));
                    }
                }
            }
        }
        GlobalGet(x) => {
            let Some(g) = mc.globals.get(*x as usize) else {
                return err("unknown global");
            };
            c.push(Some(g.ty));
        }
        GlobalSet(x) => {
            let Some(g) = mc.globals.get(*x as usize) else {
                return err("unknown global");
            };
            if !g.mutable {
                return err("global is immutable");
            }
            c.pop_expect(g.ty)?;
        }
        Load(op, arg) | Store(op, arg) => {
            let at = mem_arg(mc, arg)?;
            let mo = mem_op(*op).unwrap();
            if arg.align >= 32 || (1u64 << arg.align) > mo.bytes as u64 {
                return err("alignment must not be larger than natural");
            }
            if matches!(ins, Load(..)) {
                c.pop_expect(at)?;
                c.push(Some(mo.ty));
            } else {
                c.pop_expect(mo.ty)?;
                c.pop_expect(at)?;
            }
        }
        Atomic(op, arg) => {
            use crate::atomic::Kind;
            let at = mem_arg(mc, arg)?;
            let o = crate::atomic::op(*op).unwrap();
            if arg.align >= 32 || (1u64 << arg.align) != o.bytes as u64 {
                return err("atomic alignment must be natural");
            }
            let t = o.ty;
            let (params, result): (&[ValType], Option<ValType>) = match o.kind {
                Kind::Notify => (&[ValType::I32], Some(ValType::I32)),
                Kind::Wait => (&[t, ValType::I64], Some(ValType::I32)),
                Kind::Load => (&[], Some(t)),
                Kind::Store => (&[t], None),
                Kind::Rmw(_) => (&[t], Some(t)),
                Kind::Cmpxchg => (&[t, t], Some(t)),
            };
            let mut all = vec![at];
            all.extend_from_slice(params);
            c.pop_all(&all)?;
            if let Some(r) = result {
                c.push(Some(r));
            }
        }
        AtomicFence => {}
        MemorySize(x) => {
            let at = memory(mc, *x)?.index_type();
            c.push(Some(at));
        }
        MemoryGrow(x) => {
            let at = memory(mc, *x)?.index_type();
            c.pop_expect(at)?;
            c.push(Some(at));
        }
        I32Const(_) => c.push(Some(I32)),
        I64Const(_) => c.push(Some(ValType::I64)),
        F32Const(_) => c.push(Some(ValType::F32)),
        F64Const(_) => c.push(Some(ValType::F64)),
        Num(op) => {
            let n = num_op(*op).unwrap();
            c.pop_all(n.params)?;
            c.push(Some(n.result));
        }
        TruncSat(k) => {
            let (_, from, to) = TRUNC_SAT[*k as usize];
            c.pop_expect(from)?;
            c.push(Some(to));
        }
        RefNull(t) => {
            mc.tys.check(*t)?;
            c.push(Some(*t))
        }
        RefIsNull => {
            if c.pop()?.is_some_and(|t| !t.is_ref()) {
                return err("type mismatch");
            }
            c.push(Some(I32));
        }
        RefFunc(f) => {
            if *f as usize >= mc.funcs.len() {
                return err("unknown function");
            }
            if !mc.refs.contains(f) {
                return err("undeclared function reference");
            }
            c.push(Some(ValType::non_null(HeapType::Type(
                mc.funcs[*f as usize],
            ))));
        }
        TableGet(x) => {
            let t = table(mc, *x)?;
            c.pop_expect(t.limits.index_type())?;
            c.push(Some(t.elem));
        }
        TableSet(x) => {
            let t = table(mc, *x)?;
            c.pop_expect(t.elem)?;
            c.pop_expect(t.limits.index_type())?;
        }
        TableSize(x) => {
            let t = table(mc, *x)?;
            c.push(Some(t.limits.index_type()));
        }
        TableGrow(x) => {
            let t = table(mc, *x)?;
            let at = t.limits.index_type();
            c.pop_expect(at)?;
            c.pop_expect(t.elem)?;
            c.push(Some(at));
        }
        TableFill(x) => {
            let t = table(mc, *x)?;
            let at = t.limits.index_type();
            c.pop_expect(at)?;
            c.pop_expect(t.elem)?;
            c.pop_expect(at)?;
        }
        TableCopy(d, s) => {
            let (td, ts) = (table(mc, *d)?, table(mc, *s)?);
            if !c.tys.sub(ts.elem, td.elem) {
                return err("type mismatch");
            }
            let (ad, as_) = (td.limits.index_type(), ts.limits.index_type());
            c.pop_all(&[ad, as_, min_index(ad, as_)])?;
        }
        TableInit(x, e) => {
            let t = table(mc, *x)?;
            if !c.tys.sub(elem(mc, *e)?, t.elem) {
                return err("type mismatch");
            }
            c.pop_all(&[t.limits.index_type(), I32, I32])?;
        }
        ElemDrop(e) => {
            elem(mc, *e)?;
        }
        MemoryInit(d, x) => {
            let at = memory(mc, *x)?.index_type();
            data(mc, *d)?;
            c.pop_all(&[at, I32, I32])?;
        }
        DataDrop(d) => data(mc, *d)?,
        MemoryCopy(d, s) => {
            let ad = memory(mc, *d)?.index_type();
            let as_ = memory(mc, *s)?.index_type();
            c.pop_all(&[ad, as_, min_index(ad, as_)])?;
        }
        MemoryFill(x) => {
            let at = memory(mc, *x)?.index_type();
            c.pop_all(&[at, I32, at])?;
        }
        V128Const(_) => c.push(Some(ValType::V128)),
        Shuffle(lanes) => {
            if lanes.iter().any(|&l| l >= 32) {
                return err("invalid lane index");
            }
            c.pop_all(&[ValType::V128, ValType::V128])?;
            c.push(Some(ValType::V128));
        }
        SimdLane(op, l) => match simd_op(*op as u32).map(|o| o.kind) {
            Some(SimdKind::Extract(t, n)) => {
                if *l >= n {
                    return err("invalid lane index");
                }
                c.pop_expect(ValType::V128)?;
                c.push(Some(t));
            }
            Some(SimdKind::Replace(t, n)) => {
                if *l >= n {
                    return err("invalid lane index");
                }
                c.pop_all(&[ValType::V128, t])?;
                c.push(Some(ValType::V128));
            }
            _ => unreachable!("decoded as a lane instruction"),
        },
        SimdMem(op, arg) => {
            let at = mem_arg(mc, arg)?;
            let kind = simd_op(*op as u32).unwrap().kind;
            let n = match kind {
                SimdKind::Load(n) => n,
                _ => 16,
            };
            if arg.align >= 32 || (1u64 << arg.align) > n as u64 {
                return err("alignment must not be larger than natural");
            }
            if matches!(kind, SimdKind::Load(_)) {
                c.pop_expect(at)?;
                c.push(Some(ValType::V128));
            } else {
                c.pop_all(&[at, ValType::V128])?;
            }
        }
        SimdMemLane(op, arg, l) => {
            let at = mem_arg(mc, arg)?;
            let kind = simd_op(*op as u32).unwrap().kind;
            let (SimdKind::LoadLane(n) | SimdKind::StoreLane(n)) = kind else {
                unreachable!("decoded as a lane load or store")
            };
            if arg.align >= 32 || (1u64 << arg.align) > n as u64 {
                return err("alignment must not be larger than natural");
            }
            if *l as u32 >= 16 / n {
                return err("invalid lane index");
            }
            c.pop_all(&[at, ValType::V128])?;
            if matches!(kind, SimdKind::LoadLane(_)) {
                c.push(Some(ValType::V128));
            }
        }
        Simd(op) => {
            let kind = simd_op(*op as u32).unwrap().kind;
            let v = ValType::V128;
            let (params, result) = match kind {
                SimdKind::Splat(t) => (vec![t], v),
                SimdKind::Unary => (vec![v], v),
                SimdKind::Binary => (vec![v, v], v),
                SimdKind::Ternary => (vec![v, v, v], v),
                SimdKind::Test => (vec![v], I32),
                SimdKind::Shift => (vec![v, I32], v),
                _ => unreachable!("decoded as a plain SIMD instruction"),
            };
            c.pop_all(&params)?;
            c.push(Some(result));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::parse_module_text;

    fn check(src: &str) -> core::result::Result<(), String> {
        let m = parse_module_text(src).map_err(|e| format!("parse: {}", e.message))?;
        validate(&m).map_err(|e| e.message)
    }

    #[test]
    fn accepts_valid_code() {
        check("(module (func (param i32) (result i32) (block (result i32) (br 0 (local.get 0)))))")
            .unwrap();
        check("(module (func (result i32) unreachable i32.add))").unwrap();
        check("(module (func (result i32) (br_table 0 0 (i32.const 1) (i32.const 0))))").unwrap();
        check("(module (memory 1) (func (result i64) (i64.load8_u (i32.const 0))))").unwrap();
    }

    #[test]
    fn rejects_invalid_code() {
        assert_eq!(
            check("(module (func (result i32) (i64.const 1)))"),
            Err("type mismatch".into())
        );
        assert_eq!(
            check(
                "(module (func (result i32) (if (result i32) (i32.const 1) (then (i32.const 1)))))"
            ),
            Err("type mismatch".into())
        );
        assert_eq!(check("(module (func br 1))"), Err("unknown label".into()));
        assert_eq!(
            check("(module (func (i32.load (i32.const 0)) drop))"),
            Err("unknown memory".into())
        );
        assert_eq!(
            check("(module (global i32 (i32.const 0)) (func (global.set 0 (i32.const 1))))"),
            Err("global is immutable".into())
        );
        assert_eq!(
            check("(module (memory 1) (func (drop (i32.load8_s align=2 (i32.const 0)))))"),
            Err("alignment must not be larger than natural".into())
        );
        assert_eq!(
            check("(module (memory 65537))"),
            Err("memory size must be at most 65536 pages (4GiB)".into())
        );
        assert_eq!(
            check("(module (func (export \"a\")) (func (export \"a\")))"),
            Err("duplicate export name".into())
        );
        assert_eq!(
            check("(module (global i32 (i32.div_s (i32.const 1) (i32.const 2))))"),
            Err("constant expression required".into())
        );
    }
}
