//! The in-memory form of a WebAssembly 2.0 module, shared by the text parser,
//! the binary decoder, the validator and the interpreter.
//!
//! Instructions are kept flat (one `Vec<Instr>` per function, ending in `End`),
//! the way the binary format stores them. Each structured instruction carries
//! the index of its matching `else`/`end`, filled in by [`link_blocks`], so the
//! interpreter can branch without searching and the debugger can show nesting.

#[allow(unused_imports)]
use crate::prelude::*;
use core::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValType {
    I32,
    I64,
    F32,
    F64,
    /// A reference to a function (or null).
    FuncRef,
    /// A reference to something of the host's (or null).
    ExternRef,
    /// A 128-bit vector (SIMD).
    V128,
}

impl ValType {
    pub fn name(self) -> &'static str {
        match self {
            ValType::I32 => "i32",
            ValType::I64 => "i64",
            ValType::F32 => "f32",
            ValType::F64 => "f64",
            ValType::FuncRef => "funcref",
            ValType::ExternRef => "externref",
            ValType::V128 => "v128",
        }
    }

    pub fn is_ref(self) -> bool {
        matches!(self, ValType::FuncRef | ValType::ExternRef)
    }
}

impl fmt::Display for ValType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FuncType {
    pub params: Vec<ValType>,
    pub results: Vec<ValType>,
}

impl fmt::Display for FuncType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |v: &[ValType]| v.iter().map(|t| t.name()).collect::<Vec<_>>().join(" ");
        write!(f, "[{}] -> [{}]", list(&self.params), list(&self.results))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub min: u64,
    pub max: Option<u64>,
    /// A 64-bit memory or table (WebAssembly 3.0's memory64): i64 addresses and sizes.
    pub is64: bool,
}

impl Limits {
    /// The type of this memory's or table's addresses, indices and sizes.
    pub fn index_type(&self) -> ValType {
        if self.is64 {
            ValType::I64
        } else {
            ValType::I32
        }
    }
}

/// A table: its element type and size limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableType {
    pub elem: ValType,
    pub limits: Limits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalType {
    pub ty: ValType,
    pub mutable: bool,
}

/// A value. Floats are kept as raw bits so NaN payloads survive untouched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    I32(i32),
    I64(i64),
    F32(u32),
    F64(u64),
    /// A function reference: the function's store address, or null.
    FuncRef(Option<u32>),
    /// A host reference (the spec scripts' `ref.extern n`), or null.
    ExternRef(Option<u32>),
    /// A 128-bit vector, as its 16 bytes in little-endian (memory) order.
    V128([u8; 16]),
}

impl Value {
    pub fn ty(self) -> ValType {
        match self {
            Value::I32(_) => ValType::I32,
            Value::I64(_) => ValType::I64,
            Value::F32(_) => ValType::F32,
            Value::F64(_) => ValType::F64,
            Value::FuncRef(_) => ValType::FuncRef,
            Value::ExternRef(_) => ValType::ExternRef,
            Value::V128(_) => ValType::V128,
        }
    }

    pub fn default_of(ty: ValType) -> Value {
        match ty {
            ValType::I32 => Value::I32(0),
            ValType::I64 => Value::I64(0),
            ValType::F32 => Value::F32(0),
            ValType::F64 => Value::F64(0),
            ValType::FuncRef => Value::FuncRef(None),
            ValType::ExternRef => Value::ExternRef(None),
            ValType::V128 => Value::V128([0; 16]),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Value::I32(v) => write!(f, "i32:{v}"),
            Value::I64(v) => write!(f, "i64:{v}"),
            Value::F32(b) => write!(f, "f32:{}", crate::float::fmt_f32(b)),
            Value::F64(b) => write!(f, "f64:{}", crate::float::fmt_f64(b)),
            Value::FuncRef(None) => write!(f, "ref.null func"),
            Value::FuncRef(Some(a)) => write!(f, "ref.func {a}"),
            Value::ExternRef(None) => write!(f, "ref.null extern"),
            Value::ExternRef(Some(n)) => write!(f, "ref.extern {n}"),
            Value::V128(v) => write!(f, "v128:{}", crate::simd::fmt_v128(&v)),
        }
    }
}

/// A block's type: nothing, one result, or (multi-value) a function type by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockType {
    Empty,
    Value(ValType),
    Type(u32),
}

impl BlockType {
    /// The block's parameters and results (`types` is the module's type section).
    pub fn sig(self, types: &[FuncType]) -> (Vec<ValType>, Vec<ValType>) {
        match self {
            BlockType::Empty => (vec![], vec![]),
            BlockType::Value(t) => (vec![], vec![t]),
            BlockType::Type(i) => types
                .get(i as usize)
                .map(|f| (f.params.clone(), f.results.clone()))
                .unwrap_or_default(),
        }
    }

    /// How many values the block takes and leaves.
    pub fn arity(self, types: &[FuncType]) -> (usize, usize) {
        match self {
            BlockType::Empty => (0, 0),
            BlockType::Value(_) => (0, 1),
            BlockType::Type(i) => types
                .get(i as usize)
                .map(|f| (f.params.len(), f.results.len()))
                .unwrap_or((0, 0)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemArg {
    /// log2 of the alignment hint
    pub align: u32,
    pub offset: u64,
    /// Which memory (WebAssembly 3.0's multiple memories; 0 before).
    pub mem: u32,
}

/// One instruction. Numeric instructions without immediates are `Num(opcode)`,
/// loads and stores carry their opcode byte too (see [`crate::opcodes`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Instr {
    Unreachable,
    Nop,
    /// `end` is the index of the matching `End`.
    Block {
        ty: BlockType,
        end: u32,
    },
    Loop {
        ty: BlockType,
        end: u32,
    },
    /// `else_` is the index of the matching `Else`, or of the `End` when there is none.
    If {
        ty: BlockType,
        else_: u32,
        end: u32,
    },
    Else {
        end: u32,
    },
    End,
    Br(u32),
    BrIf(u32),
    BrTable(Box<[u32]>, u32),
    Return,
    Call(u32),
    /// (type index, table index)
    CallIndirect(u32, u32),
    /// Tail calls (WebAssembly 3.0): the callee replaces the caller's frame.
    ReturnCall(u32),
    /// (type index, table index)
    ReturnCallIndirect(u32, u32),
    Drop,
    Select,
    /// `select` with an explicit type (required for references).
    /// `select t*`: valid only with exactly one type (the validator says so).
    SelectT(Vec<ValType>),
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    GlobalGet(u32),
    GlobalSet(u32),
    Load(u8, MemArg),
    Store(u8, MemArg),
    MemorySize(u32),
    MemoryGrow(u32),
    I32Const(i32),
    I64Const(i64),
    F32Const(u32),
    F64Const(u64),
    Num(u8),
    /// The saturating float-to-int conversions, by their 0xFC sub-opcode (0 to 7).
    TruncSat(u8),
    RefNull(ValType),
    RefIsNull,
    RefFunc(u32),
    TableGet(u32),
    TableSet(u32),
    TableSize(u32),
    TableGrow(u32),
    TableFill(u32),
    /// (destination table, source table)
    TableCopy(u32, u32),
    /// (table, element segment)
    TableInit(u32, u32),
    ElemDrop(u32),
    /// (data segment, memory)
    MemoryInit(u32, u32),
    DataDrop(u32),
    /// (destination memory, source memory)
    MemoryCopy(u32, u32),
    MemoryFill(u32),
    /// `v128.const`, as its 16 bytes.
    V128Const([u8; 16]),
    /// `i8x16.shuffle`: the 16 lane indices.
    Shuffle([u8; 16]),
    /// SIMD loads and `v128.store`, by their 0xFD sub-opcode (see [`crate::simd`]).
    SimdMem(u16, MemArg),
    /// `v128.loadN_lane` / `v128.storeN_lane`: (sub-opcode, memarg, lane).
    SimdMemLane(u16, MemArg, u8),
    /// `*.extract_lane` / `*.replace_lane`: (sub-opcode, lane).
    SimdLane(u16, u8),
    /// Every other SIMD instruction, by its sub-opcode.
    Simd(u16),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImportDesc {
    Func(u32),
    Table(TableType),
    Memory(Limits),
    Global(GlobalType),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub module: String,
    pub name: String,
    pub desc: ImportDesc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternKind {
    Func,
    Table,
    Memory,
    Global,
}

impl ExternKind {
    pub fn name(self) -> &'static str {
        match self {
            ExternKind::Func => "func",
            ExternKind::Table => "table",
            ExternKind::Memory => "memory",
            ExternKind::Global => "global",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub name: String,
    pub kind: ExternKind,
    pub index: u32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Func {
    pub type_idx: u32,
    /// Declared locals (not including parameters).
    pub locals: Vec<ValType>,
    pub body: Vec<Instr>,
    /// Debug info, when the module came from text: the function's `$name`,
    /// names of params and locals, and each instruction's source offset.
    pub name: Option<String>,
    pub local_names: Vec<Option<String>>,
    pub offsets: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Global {
    pub ty: GlobalType,
    pub init: Vec<Instr>,
}

/// How a segment is used: copied in at instantiation, kept for `table.init` /
/// `memory.init`, or (elements only) just declaring functions `ref.func` may name.
#[derive(Clone, Debug, PartialEq)]
pub enum SegMode {
    Active { index: u32, offset: Vec<Instr> },
    Passive,
    Declarative,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Elem {
    pub ty: ValType,
    pub mode: SegMode,
    /// One constant expression per element (`ref.func f`, `ref.null t`, `global.get g`), each ending in End.
    pub init: Vec<Vec<Instr>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    pub mode: SegMode,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Module {
    pub types: Vec<FuncType>,
    pub imports: Vec<Import>,
    pub funcs: Vec<Func>,
    pub tables: Vec<TableType>,
    pub memories: Vec<Limits>,
    pub globals: Vec<Global>,
    pub exports: Vec<Export>,
    pub start: Option<u32>,
    pub elems: Vec<Elem>,
    pub datas: Vec<Data>,
    /// The data count section, when present (needed before code that uses data indices).
    pub data_count: Option<u32>,
    /// Custom sections, by name, in order (the `name` section is also applied to
    /// funcs; `glass.source` and `glass.map` carry the source a compiler started from).
    pub customs: Vec<(String, Vec<u8>)>,
}

impl Module {
    pub fn imported(&self, kind: ExternKind) -> usize {
        self.imports
            .iter()
            .filter(|i| {
                matches!(
                    (&i.desc, kind),
                    (ImportDesc::Func(_), ExternKind::Func)
                        | (ImportDesc::Table(_), ExternKind::Table)
                        | (ImportDesc::Memory(_), ExternKind::Memory)
                        | (ImportDesc::Global(_), ExternKind::Global)
                )
            })
            .count()
    }

    /// Type of function `idx` in the function index space (imports first).
    pub fn func_type(&self, idx: u32) -> Option<&FuncType> {
        let mut i = idx as usize;
        for imp in &self.imports {
            if let ImportDesc::Func(t) = imp.desc {
                if i == 0 {
                    return self.types.get(t as usize);
                }
                i -= 1;
            }
        }
        self.funcs
            .get(i)
            .and_then(|f| self.types.get(f.type_idx as usize))
    }

    pub fn global_type(&self, idx: u32) -> Option<GlobalType> {
        let mut i = idx as usize;
        for imp in &self.imports {
            if let ImportDesc::Global(g) = imp.desc {
                if i == 0 {
                    return Some(g);
                }
                i -= 1;
            }
        }
        self.globals.get(i).map(|g| g.ty)
    }

    /// Type of table `idx` (imports first).
    pub fn table_type(&self, idx: u32) -> Option<TableType> {
        let mut i = idx as usize;
        for imp in &self.imports {
            if let ImportDesc::Table(t) = imp.desc {
                if i == 0 {
                    return Some(t);
                }
                i -= 1;
            }
        }
        self.tables.get(i).copied()
    }

    pub fn table_count(&self) -> usize {
        self.imported(ExternKind::Table) + self.tables.len()
    }

    pub fn memory_count(&self) -> usize {
        self.imported(ExternKind::Memory) + self.memories.len()
    }

    pub fn func_count(&self) -> usize {
        self.imported(ExternKind::Func) + self.funcs.len()
    }

    pub fn global_count(&self) -> usize {
        self.imported(ExternKind::Global) + self.globals.len()
    }
}

/// Fills in the `end`/`else_` indices of structured instructions. Returns an
/// error message when blocks don't nest (an `else` without an `if`, a missing
/// `end`, or stray instructions after the final `end`).
pub fn link_blocks(body: &mut [Instr]) -> Result<(), &'static str> {
    let mut open: Vec<usize> = Vec::new();
    // The function body itself is an implicit block closed by its last End.
    let mut closed_function = false;
    for i in 0..body.len() {
        if closed_function {
            return Err("instructions after the function's end");
        }
        match body[i] {
            Instr::Block { .. } | Instr::Loop { .. } | Instr::If { .. } => open.push(i),
            Instr::Else { .. } => {
                let Some(&start) = open.last() else {
                    return Err("else without if");
                };
                match &mut body[start] {
                    Instr::If { else_, .. } if *else_ == u32::MAX => *else_ = i as u32,
                    _ => return Err("else without if"),
                }
            }
            Instr::End => match open.pop() {
                None => closed_function = true,
                Some(start) => {
                    let end = i as u32;
                    match &mut body[start] {
                        Instr::Block { end: e, .. } | Instr::Loop { end: e, .. } => *e = end,
                        Instr::If { else_, end: e, .. } => {
                            *e = end;
                            if *else_ == u32::MAX {
                                *else_ = end;
                            } else {
                                let at = *else_ as usize;
                                body[at] = Instr::Else { end };
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            },
            _ => {}
        }
    }
    if !closed_function {
        return Err("missing end");
    }
    Ok(())
}

/// Same nesting check for a constant expression (globals, offsets): it must end with End.
pub fn check_const_end(expr: &[Instr]) -> Result<(), &'static str> {
    match expr.last() {
        Some(Instr::End) => Ok(()),
        _ => Err("missing end"),
    }
}

/// Placeholder index used before [`link_blocks`] runs.
pub const UNLINKED: u32 = u32::MAX;
