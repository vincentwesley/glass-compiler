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

/// What a reference points at (WebAssembly 3.0). The abstract heap types form
/// three hierarchies, each with a bottom type that only null inhabits:
/// `func` ⊇ every function type ⊇ `nofunc`; `extern` ⊇ `noextern`;
/// `exn` ⊇ `noexn`; and, for garbage collection, `any` ⊇ `eq` ⊇ `i31`,
/// `struct`, `array` ⊇ `none`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeapType {
    Func,
    NoFunc,
    Extern,
    NoExtern,
    Exn,
    NoExn,
    Any,
    Eq,
    I31,
    Struct,
    Array,
    None,
    /// A defined type, by its index in the module's type section (or, in the
    /// store, by its canonical index).
    Type(u32),
}

impl HeapType {
    /// The top of this heap type's hierarchy. A defined type is a function
    /// type until garbage collection adds structs and arrays.
    pub fn top(self) -> HeapType {
        match self {
            HeapType::Func | HeapType::NoFunc | HeapType::Type(_) => HeapType::Func,
            HeapType::Extern | HeapType::NoExtern => HeapType::Extern,
            HeapType::Exn | HeapType::NoExn => HeapType::Exn,
            _ => HeapType::Any,
        }
    }

    /// The bottom of this heap type's hierarchy.
    pub fn bottom(self) -> HeapType {
        match self.top() {
            HeapType::Func => HeapType::NoFunc,
            HeapType::Extern => HeapType::NoExtern,
            HeapType::Exn => HeapType::NoExn,
            _ => HeapType::None,
        }
    }

    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            HeapType::Func => "func",
            HeapType::NoFunc => "nofunc",
            HeapType::Extern => "extern",
            HeapType::NoExtern => "noextern",
            HeapType::Exn => "exn",
            HeapType::NoExn => "noexn",
            HeapType::Any => "any",
            HeapType::Eq => "eq",
            HeapType::I31 => "i31",
            HeapType::Struct => "struct",
            HeapType::Array => "array",
            HeapType::None => "none",
            HeapType::Type(_) => return None,
        })
    }

    pub fn from_name(s: &str) -> Option<HeapType> {
        Some(match s {
            "func" => HeapType::Func,
            "nofunc" => HeapType::NoFunc,
            "extern" => HeapType::Extern,
            "noextern" => HeapType::NoExtern,
            "exn" => HeapType::Exn,
            "noexn" => HeapType::NoExn,
            "any" => HeapType::Any,
            "eq" => HeapType::Eq,
            "i31" => HeapType::I31,
            "struct" => HeapType::Struct,
            "array" => HeapType::Array,
            "none" => HeapType::None,
            _ => return None,
        })
    }
}

impl fmt::Display for HeapType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(n) => f.write_str(n),
            None => match self {
                HeapType::Type(i) => write!(f, "{i}"),
                _ => unreachable!(),
            },
        }
    }
}

/// Whether heap type `a` is a subtype of `b`. `same` says whether two defined
/// types are the same type (module-relative indices in the validator, the
/// store's canonical indices at run time). Defined types are function types
/// with no declared supertypes until garbage collection.
pub fn heap_sub(a: HeapType, b: HeapType, same: &dyn Fn(u32, u32) -> bool) -> bool {
    use HeapType::*;
    match (a, b) {
        (Type(x), Type(y)) => same(x, y),
        _ if a == b => true,
        (Type(_), Func) => true,
        (NoFunc, Func | Type(_)) => true,
        (NoExtern, Extern) | (NoExn, Exn) => true,
        (None, Any | Eq | I31 | Struct | Array) => true,
        (Eq | I31 | Struct | Array, Any) => true,
        (I31 | Struct | Array, Eq) => true,
        _ => false,
    }
}

/// Whether value type `a` is a subtype of `b` (see [`heap_sub`]).
pub fn val_sub(a: ValType, b: ValType, same: &dyn Fn(u32, u32) -> bool) -> bool {
    match (a, b) {
        (ValType::Ref(x), ValType::Ref(y)) => {
            (y.nullable || !x.nullable) && heap_sub(x.heap, y.heap, same)
        }
        _ => a == b,
    }
}

/// Rewrites every defined-type index in a value type.
pub fn map_types(t: ValType, f: &dyn Fn(u32) -> u32) -> ValType {
    match t {
        ValType::Ref(RefType {
            nullable,
            heap: HeapType::Type(k),
        }) => ValType::Ref(RefType {
            nullable,
            heap: HeapType::Type(f(k)),
        }),
        _ => t,
    }
}

/// Rewrites every defined-type index in a function type.
pub fn map_func_type(ft: &FuncType, f: &dyn Fn(u32) -> u32) -> FuncType {
    FuncType {
        params: ft.params.iter().map(|&t| map_types(t, f)).collect(),
        results: ft.results.iter().map(|&t| map_types(t, f)).collect(),
    }
}

/// The key that identifies type `own` up to equivalence (iso-recursive, each
/// type its own recursion group until garbage collection adds `rec`): its
/// structure, with references to itself marked as such and references to
/// earlier types replaced by their canonical index (`canon`).
pub fn type_key(ft: &FuncType, own: u32, canon: &dyn Fn(u32) -> u32) -> String {
    let mapped = map_func_type(ft, &|k| if k == own { u32::MAX } else { canon(k) });
    format!("{mapped:?}")
}

/// A reference type: `(ref null? heaptype)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RefType {
    pub nullable: bool,
    pub heap: HeapType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValType {
    I32,
    I64,
    F32,
    F64,
    /// A 128-bit vector (SIMD).
    V128,
    /// A reference (`funcref` is `(ref null func)`).
    Ref(RefType),
}

impl ValType {
    pub const FUNCREF: ValType = ValType::null_ref(HeapType::Func);
    pub const EXTERNREF: ValType = ValType::null_ref(HeapType::Extern);
    pub const EXNREF: ValType = ValType::null_ref(HeapType::Exn);

    pub const fn null_ref(heap: HeapType) -> ValType {
        ValType::Ref(RefType {
            nullable: true,
            heap,
        })
    }

    pub const fn non_null(heap: HeapType) -> ValType {
        ValType::Ref(RefType {
            nullable: false,
            heap,
        })
    }

    pub fn is_ref(self) -> bool {
        matches!(self, ValType::Ref(_))
    }

    pub fn ref_type(self) -> Option<RefType> {
        match self {
            ValType::Ref(r) => Some(r),
            _ => None,
        }
    }

    /// Whether a local of this type may be left unset (it has a default).
    pub fn defaultable(self) -> bool {
        !matches!(
            self,
            ValType::Ref(RefType {
                nullable: false,
                ..
            })
        )
    }
}

impl fmt::Display for ValType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValType::I32 => f.write_str("i32"),
            ValType::I64 => f.write_str("i64"),
            ValType::F32 => f.write_str("f32"),
            ValType::F64 => f.write_str("f64"),
            ValType::V128 => f.write_str("v128"),
            ValType::Ref(RefType {
                nullable: true,
                heap:
                    h @ (HeapType::Func
                    | HeapType::Extern
                    | HeapType::Exn
                    | HeapType::Any
                    | HeapType::Eq
                    | HeapType::I31
                    | HeapType::Struct
                    | HeapType::Array),
            }) => write!(f, "{h}ref"),
            ValType::Ref(RefType {
                nullable: true,
                heap: HeapType::None,
            }) => f.write_str("nullref"),
            ValType::Ref(RefType {
                nullable: true,
                heap: HeapType::NoFunc,
            }) => f.write_str("nullfuncref"),
            ValType::Ref(RefType {
                nullable: true,
                heap: HeapType::NoExtern,
            }) => f.write_str("nullexternref"),
            ValType::Ref(RefType {
                nullable: true,
                heap: HeapType::NoExn,
            }) => f.write_str("nullexnref"),
            ValType::Ref(RefType { nullable, heap }) => {
                write!(f, "(ref {}{heap})", if *nullable { "null " } else { "" })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FuncType {
    pub params: Vec<ValType>,
    pub results: Vec<ValType>,
}

impl fmt::Display for FuncType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |v: &[ValType]| {
            v.iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        };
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
    /// A caught exception: its address in the store, or null.
    ExnRef(Option<u32>),
    /// A 128-bit vector, as its 16 bytes in little-endian (memory) order.
    V128([u8; 16]),
}

impl Value {
    /// The null reference of a heap type's hierarchy.
    pub fn null(heap: HeapType) -> Value {
        match heap.top() {
            HeapType::Extern => Value::ExternRef(None),
            HeapType::Exn => Value::ExnRef(None),
            _ => Value::FuncRef(None),
        }
    }

    /// Whether a value given from outside (an argument) fits a type: the same
    /// number type, or a reference in the right hierarchy, non-null if need be.
    pub fn fits(self, t: ValType) -> bool {
        match (self.ty(), t) {
            (ValType::Ref(v), ValType::Ref(r)) => {
                v.heap.top() == r.heap.top() && (r.nullable || !self.is_null())
            }
            (a, b) => a == b,
        }
    }

    pub fn is_null(self) -> bool {
        matches!(
            self,
            Value::FuncRef(None) | Value::ExternRef(None) | Value::ExnRef(None)
        )
    }

    pub fn ty(self) -> ValType {
        match self {
            Value::I32(_) => ValType::I32,
            Value::I64(_) => ValType::I64,
            Value::F32(_) => ValType::F32,
            Value::F64(_) => ValType::F64,
            Value::FuncRef(_) => ValType::FUNCREF,
            Value::ExternRef(_) => ValType::EXTERNREF,
            Value::ExnRef(_) => ValType::EXNREF,
            Value::V128(_) => ValType::V128,
        }
    }

    pub fn default_of(ty: ValType) -> Value {
        match ty {
            ValType::I32 => Value::I32(0),
            ValType::I64 => Value::I64(0),
            ValType::F32 => Value::F32(0),
            ValType::F64 => Value::F64(0),
            ValType::V128 => Value::V128([0; 16]),
            ValType::Ref(r) => Value::null(r.heap),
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
            Value::ExnRef(None) => write!(f, "ref.null exn"),
            Value::ExnRef(Some(n)) => write!(f, "exnref {n}"),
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
    /// Exception handling (WebAssembly 3.0): a block whose catch clauses
    /// handle exceptions thrown inside it, by branching to their label.
    TryTable {
        ty: BlockType,
        catches: Box<[Catch]>,
        end: u32,
    },
    /// Throws a new exception of tag x, its payload taken from the stack.
    Throw(u32),
    /// Throws again the exception an `exnref` on the stack refers to.
    ThrowRef,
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
    /// Typed function references (WebAssembly 3.0): call the function a
    /// `(ref null $t)` on the stack points at (type index).
    CallRef(u32),
    ReturnCallRef(u32),
    /// Traps on null, else leaves the reference, now non-null.
    RefAsNonNull,
    /// Branches (label) if the reference is null, dropping it; else keeps it.
    BrOnNull(u32),
    /// Branches (label) with the reference if it is not null; else drops it.
    BrOnNonNull(u32),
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
    /// An exception tag, by its type index.
    Tag(u32),
}

/// A `try_table` catch clause: which exceptions it takes and the label it
/// branches to (with the payload, and for the `_ref` forms the exception).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Catch {
    Catch(u32, u32),
    CatchRef(u32, u32),
    CatchAll(u32),
    CatchAllRef(u32),
}

impl Catch {
    pub fn label(self) -> u32 {
        match self {
            Catch::Catch(_, l)
            | Catch::CatchRef(_, l)
            | Catch::CatchAll(l)
            | Catch::CatchAllRef(l) => l,
        }
    }

    pub fn tag(self) -> Option<u32> {
        match self {
            Catch::Catch(t, _) | Catch::CatchRef(t, _) => Some(t),
            _ => None,
        }
    }

    pub fn with_ref(self) -> bool {
        matches!(self, Catch::CatchRef(..) | Catch::CatchAllRef(_))
    }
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
    Tag,
}

impl ExternKind {
    pub fn name(self) -> &'static str {
        match self {
            ExternKind::Func => "func",
            ExternKind::Table => "table",
            ExternKind::Memory => "memory",
            ExternKind::Global => "global",
            ExternKind::Tag => "tag",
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
    /// Each defined table's initial value, a constant expression (WebAssembly
    /// 3.0), or `None` for null. Parallel to `tables`.
    pub table_inits: Vec<Option<Vec<Instr>>>,
    /// Exception tags defined here, by type index (their payload is its params).
    pub tags: Vec<u32>,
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
                        | (ImportDesc::Tag(_), ExternKind::Tag)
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

    pub fn tag_count(&self) -> usize {
        self.imported(ExternKind::Tag) + self.tags.len()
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
            Instr::Block { .. }
            | Instr::Loop { .. }
            | Instr::If { .. }
            | Instr::TryTable { .. } => open.push(i),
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
                        Instr::Block { end: e, .. }
                        | Instr::Loop { end: e, .. }
                        | Instr::TryTable { end: e, .. } => *e = end,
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
