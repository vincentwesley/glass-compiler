//! Module validation for WebAssembly 2.0 (without SIMD), following the
//! algorithm in the spec's appendix: an operand stack of (possibly unknown)
//! types and a stack of control frames, each with its parameter and result
//! types (multi-value). Messages use the testsuite's wording ("type mismatch", …).

use crate::module::*;
use crate::opcodes::{mem_op, num_op, TRUNC_SAT};
#[allow(unused_imports)]
use crate::prelude::*;
use crate::simd::{simd_op, Kind as SimdKind};
use alloc::collections::BTreeSet;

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

const MAX_PAGES: u32 = 65536;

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

pub fn validate(m: &Module) -> Result<()> {
    // Function, table, memory and global types in index order.
    let mut funcs: Vec<u32> = Vec::new();
    let mut tables: Vec<TableType> = Vec::new();
    let mut memories: Vec<Limits> = Vec::new();
    let mut globals: Vec<GlobalType> = Vec::new();
    let mut imported_globals = 0usize;
    for imp in &m.imports {
        match imp.desc {
            ImportDesc::Func(t) => {
                if t as usize >= m.types.len() {
                    return err("unknown type");
                }
                funcs.push(t);
            }
            ImportDesc::Table(t) => tables.push(t),
            ImportDesc::Memory(l) => memories.push(l),
            ImportDesc::Global(g) => {
                globals.push(g);
                imported_globals += 1;
            }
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
    if memories.len() > 1 {
        return err("multiple memories");
    }
    for t in &tables {
        if let Some(max) = t.limits.max {
            if t.limits.min > max {
                return err("size minimum must not be greater than maximum");
            }
        }
    }
    for mem in &memories {
        if mem.min > MAX_PAGES || mem.max.is_some_and(|x| x > MAX_PAGES) {
            return err("memory size must be at most 65536 pages (4GiB)");
        }
        if let Some(max) = mem.max {
            if mem.min > max {
                return err("size minimum must not be greater than maximum");
            }
        }
    }

    // Globals: initialisers may only read imported globals.
    for g in &m.globals {
        const_expr(&g.init, g.ty.ty, &globals[..imported_globals], funcs.len())?;
        globals.push(g.ty);
    }

    let refs = declared_refs(m);
    let module_ctx = ModuleCtx {
        m,
        funcs: &funcs,
        tables: &tables,
        memories: memories.len(),
        globals: &globals,
        refs: &refs,
    };
    for e in &m.elems {
        match &e.mode {
            SegMode::Active { index, offset } => {
                let Some(t) = tables.get(*index as usize) else {
                    return err("unknown table");
                };
                const_expr(
                    offset,
                    ValType::I32,
                    &globals[..imported_globals],
                    funcs.len(),
                )?;
                if t.elem != e.ty {
                    return err("type mismatch");
                }
            }
            SegMode::Passive | SegMode::Declarative => {}
        }
        for x in &e.init {
            const_expr(x, e.ty, &globals[..imported_globals], funcs.len())?;
        }
    }
    for d in &m.datas {
        if let SegMode::Active { index, offset } = &d.mode {
            if *index as usize >= memories.len() {
                return err("unknown memory");
            }
            const_expr(
                offset,
                ValType::I32,
                &globals[..imported_globals],
                funcs.len(),
            )?;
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
        };
        if !ok {
            return err(&format!("unknown {}", e.kind.name()));
        }
    }
    Ok(())
}

fn is_const(i: &Instr) -> bool {
    matches!(
        i,
        Instr::I32Const(_)
            | Instr::I64Const(_)
            | Instr::F32Const(_)
            | Instr::F64Const(_)
            | Instr::V128Const(_)
            | Instr::GlobalGet(_)
            | Instr::RefNull(_)
            | Instr::RefFunc(_)
            | Instr::End
    )
}

fn const_expr(expr: &[Instr], ty: ValType, globals: &[GlobalType], nfuncs: usize) -> Result<()> {
    let got = match expr {
        [Instr::I32Const(_), Instr::End] => ValType::I32,
        [Instr::I64Const(_), Instr::End] => ValType::I64,
        [Instr::F32Const(_), Instr::End] => ValType::F32,
        [Instr::F64Const(_), Instr::End] => ValType::F64,
        [Instr::V128Const(_), Instr::End] => ValType::V128,
        [Instr::RefNull(t), Instr::End] => *t,
        [Instr::RefFunc(f), Instr::End] => {
            if *f as usize >= nfuncs {
                return err("unknown function");
            }
            ValType::FuncRef
        }
        [Instr::GlobalGet(x), Instr::End] => match globals.get(*x as usize) {
            Some(g) if g.mutable => return err("constant expression required"),
            Some(g) => g.ty,
            None => return err("unknown global"),
        },
        [Instr::End] => return err("type mismatch"),
        // Anything else is either not constant, or a constant sequence of the wrong length.
        _ => {
            return err(if expr.iter().all(is_const) {
                "type mismatch"
            } else {
                "constant expression required"
            })
        }
    };
    if got != ty {
        return err("type mismatch");
    }
    Ok(())
}

struct ModuleCtx<'a> {
    m: &'a Module,
    funcs: &'a [u32],
    tables: &'a [TableType],
    memories: usize,
    globals: &'a [GlobalType],
    refs: &'a BTreeSet<u32>,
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
}

struct FuncCheck<'a> {
    ops: Vec<Option<ValType>>,
    ctrls: Vec<Ctrl>,
    locals: Vec<ValType>,
    results: &'a [ValType],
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
            Some(t) if t != want => err("type mismatch"),
            _ => Ok(()),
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
        Ok(self.ctrls.pop().unwrap())
    }
}

fn validate_func(mc: &ModuleCtx, f: &Func) -> Result<()> {
    let ft = &mc.m.types[f.type_idx as usize];
    let mut locals = ft.params.clone();
    locals.extend_from_slice(&f.locals);
    let mut c = FuncCheck {
        ops: Vec::new(),
        ctrls: Vec::new(),
        locals,
        results: &ft.results,
    };
    // The function body is the outermost block.
    c.ctrls.push(Ctrl {
        kind: Kind::Block,
        params: vec![],
        results: ft.results.clone(),
        height: 0,
        unreachable: false,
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
    if let BlockType::Type(i) = ty {
        if *i as usize >= mc.m.types.len() {
            return err("unknown type");
        }
    }
    Ok(ty.sig(&mc.m.types))
}

fn table(mc: &ModuleCtx, x: u32) -> Result<TableType> {
    mc.tables
        .get(x as usize)
        .copied()
        .map_or_else(|| err("unknown table"), Ok)
}

fn memory(mc: &ModuleCtx) -> Result<()> {
    if mc.memories == 0 {
        return err("unknown memory");
    }
    Ok(())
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
            if frame.kind == Kind::If && frame.params != frame.results {
                // An `if` without `else` passes its parameters through as its results.
                return err("type mismatch");
            }
            c.push_all(&frame.results);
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
        CallIndirect(t, x) => {
            let tt = table(mc, *x)?;
            if tt.elem != ValType::FuncRef {
                return err("type mismatch");
            }
            let Some(ft) = mc.m.types.get(*t as usize) else {
                return err("unknown type");
            };
            c.pop_expect(I32)?;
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
            c.pop_expect(I32)?;
            c.pop_expect(*t)?;
            c.pop_expect(*t)?;
            c.push(Some(*t));
        }
        LocalGet(x) | LocalSet(x) | LocalTee(x) => {
            let Some(&t) = c.locals.get(*x as usize) else {
                return err("unknown local");
            };
            match ins {
                LocalGet(_) => c.push(Some(t)),
                LocalSet(_) => c.pop_expect(t)?,
                _ => {
                    c.pop_expect(t)?;
                    c.push(Some(t));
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
            memory(mc)?;
            let mo = mem_op(*op).unwrap();
            if arg.align >= 32 || (1u64 << arg.align) > mo.bytes as u64 {
                return err("alignment must not be larger than natural");
            }
            if matches!(ins, Load(..)) {
                c.pop_expect(I32)?;
                c.push(Some(mo.ty));
            } else {
                c.pop_expect(mo.ty)?;
                c.pop_expect(I32)?;
            }
        }
        MemorySize => {
            memory(mc)?;
            c.push(Some(I32));
        }
        MemoryGrow => {
            memory(mc)?;
            c.pop_expect(I32)?;
            c.push(Some(I32));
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
        RefNull(t) => c.push(Some(*t)),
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
            c.push(Some(ValType::FuncRef));
        }
        TableGet(x) => {
            let t = table(mc, *x)?;
            c.pop_expect(I32)?;
            c.push(Some(t.elem));
        }
        TableSet(x) => {
            let t = table(mc, *x)?;
            c.pop_expect(t.elem)?;
            c.pop_expect(I32)?;
        }
        TableSize(x) => {
            table(mc, *x)?;
            c.push(Some(I32));
        }
        TableGrow(x) => {
            let t = table(mc, *x)?;
            c.pop_expect(I32)?;
            c.pop_expect(t.elem)?;
            c.push(Some(I32));
        }
        TableFill(x) => {
            let t = table(mc, *x)?;
            c.pop_expect(I32)?;
            c.pop_expect(t.elem)?;
            c.pop_expect(I32)?;
        }
        TableCopy(d, s) => {
            let (td, ts) = (table(mc, *d)?, table(mc, *s)?);
            if td.elem != ts.elem {
                return err("type mismatch");
            }
            c.pop_all(&[I32, I32, I32])?;
        }
        TableInit(x, e) => {
            let t = table(mc, *x)?;
            if elem(mc, *e)? != t.elem {
                return err("type mismatch");
            }
            c.pop_all(&[I32, I32, I32])?;
        }
        ElemDrop(e) => {
            elem(mc, *e)?;
        }
        MemoryInit(d) => {
            memory(mc)?;
            data(mc, *d)?;
            c.pop_all(&[I32, I32, I32])?;
        }
        DataDrop(d) => data(mc, *d)?,
        MemoryCopy | MemoryFill => {
            memory(mc)?;
            c.pop_all(&[I32, I32, I32])?;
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
            memory(mc)?;
            let kind = simd_op(*op as u32).unwrap().kind;
            let n = match kind {
                SimdKind::Load(n) => n,
                _ => 16,
            };
            if arg.align >= 32 || (1u64 << arg.align) > n as u64 {
                return err("alignment must not be larger than natural");
            }
            if matches!(kind, SimdKind::Load(_)) {
                c.pop_expect(I32)?;
                c.push(Some(ValType::V128));
            } else {
                c.pop_all(&[I32, ValType::V128])?;
            }
        }
        SimdMemLane(op, arg, l) => {
            memory(mc)?;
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
            c.pop_all(&[I32, ValType::V128])?;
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
            check("(module (global i32 (i32.add (i32.const 1) (i32.const 2))))"),
            Err("constant expression required".into())
        );
    }
}
