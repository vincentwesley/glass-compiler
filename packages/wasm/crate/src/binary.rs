//! Decodes the WebAssembly 1.0 binary format into a [`Module`]. Errors use the
//! spec testsuite's wording ("unexpected end", "integer too large", …).

use crate::module::*;
use crate::opcodes::{mem_op, num_op};
#[allow(unused_imports)]
use crate::prelude::*;

#[derive(Debug, Clone, PartialEq)]
pub struct DecodeError {
    pub message: String,
    pub offset: usize,
}

type Result<T> = core::result::Result<T, DecodeError>;

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    /// End of the current section; reads past it are "unexpected end of section or function".
    end: usize,
}

impl<'a> Reader<'a> {
    fn err<T>(&self, message: &str) -> Result<T> {
        Err(DecodeError {
            message: message.to_string(),
            offset: self.pos,
        })
    }

    fn eof_message(&self) -> &'static str {
        if self.end < self.bytes.len() {
            "unexpected end of section or function"
        } else {
            "unexpected end"
        }
    }

    fn byte(&mut self) -> Result<u8> {
        if self.pos >= self.end {
            return self.err(self.eof_message());
        }
        let b = self.bytes[self.pos];
        self.pos += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.end - self.pos {
            return self.err(self.eof_message());
        }
        let s = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn uleb(&mut self, bits: u32) -> Result<u64> {
        let mut result: u64 = 0;
        let mut shift = 0;
        let max_bytes = bits.div_ceil(7);
        for i in 0..max_bytes {
            let b = self.byte()?;
            let low = (b & 0x7f) as u64;
            if i == max_bytes - 1 {
                if b & 0x80 != 0 {
                    return self.err("integer representation too long");
                }
                let used = bits - shift;
                if used < 7 && low >> used != 0 {
                    return self.err("integer too large");
                }
            }
            result |= low << shift;
            if b & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
        }
        unreachable!()
    }

    fn sleb(&mut self, bits: u32) -> Result<i64> {
        let mut result: i64 = 0;
        let mut shift = 0;
        let max_bytes = bits.div_ceil(7);
        for i in 0..max_bytes {
            let b = self.byte()?;
            let low = (b & 0x7f) as i64;
            if i == max_bytes - 1 {
                if b & 0x80 != 0 {
                    return self.err("integer representation too long");
                }
                // The unused high bits of the last byte must all equal the sign bit.
                let used = bits - shift; // bits that matter in this byte, 1..=7
                if used < 7 {
                    let sign_and_unused = (b & 0x7f) >> (used - 1);
                    let all = (1u8 << (8 - used)) - 1;
                    if sign_and_unused != 0 && sign_and_unused != all {
                        return self.err("integer too large");
                    }
                }
            }
            result |= low << shift;
            shift += 7;
            if b & 0x80 == 0 {
                if shift < 64 && b & 0x40 != 0 {
                    result |= -1i64 << shift;
                }
                return Ok(result);
            }
        }
        unreachable!()
    }

    fn u32(&mut self) -> Result<u32> {
        self.uleb(32).map(|v| v as u32)
    }

    fn name(&mut self) -> Result<String> {
        let len = self.u32()? as usize;
        if len > self.end - self.pos {
            return self.err(if self.end < self.bytes.len() {
                "unexpected end of section or function"
            } else {
                "length out of bounds"
            });
        }
        let bytes = self.take(len)?;
        match core::str::from_utf8(bytes) {
            Ok(s) => Ok(s.to_string()),
            Err(_) => self.err("invalid UTF-8 encoding"),
        }
    }

    fn valtype(&mut self) -> Result<ValType> {
        match self.peek()? {
            0x7b..=0x7f => Ok(match self.byte()? {
                0x7f => ValType::I32,
                0x7e => ValType::I64,
                0x7d => ValType::F32,
                0x7c => ValType::F64,
                _ => ValType::V128,
            }),
            b if is_ref_start(b) => self.reftype(),
            _ => self.err("malformed value type"),
        }
    }

    /// A reference type: `0x63 ht` (nullable), `0x64 ht`, or an abstract heap
    /// type's one-byte shorthand for its nullable reference (`0x70` funcref…).
    fn reftype(&mut self) -> Result<ValType> {
        match self.byte()? {
            0x63 => Ok(ValType::null_ref(self.heaptype()?)),
            0x64 => Ok(ValType::non_null(self.heaptype()?)),
            b => match abstract_heap(b) {
                Some(h) => Ok(ValType::null_ref(h)),
                None => self.err("malformed reference type"),
            },
        }
    }

    /// A heap type: an abstract one's byte, or a type index (a non-negative s33).
    fn heaptype(&mut self) -> Result<HeapType> {
        if let Some(h) = abstract_heap(self.peek()?) {
            self.pos += 1;
            return Ok(h);
        }
        let i = self.sleb(33)?;
        if i < 0 {
            return self.err("malformed heap type");
        }
        Ok(HeapType::Type(i as u32))
    }

    /// A garbage-collection instruction, after its 0xFB prefix.
    fn gc_instr(&mut self) -> Result<Instr> {
        use Instr::*;
        let sub = self.u32()?;
        let mut x = || self.u32();
        Ok(match sub {
            0 => StructNew(x()?),
            1 => StructNewDefault(x()?),
            2..=4 => {
                let t = x()?;
                let f = x()?;
                StructGet(t, f, [None, Some(true), Some(false)][sub as usize - 2])
            }
            5 => {
                let t = x()?;
                StructSet(t, x()?)
            }
            6 => ArrayNew(x()?),
            7 => ArrayNewDefault(x()?),
            8 => {
                let t = x()?;
                ArrayNewFixed(t, x()?)
            }
            9 => {
                let t = x()?;
                ArrayNewData(t, x()?)
            }
            10 => {
                let t = x()?;
                ArrayNewElem(t, x()?)
            }
            11..=13 => ArrayGet(x()?, [None, Some(true), Some(false)][sub as usize - 11]),
            14 => ArraySet(x()?),
            15 => ArrayLen,
            16 => ArrayFill(x()?),
            17 => {
                let t = x()?;
                ArrayCopy(t, x()?)
            }
            18 => {
                let t = x()?;
                ArrayInitData(t, x()?)
            }
            19 => {
                let t = x()?;
                ArrayInitElem(t, x()?)
            }
            20..=23 => {
                let r = RefType {
                    nullable: sub & 1 == 1,
                    heap: self.heaptype()?,
                };
                if sub < 22 {
                    RefTest(r)
                } else {
                    RefCast(r)
                }
            }
            24 | 25 => {
                let flags = self.byte()?;
                if flags > 3 {
                    return self.err("malformed cast flags");
                }
                let l = self.u32()?;
                let from = RefType {
                    nullable: flags & 1 != 0,
                    heap: self.heaptype()?,
                };
                let to = RefType {
                    nullable: flags & 2 != 0,
                    heap: self.heaptype()?,
                };
                if sub == 24 {
                    BrOnCast(l, from, to)
                } else {
                    BrOnCastFail(l, from, to)
                }
            }
            26 => AnyConvertExtern,
            27 => ExternConvertAny,
            28 => RefI31,
            29 => I31Get(true),
            30 => I31Get(false),
            _ => return self.err("illegal opcode"),
        })
    }

    fn peek(&self) -> Result<u8> {
        self.bytes
            .get(self.pos)
            .copied()
            .ok_or_else(|| DecodeError {
                message: self.eof_message().into(),
                offset: self.pos,
            })
    }

    fn limits(&mut self, memory: bool) -> Result<Limits> {
        // Flags: bit 0 a maximum follows, bit 1 a shared memory (threads, memories
        // only), bit 2 a 64-bit memory or table (memory64).
        let flags = self.byte()?;
        let allowed = if memory { 0x07 } else { 0x05 };
        if flags & !allowed != 0 {
            return self.err("integer too large");
        }
        let shared = flags & 2 != 0;
        let is64 = flags & 4 != 0;
        let num = |r: &mut Self| {
            if is64 {
                r.uleb(64)
            } else {
                r.u32().map(u64::from)
            }
        };
        let min = num(self)?;
        let max = if flags & 1 != 0 {
            Some(num(self)?)
        } else {
            None
        };
        Ok(Limits {
            min,
            max,
            is64,
            shared,
        })
    }

    fn table_type(&mut self) -> Result<TableType> {
        let elem = self.reftype()?;
        Ok(TableType {
            elem,
            limits: self.limits(false)?,
        })
    }

    /// A defined type: `sub final? supertypes` (0x50, 0x4f) or none, then a
    /// function (0x60), struct (0x5f) or array (0x5e) type.
    fn subtype(&mut self) -> Result<(FuncType, SubType)> {
        let b = self.peek()?;
        let (is_final, sup) = if b == 0x50 || b == 0x4f {
            self.pos += 1;
            let sups = self.vec(|r| r.u32())?;
            if sups.len() > 1 {
                return self.err("multiple supertypes");
            }
            (b == 0x4f, sups.first().copied())
        } else {
            (true, None)
        };
        let (ft, comp) = match self.byte()? {
            0x60 => {
                let params = self.vec(|r| r.valtype())?;
                let results = self.vec(|r| r.valtype())?;
                (FuncType { params, results }, CompType::Func)
            }
            0x5f => (
                FuncType::default(),
                CompType::Struct(self.vec(|r| r.field_type())?),
            ),
            0x5e => (FuncType::default(), CompType::Array(self.field_type()?)),
            _ => return self.err("integer representation too long"),
        };
        Ok((
            ft,
            SubType {
                is_final,
                sup,
                comp,
                group: (0, 0),
            },
        ))
    }

    fn field_type(&mut self) -> Result<FieldType> {
        let storage = match self.peek()? {
            0x78 => {
                self.pos += 1;
                Storage::I8
            }
            0x77 => {
                self.pos += 1;
                Storage::I16
            }
            _ => Storage::Val(self.valtype()?),
        };
        let mutable = match self.byte()? {
            0 => false,
            1 => true,
            _ => return self.err("malformed mutability"),
        };
        Ok(FieldType { storage, mutable })
    }

    /// A tag: an attribute byte (0, an exception) and its type index.
    fn tag_type(&mut self) -> Result<u32> {
        if self.byte()? != 0 {
            return self.err("malformed tag attribute");
        }
        self.u32()
    }

    fn global_type(&mut self) -> Result<GlobalType> {
        let ty = self.valtype()?;
        let mutable = match self.byte()? {
            0 => false,
            1 => true,
            _ => return self.err("malformed mutability"),
        };
        Ok(GlobalType { ty, mutable })
    }

    fn vec<T>(&mut self, mut item: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let n = self.u32()? as usize;
        // Each item takes at least one byte; refuse absurd counts before allocating.
        if n > self.end - self.pos {
            return self.err(self.eof_message());
        }
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(item(self)?);
        }
        Ok(v)
    }

    /// A block type: 0x40, a value type, or (multi-value) a type index as a signed 33-bit LEB.
    fn block_type(&mut self) -> Result<BlockType> {
        let b = *self.bytes.get(self.pos).ok_or_else(|| DecodeError {
            message: self.eof_message().into(),
            offset: self.pos,
        })?;
        match b {
            0x40 => {
                self.pos += 1;
                Ok(BlockType::Empty)
            }
            0x7b..=0x7f => Ok(BlockType::Value(self.valtype()?)),
            b if is_ref_start(b) => Ok(BlockType::Value(self.valtype()?)),
            _ => {
                let i = self.sleb(33)?;
                if i < 0 {
                    return self.err("malformed value type");
                }
                Ok(BlockType::Type(i as u32))
            }
        }
    }

    /// An element segment, in any of its eight encodings (flags 0 to 7: bit 0
    /// passive or declarative, bit 1 an explicit table or declarative, bit 2
    /// expressions instead of function indices).
    fn elem(&mut self) -> Result<Elem> {
        let flags = self.u32()?;
        if flags > 7 {
            return self.err("malformed elements segment kind");
        }
        let mode = if flags & 1 == 0 {
            let index = if flags & 2 != 0 { self.u32()? } else { 0 };
            SegMode::Active {
                index,
                offset: self.expr()?.0,
            }
        } else if flags & 2 != 0 {
            SegMode::Declarative
        } else {
            SegMode::Passive
        };
        let explicit_kind = flags & 3 != 0;
        if flags & 4 == 0 {
            if explicit_kind && self.byte()? != 0x00 {
                return self.err("malformed element kind");
            }
            let funcs = self.vec(|r| r.u32())?;
            Ok(Elem {
                ty: ValType::non_null(HeapType::Func),
                mode,
                init: funcs
                    .into_iter()
                    .map(|f| vec![Instr::RefFunc(f), Instr::End])
                    .collect(),
            })
        } else {
            let ty = if explicit_kind {
                self.reftype()?
            } else {
                ValType::FUNCREF
            };
            let init = self.vec(|r| Ok(r.expr()?.0))?;
            Ok(Elem { ty, mode, init })
        }
    }

    fn memarg(&mut self) -> Result<MemArg> {
        // Bit 6 of the flags says a memory index follows (multiple memories).
        // Flags 0..63 are an alignment; 64..127 an alignment and a memory index.
        let flags = self.u32()?;
        let align = flags & !0x40;
        if align >= 64 {
            return self.err("malformed memop flags");
        }
        let mem = if flags & 0x40 != 0 { self.u32()? } else { 0 };
        let offset = self.uleb(64)?;
        Ok(MemArg { align, offset, mem })
    }

    /// Reads instructions until the `end` that closes the expression (depth 0).
    /// Returns the instructions (the closing End included) and their byte offsets.
    fn expr(&mut self) -> Result<(Vec<Instr>, Vec<u32>)> {
        let mut out = Vec::new();
        let mut offsets = Vec::new();
        let mut depth = 0usize;
        loop {
            let at = self.pos as u32;
            let op = self.byte()?;
            let ins = match op {
                0x00 => Instr::Unreachable,
                0x01 => Instr::Nop,
                0x02 => {
                    depth += 1;
                    Instr::Block {
                        ty: self.block_type()?,
                        end: UNLINKED,
                    }
                }
                0x03 => {
                    depth += 1;
                    Instr::Loop {
                        ty: self.block_type()?,
                        end: UNLINKED,
                    }
                }
                0x1f => {
                    depth += 1;
                    let ty = self.block_type()?;
                    let catches = self.vec(|r| {
                        Ok(match r.byte()? {
                            0 => Catch::Catch(r.u32()?, r.u32()?),
                            1 => Catch::CatchRef(r.u32()?, r.u32()?),
                            2 => Catch::CatchAll(r.u32()?),
                            3 => Catch::CatchAllRef(r.u32()?),
                            _ => return r.err("malformed catch clause"),
                        })
                    })?;
                    Instr::TryTable {
                        ty,
                        catches: catches.into(),
                        end: UNLINKED,
                    }
                }
                0x08 => Instr::Throw(self.u32()?),
                0x0a => Instr::ThrowRef,
                0x04 => {
                    depth += 1;
                    Instr::If {
                        ty: self.block_type()?,
                        else_: UNLINKED,
                        end: UNLINKED,
                    }
                }
                0x05 => Instr::Else { end: UNLINKED },
                0x0b => Instr::End,
                0x0c => Instr::Br(self.u32()?),
                0x0d => Instr::BrIf(self.u32()?),
                0x0e => {
                    let labels = self.vec(|r| r.u32())?;
                    Instr::BrTable(labels.into_boxed_slice(), self.u32()?)
                }
                0x0f => Instr::Return,
                0x10 => Instr::Call(self.u32()?),
                0x11 => {
                    let t = self.u32()?;
                    Instr::CallIndirect(t, self.u32()?)
                }
                0x12 => Instr::ReturnCall(self.u32()?),
                0x14 => Instr::CallRef(self.u32()?),
                0x15 => Instr::ReturnCallRef(self.u32()?),
                0x13 => {
                    let t = self.u32()?;
                    Instr::ReturnCallIndirect(t, self.u32()?)
                }
                0x1a => Instr::Drop,
                0x1b => Instr::Select,
                0x1c => Instr::SelectT(self.vec(|r| r.valtype())?),
                0x25 => Instr::TableGet(self.u32()?),
                0x26 => Instr::TableSet(self.u32()?),
                0x20 => Instr::LocalGet(self.u32()?),
                0x21 => Instr::LocalSet(self.u32()?),
                0x22 => Instr::LocalTee(self.u32()?),
                0x23 => Instr::GlobalGet(self.u32()?),
                0x24 => Instr::GlobalSet(self.u32()?),
                0x28..=0x35 => Instr::Load(op, self.memarg()?),
                0x36..=0x3e => Instr::Store(op, self.memarg()?),
                0x3f => Instr::MemorySize(self.u32()?),
                0x40 => Instr::MemoryGrow(self.u32()?),
                0x41 => Instr::I32Const(self.sleb(32)? as i32),
                0x42 => Instr::I64Const(self.sleb(64)?),
                0x43 => Instr::F32Const(u32::from_le_bytes(self.take(4)?.try_into().unwrap())),
                0x44 => Instr::F64Const(u64::from_le_bytes(self.take(8)?.try_into().unwrap())),
                0x45..=0xc4 => {
                    debug_assert!(num_op(op).is_some() && mem_op(op).is_none());
                    Instr::Num(op)
                }
                0xd0 => Instr::RefNull(ValType::null_ref(self.heaptype()?)),
                0xd4 => Instr::RefAsNonNull,
                0xd3 => Instr::RefEq,
                0xfb => self.gc_instr()?,
                0xd5 => Instr::BrOnNull(self.u32()?),
                0xd6 => Instr::BrOnNonNull(self.u32()?),
                0xd1 => Instr::RefIsNull,
                0xd2 => Instr::RefFunc(self.u32()?),
                0xfc => match self.u32()? {
                    sub @ 0..=7 => Instr::TruncSat(sub as u8),
                    8 => {
                        let d = self.u32()?;
                        Instr::MemoryInit(d, self.u32()?)
                    }
                    9 => Instr::DataDrop(self.u32()?),
                    10 => {
                        let d = self.u32()?;
                        Instr::MemoryCopy(d, self.u32()?)
                    }
                    11 => Instr::MemoryFill(self.u32()?),
                    12 => {
                        let e = self.u32()?;
                        Instr::TableInit(self.u32()?, e)
                    }
                    13 => Instr::ElemDrop(self.u32()?),
                    14 => {
                        let d = self.u32()?;
                        Instr::TableCopy(d, self.u32()?)
                    }
                    15 => Instr::TableGrow(self.u32()?),
                    16 => Instr::TableSize(self.u32()?),
                    17 => Instr::TableFill(self.u32()?),
                    _ => {
                        return Err(DecodeError {
                            message: "illegal opcode".into(),
                            offset: at as usize,
                        })
                    }
                },
                0xfe => {
                    let sub = self.u32()?;
                    if sub == crate::atomic::FENCE as u32 {
                        if self.byte()? != 0 {
                            return self.err("malformed atomic.fence");
                        }
                        Instr::AtomicFence
                    } else {
                        let Some(o) = u8::try_from(sub).ok().and_then(crate::atomic::op) else {
                            return Err(DecodeError {
                                message: "illegal opcode".into(),
                                offset: at as usize,
                            });
                        };
                        Instr::Atomic(o.code, self.memarg()?)
                    }
                }
                0xfd => {
                    let sub = self.u32()?;
                    let Some(o) = crate::simd::simd_op(sub) else {
                        return Err(DecodeError {
                            message: "illegal opcode".into(),
                            offset: at as usize,
                        });
                    };
                    use crate::simd::Kind;
                    match o.kind {
                        Kind::Load(_) | Kind::Store => Instr::SimdMem(o.code, self.memarg()?),
                        Kind::LoadLane(_) | Kind::StoreLane(_) => {
                            let m = self.memarg()?;
                            Instr::SimdMemLane(o.code, m, self.byte()?)
                        }
                        Kind::Const => Instr::V128Const(self.take(16)?.try_into().unwrap()),
                        Kind::Shuffle => Instr::Shuffle(self.take(16)?.try_into().unwrap()),
                        Kind::Extract(..) | Kind::Replace(..) => {
                            Instr::SimdLane(o.code, self.byte()?)
                        }
                        _ => Instr::Simd(o.code),
                    }
                }
                _ => {
                    return Err(DecodeError {
                        message: "illegal opcode".into(),
                        offset: at as usize,
                    })
                }
            };
            let is_end = ins == Instr::End;
            out.push(ins);
            offsets.push(at);
            if is_end {
                if depth == 0 {
                    return Ok((out, offsets));
                }
                depth -= 1;
            }
        }
    }
}

/// Decodes a binary module.
pub fn decode(bytes: &[u8]) -> Result<Module> {
    let mut r = Reader {
        bytes,
        pos: 0,
        end: bytes.len(),
    };
    if r.take(4).map_err(|_| DecodeError {
        message: "unexpected end".into(),
        offset: 0,
    })? != b"\0asm"
    {
        return Err(DecodeError {
            message: "magic header not detected".into(),
            offset: 0,
        });
    }
    let version = r.take(4).map_err(|_| DecodeError {
        message: "unexpected end".into(),
        offset: 4,
    })?;
    if version != [1, 0, 0, 0] {
        return Err(DecodeError {
            message: "unknown binary version".into(),
            offset: 4,
        });
    }

    let mut m = Module::default();
    let mut func_types: Vec<u32> = Vec::new();
    let mut code_count: Option<usize> = None;
    let mut last_id = 0u8;

    while r.pos < bytes.len() {
        let id = r.byte()?;
        let size = r.u32()? as usize;
        if size > bytes.len() - r.pos {
            return r.err("length out of bounds");
        }
        let section_end = r.pos + size;
        r.end = section_end;
        if id != 0 {
            if id > 13 {
                return r.err("malformed section id");
            }
            // The tag section (13) sits between memories (5) and globals (6),
            // the data count section (12) between elements (9) and code (10).
            let rank = match id {
                13 => 11,
                12 => 19,
                x => x * 2,
            };
            if rank <= last_id {
                return r.err("unexpected content after last section");
            }
            last_id = rank;
        }
        match id {
            0 => {
                let name = r.name()?;
                m.customs.push((name, bytes[r.pos..section_end].to_vec()));
                r.pos = section_end;
            }
            1 => {
                // Each entry is a recursion group: `rec` (0x4e) and its types, or one type.
                let groups = r.vec(|r| {
                    if r.peek()? == 0x4e {
                        r.pos += 1;
                        r.vec(|r| r.subtype())
                    } else {
                        Ok(vec![r.subtype()?])
                    }
                })?;
                for g in groups {
                    let start = m.types.len() as u32;
                    let len = g.len() as u32;
                    for (ft, mut d) in g {
                        d.group = (start, len);
                        m.types.push(ft);
                        m.defs.push(d);
                    }
                }
            }
            2 => {
                m.imports = r.vec(|r| {
                    let module = r.name()?;
                    let name = r.name()?;
                    let desc = match r.byte()? {
                        0 => ImportDesc::Func(r.u32()?),
                        1 => ImportDesc::Table(r.table_type()?),
                        2 => ImportDesc::Memory(r.limits(true)?),
                        3 => ImportDesc::Global(r.global_type()?),
                        4 => ImportDesc::Tag(r.tag_type()?),
                        _ => return r.err("malformed import kind"),
                    };
                    Ok(Import { module, name, desc })
                })?
            }
            3 => func_types = r.vec(|r| r.u32())?,
            4 => {
                // A table, or (WebAssembly 3.0) 0x40 0x00, a table and its initial value.
                let tables = r.vec(|r| {
                    if r.peek()? == 0x40 {
                        r.pos += 1;
                        if r.byte()? != 0 {
                            return r.err("malformed table");
                        }
                        let t = r.table_type()?;
                        Ok((t, Some(r.expr()?.0)))
                    } else {
                        Ok((r.table_type()?, None))
                    }
                })?;
                (m.tables, m.table_inits) = tables.into_iter().unzip();
            }
            5 => m.memories = r.vec(|r| r.limits(true))?,
            13 => m.tags = r.vec(|r| r.tag_type())?,
            6 => {
                m.globals = r.vec(|r| {
                    let ty = r.global_type()?;
                    let (init, _) = r.expr()?;
                    Ok(Global { ty, init })
                })?
            }
            7 => {
                m.exports = r.vec(|r| {
                    let name = r.name()?;
                    let kind = match r.byte()? {
                        0 => ExternKind::Func,
                        1 => ExternKind::Table,
                        2 => ExternKind::Memory,
                        3 => ExternKind::Global,
                        4 => ExternKind::Tag,
                        _ => return r.err("malformed export kind"),
                    };
                    Ok(Export {
                        name,
                        kind,
                        index: r.u32()?,
                    })
                })?
            }
            8 => m.start = Some(r.u32()?),
            9 => m.elems = r.vec(|r| r.elem())?,
            12 => m.data_count = Some(r.u32()?),
            10 => {
                let bodies = r.vec(|r| {
                    let size = r.u32()? as usize;
                    if size > r.end - r.pos {
                        return r.err("unexpected end of section or function");
                    }
                    let body_end = r.pos + size;
                    let outer_end = r.end;
                    r.end = body_end;
                    let groups = r.vec(|r| Ok((r.u32()?, r.valtype()?)))?;
                    let total: u64 = groups.iter().map(|g| g.0 as u64).sum();
                    if total > u32::MAX as u64 {
                        return r.err("too many locals");
                    }
                    let mut locals = Vec::with_capacity(total.min(1 << 16) as usize);
                    for (n, t) in groups {
                        locals.extend(core::iter::repeat_n(t, n as usize));
                    }
                    let (mut body, _byte_offsets) = r.expr()?;
                    // Positions refer to source text; a binary has none unless glass.map adds them.
                    let offsets = vec![u32::MAX; body.len()];
                    if r.pos != body_end {
                        return r.err("section size mismatch");
                    }
                    r.end = outer_end;
                    link_blocks(&mut body).map_err(|e| DecodeError {
                        message: e.into(),
                        offset: r.pos,
                    })?;
                    Ok(Func {
                        type_idx: 0,
                        locals,
                        body,
                        offsets,
                        ..Default::default()
                    })
                })?;
                code_count = Some(bodies.len());
                m.funcs = bodies;
            }
            11 => {
                m.datas = r.vec(|r| {
                    let mode = match r.u32()? {
                        0 => SegMode::Active {
                            index: 0,
                            offset: r.expr()?.0,
                        },
                        1 => SegMode::Passive,
                        2 => {
                            let index = r.u32()?;
                            SegMode::Active {
                                index,
                                offset: r.expr()?.0,
                            }
                        }
                        _ => return r.err("malformed data segment kind"),
                    };
                    let len = r.u32()? as usize;
                    let bytes = r.take(len)?.to_vec();
                    Ok(Data { mode, bytes })
                })?
            }
            _ => unreachable!(),
        }
        if r.pos != section_end {
            return r.err("section size mismatch");
        }
        r.end = bytes.len();
    }

    if let Some(n) = m.data_count {
        if n as usize != m.datas.len() {
            return Err(DecodeError {
                message: "data count and data section have inconsistent lengths".into(),
                offset: bytes.len(),
            });
        }
    }
    if m.data_count.is_none()
        && m.funcs.iter().any(|f| {
            f.body.iter().any(|i| {
                matches!(
                    i,
                    Instr::MemoryInit(..)
                        | Instr::DataDrop(_)
                        | Instr::ArrayNewData(..)
                        | Instr::ArrayInitData(..)
                )
            })
        })
    {
        return Err(DecodeError {
            message: "data count section required".into(),
            offset: bytes.len(),
        });
    }
    if func_types.len() != code_count.unwrap_or(0) {
        return Err(DecodeError {
            message: "function and code section have inconsistent lengths".into(),
            offset: bytes.len(),
        });
    }
    for (f, t) in m.funcs.iter_mut().zip(func_types) {
        f.type_idx = t;
    }
    apply_debug_sections(&mut m);
    Ok(m)
}

/// Applies the optional debug custom sections. They are hints: a malformed one is
/// ignored, never an error, as the spec requires of custom sections.
fn apply_debug_sections(m: &mut Module) {
    let sections = m.customs.clone();
    for (name, data) in &sections {
        let mut r = Reader {
            bytes: data,
            pos: 0,
            end: data.len(),
        };
        let _ = match name.as_str() {
            "name" => apply_names(m, &mut r),
            "glass.map" => apply_map(m, &mut r),
            _ => Ok(()),
        };
    }
}

fn defined_func(m: &mut Module, index: u32) -> Option<&mut Func> {
    let imported = m.imported(ExternKind::Func) as u32;
    index
        .checked_sub(imported)
        .and_then(move |i| m.funcs.get_mut(i as usize))
}

/// The standard `name` section: function names (1) and local names (2).
fn apply_names(m: &mut Module, r: &mut Reader) -> Result<()> {
    while r.pos < r.end {
        let id = r.byte()?;
        let size = r.u32()? as usize;
        let end = r.pos + size;
        match id {
            1 => {
                for (idx, name) in r.vec(|r| Ok((r.u32()?, r.name()?)))? {
                    if let Some(f) = defined_func(m, idx) {
                        f.name = Some(name);
                    }
                }
            }
            2 => {
                for (idx, locals) in
                    r.vec(|r| Ok((r.u32()?, r.vec(|r| Ok((r.u32()?, r.name()?)))?)))?
                {
                    let params = m.func_type(idx).map(|t| t.params.len()).unwrap_or(0);
                    if let Some(f) = defined_func(m, idx) {
                        let n = params + f.locals.len();
                        f.local_names = vec![None; n];
                        for (li, name) in locals {
                            if let Some(slot) = f.local_names.get_mut(li as usize) {
                                *slot = Some(name);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        r.pos = end;
    }
    Ok(())
}

/// `glass.map`: for some functions, the source byte offset of each instruction
/// (stored plus one; zero means "no source position").
fn apply_map(m: &mut Module, r: &mut Reader) -> Result<()> {
    for (idx, offsets) in r.vec(|r| Ok((r.u32()?, r.vec(|r| r.u32())?)))? {
        if let Some(f) = defined_func(m, idx) {
            if offsets.len() == f.body.len() {
                f.offsets = offsets.into_iter().map(|o| o.wrapping_sub(1)).collect();
            }
        }
    }
    Ok(())
}

/// The abstract heap type a byte stands for (also the shorthand for its nullable reference).
fn abstract_heap(b: u8) -> Option<HeapType> {
    Some(match b {
        0x70 => HeapType::Func,
        0x73 => HeapType::NoFunc,
        0x6f => HeapType::Extern,
        0x72 => HeapType::NoExtern,
        0x69 => HeapType::Exn,
        0x74 => HeapType::NoExn,
        0x6e => HeapType::Any,
        0x6d => HeapType::Eq,
        0x6c => HeapType::I31,
        0x6b => HeapType::Struct,
        0x6a => HeapType::Array,
        0x71 => HeapType::None,
        _ => return None,
    })
}

/// Whether a byte starts a reference type.
fn is_ref_start(b: u8) -> bool {
    b == 0x63 || b == 0x64 || abstract_heap(b).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(sections: &[u8]) -> Vec<u8> {
        let mut v = b"\0asm\x01\0\0\0".to_vec();
        v.extend_from_slice(sections);
        v
    }

    #[test]
    fn decodes_a_function_that_adds() {
        // (func (param i32 i32) (result i32) local.get 0 local.get 1 i32.add) exported as "add"
        let bytes = module(&[
            1, 7, 1, 0x60, 2, 0x7f, 0x7f, 1, 0x7f, // type
            3, 2, 1, 0, // func
            7, 7, 1, 3, b'a', b'd', b'd', 0, 0, // export
            10, 9, 1, 7, 0, 0x20, 0, 0x20, 1, 0x6a, 0x0b, // code
        ]);
        let m = decode(&bytes).unwrap();
        assert_eq!(m.types[0].params, vec![ValType::I32, ValType::I32]);
        assert_eq!(
            m.funcs[0].body,
            vec![
                Instr::LocalGet(0),
                Instr::LocalGet(1),
                Instr::Num(0x6a),
                Instr::End
            ]
        );
        assert_eq!(m.exports[0].name, "add");
    }

    #[test]
    fn reports_spec_messages() {
        assert_eq!(
            decode(b"\0asx\x01\0\0\0").unwrap_err().message,
            "magic header not detected"
        );
        assert_eq!(
            decode(b"\0asm\x02\0\0\0").unwrap_err().message,
            "unknown binary version"
        );
        assert_eq!(
            decode(b"\0asm\x01\0").unwrap_err().message,
            "unexpected end"
        );
        // memory with min encoded in 6 LEB bytes
        assert_eq!(
            decode(&module(&[5, 8, 1, 0, 0x82, 0x80, 0x80, 0x80, 0x80, 0x00]))
                .unwrap_err()
                .message,
            "integer representation too long"
        );
        // memory min with high bits set in the 5th byte
        assert_eq!(
            decode(&module(&[5, 7, 1, 0, 0x82, 0x80, 0x80, 0x80, 0x10]))
                .unwrap_err()
                .message,
            "integer too large"
        );
        // a function section with no code section
        assert_eq!(
            decode(&module(&[1, 4, 1, 0x60, 0, 0, 3, 2, 1, 0]))
                .unwrap_err()
                .message,
            "function and code section have inconsistent lengths"
        );
    }

    #[test]
    fn signed_leb_rules() {
        let mut r = Reader {
            bytes: &[0x7f],
            pos: 0,
            end: 1,
        };
        assert_eq!(r.sleb(32).unwrap(), -1);
        let mut r = Reader {
            bytes: &[0xff, 0xff, 0xff, 0xff, 0x7f],
            pos: 0,
            end: 5,
        };
        assert_eq!(r.sleb(32).unwrap(), -1);
        let mut r = Reader {
            bytes: &[0xff, 0xff, 0xff, 0xff, 0x4f],
            pos: 0,
            end: 5,
        };
        assert_eq!(r.sleb(32).unwrap_err().message, "integer too large");
        let mut r = Reader {
            bytes: &[0x80, 0x80, 0x80, 0x80, 0x08],
            pos: 0,
            end: 5,
        };
        assert_eq!(r.sleb(32).unwrap_err().message, "integer too large");
    }
}
