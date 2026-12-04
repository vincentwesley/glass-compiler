//! Text format (WAT) to [`Module`]: names resolved, abbreviations expanded,
//! folded instructions flattened. Anything the text grammar rejects is a
//! `ParseError` ("malformed"); type errors are left to the validator ("invalid").

use std::collections::HashMap;

use super::lexer::{parse_sexps, Sexp, Tok};
use crate::float;
use crate::module::*;
use crate::opcodes::{mem_op_by_name, num_op_by_name};

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub offset: usize,
}

type Result<T> = std::result::Result<T, ParseError>;

fn fail<T>(message: impl Into<String>, at: &Sexp) -> Result<T> {
    Err(ParseError {
        message: message.into(),
        offset: at.offset(),
    })
}

/// Parses a whole text: either one `(module …)` or bare module fields.
pub fn parse_module_text(src: &str) -> Result<Module> {
    let sexps = parse_sexps(src).map_err(|e| ParseError {
        message: e.message,
        offset: e.offset,
    })?;
    if sexps.len() == 1 && sexps[0].is_form("module") {
        let items = sexps[0].list().unwrap();
        let mut rest = &items[1..];
        if rest.first().and_then(|s| s.id()).is_some() {
            rest = &rest[1..];
        }
        return parse_module_fields(rest);
    }
    parse_module_fields(&sexps)
}

// ---------------------------------------------------------------- numbers

fn digits_value(text: &str) -> Option<u64> {
    let (radix, digits) = match text.strip_prefix("0x") {
        Some(h) => (16, h),
        None => (10, text),
    };
    let ok = if radix == 16 {
        float::check_underscores(digits)
    } else {
        float::check_underscores_dec(digits)
    };
    if digits.is_empty() || !ok {
        return None;
    }
    let mut v: u64 = 0;
    for c in digits.chars().filter(|&c| c != '_') {
        let d = c.to_digit(radix)? as u64;
        v = v.checked_mul(radix as u64)?.checked_add(d)?;
    }
    Some(v)
}

/// An unsigned literal (no sign allowed).
pub fn parse_nat(text: &str) -> Option<u64> {
    if text.starts_with(['+', '-']) {
        return None;
    }
    digits_value(text)
}

/// An integer literal for an N-bit `const`: signed or unsigned interpretation accepted.
pub fn parse_int(text: &str, bits: u32) -> std::result::Result<u64, &'static str> {
    let (neg, body) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    if body.is_empty() || !body.as_bytes()[0].is_ascii_digit() {
        return Err("unknown operator");
    }
    let Some(v) = digits_value(body) else {
        // A well-formed literal that is simply too big is "out of range"; anything else is malformed.
        let (radix, digits) = match body.strip_prefix("0x") {
            Some(h) => (16, h),
            None => (10, body),
        };
        let underscores_ok = if radix == 16 {
            float::check_underscores(digits)
        } else {
            float::check_underscores_dec(digits)
        };
        let well_formed = !digits.is_empty()
            && underscores_ok
            && digits.chars().all(|c| c == '_' || c.is_digit(radix));
        return Err(if well_formed {
            "constant out of range"
        } else {
            "unknown operator"
        });
    };
    let mask = if bits == 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    };
    if neg {
        let min_mag = 1u64 << (bits - 1);
        if v > min_mag {
            return Err("constant out of range");
        }
        Ok(v.wrapping_neg() & mask)
    } else {
        if v > mask {
            return Err("constant out of range");
        }
        Ok(v)
    }
}

fn parse_float_lit(s: &Sexp, fmt: float::Format) -> Result<u64> {
    let Some(text) = s.atom() else {
        return fail("unexpected token", s);
    };
    let first = text.trim_start_matches(['+', '-']);
    let ok_start = first.starts_with(|c: char| c.is_ascii_digit())
        || first.starts_with("inf")
        || first.starts_with("nan");
    if !ok_start {
        return fail("unexpected token", s);
    }
    match float::parse(text, fmt) {
        Ok(b) => Ok(b),
        Err(float::FloatError::OutOfRange) => fail("constant out of range", s),
        Err(float::FloatError::Malformed) => fail("unknown operator", s),
    }
}

/// `offset=N`? `align=N`? before a memory instruction's other immediates;
/// returns the memarg (natural alignment by default) and how many items it used.
fn memarg_imm(imm: &[Sexp], natural_bytes: u32) -> Result<(MemArg, usize)> {
    let mut used = 0;
    let mut offset = 0u64;
    let mut align = None;
    if let Some(v) = imm
        .get(used)
        .and_then(|s| s.atom())
        .and_then(|a| a.strip_prefix("offset="))
    {
        // Up to 64 bits (memory64); the validator checks it fits a 32-bit memory.
        offset = match parse_nat(v) {
            Some(x) => x,
            None => return fail("unknown operator", &imm[used]),
        };
        used += 1;
    }
    if let Some(v) = imm
        .get(used)
        .and_then(|s| s.atom())
        .and_then(|a| a.strip_prefix("align="))
    {
        let a = match parse_nat(v) {
            Some(x) => x,
            None => return fail("unknown operator", &imm[used]),
        };
        if !a.is_power_of_two() {
            return fail("alignment", &imm[used]);
        }
        align = Some(a.trailing_zeros());
        used += 1;
    }
    let arg = MemArg {
        align: align.unwrap_or(natural_bytes.trailing_zeros()),
        offset,
        mem: 0,
    };
    Ok((arg, used))
}

/// `v128.const`'s immediates: a shape (`i8x16` … `f64x2`) and one literal per lane.
pub fn v128_const(imm: &[Sexp], at_s: &Sexp) -> Result<([u8; 16], usize)> {
    let Some(shape) = imm.first() else {
        return fail("unexpected token", at_s);
    };
    let Some((w, is_float)) = shape.atom().and_then(crate::simd::shape_width) else {
        return fail("unexpected token", shape);
    };
    let n = (128 / w) as usize;
    let mut bits = Vec::with_capacity(n);
    for k in 0..n {
        let Some(x) = imm.get(1 + k) else {
            return fail("wrong number of lane literals", at_s);
        };
        let Some(t) = x.atom() else {
            return fail("wrong number of lane literals", x);
        };
        let v = if is_float {
            let fmt = if w == 32 { float::F32 } else { float::F64 };
            match float::parse(t, fmt) {
                Ok(b) => b,
                Err(float::FloatError::OutOfRange) => return fail("constant out of range", x),
                Err(_) => return fail("unknown operator", x),
            }
        } else {
            match parse_int(t, w) {
                Ok(b) => b,
                Err(m) => return fail(m, x),
            }
        };
        bits.push(v);
    }
    Ok((crate::simd::build(w, |i| bits[i]), 1 + n))
}

// ---------------------------------------------------------------- names

#[derive(Default)]
struct Space {
    names: HashMap<String, u32>,
    count: u32,
}

impl Space {
    fn add(&mut self, name: Option<&str>, at: &Sexp, what: &str) -> Result<u32> {
        let idx = self.count;
        if let Some(n) = name {
            if self.names.insert(n.to_string(), idx).is_some() {
                return fail(format!("duplicate {what}"), at);
            }
        }
        self.count += 1;
        Ok(idx)
    }

    fn resolve(&self, s: &Sexp, what: &str) -> Result<u32> {
        match s {
            Sexp::Tok(Tok::Id(n), _) => match self.names.get(n) {
                Some(&i) => Ok(i),
                None => fail(format!("unknown {what}"), s),
            },
            Sexp::Tok(Tok::Atom(a), _) => match parse_nat(a) {
                Some(v) if v <= u32::MAX as u64 => Ok(v as u32),
                Some(_) => fail("constant out of range", s),
                None => fail("unexpected token", s),
            },
            _ => fail("unexpected token", s),
        }
    }
}

fn is_index(s: &Sexp) -> bool {
    match s {
        Sexp::Tok(Tok::Id(_), _) => true,
        Sexp::Tok(Tok::Atom(a), _) => a.starts_with(|c: char| c.is_ascii_digit()),
        _ => false,
    }
}

fn valtype(s: &Sexp, names: &Space) -> Result<ValType> {
    match s.atom() {
        Some("i32") => Ok(ValType::I32),
        Some("i64") => Ok(ValType::I64),
        Some("f32") => Ok(ValType::F32),
        Some("f64") => Ok(ValType::F64),
        Some("v128") => Ok(ValType::V128),
        _ => reftype(s, names),
    }
}

/// A reference type: `(ref null? heaptype)`, or a shorthand (`funcref`,
/// `externref`, `exnref`, `nullfuncref`…) for a nullable one.
fn reftype(s: &Sexp, names: &Space) -> Result<ValType> {
    if let Some(a) = s.atom() {
        let h = match a {
            "nullref" => Some(HeapType::None),
            "nullfuncref" => Some(HeapType::NoFunc),
            "nullexternref" => Some(HeapType::NoExtern),
            "nullexnref" => Some(HeapType::NoExn),
            _ => a.strip_suffix("ref").and_then(HeapType::from_name),
        };
        return match h {
            Some(h) => Ok(ValType::null_ref(h)),
            None => fail("unexpected token", s),
        };
    }
    if s.is_form("ref") {
        let l = &s.list().unwrap()[1..];
        let (nullable, l) = match l.first().and_then(|x| x.atom()) {
            Some("null") => (true, &l[1..]),
            _ => (false, l),
        };
        let [h] = l else {
            return fail("unexpected token", s);
        };
        let heap = heaptype(h, names)?;
        return Ok(ValType::Ref(RefType { nullable, heap }));
    }
    fail("unexpected token", s)
}

/// A heap type: an abstract one's name (`func`, `extern`…) or a type index.
/// A reference type written out, as a [`RefType`].
fn ref_of_type(s: &Sexp, names: &Space) -> Result<RefType> {
    match reftype(s, names)? {
        ValType::Ref(r) => Ok(r),
        _ => fail("unexpected token", s),
    }
}

fn heaptype(s: &Sexp, names: &Space) -> Result<HeapType> {
    if let Some(h) = s.atom().and_then(HeapType::from_name) {
        return Ok(h);
    }
    Ok(HeapType::Type(names.resolve(s, "type")?))
}

fn string_of(s: &Sexp) -> Result<String> {
    match s.string() {
        Some(b) => match std::str::from_utf8(b) {
            Ok(t) => Ok(t.to_string()),
            Err(_) => fail("malformed UTF-8 encoding", s),
        },
        None => fail("unexpected token", s),
    }
}

// ---------------------------------------------------------------- module

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Func,
    Table,
    Memory,
    Global,
    Tag,
}

struct Ctx {
    types: Vec<FuncType>,
    /// The explicit types' structure (implicit function types come after them).
    defs: Vec<SubType>,
    /// Each explicit struct type's field names.
    fields: Vec<Space>,
    type_names: Space,
    funcs: Space,
    tables: Space,
    memories: Space,
    globals: Space,
    tags: Space,
    elems: Space,
    datas: Space,
}

/// A function's parsed `typeuse`: optional `(type x)`, then params (with names) and results.
struct TypeUse {
    index: Option<u32>,
    params: Vec<(Option<String>, ValType)>,
    results: Vec<ValType>,
    /// whether any (param)/(result) appeared inline
    inline: bool,
}

/// Reads `(type x)? (param …)* (result …)*` from the front of `items`; returns how many items it used.
fn parse_typeuse(items: &[Sexp], ctx: &Ctx, allow_names: bool) -> Result<(TypeUse, usize)> {
    let mut i = 0;
    let mut tu = TypeUse {
        index: None,
        params: Vec::new(),
        results: Vec::new(),
        inline: false,
    };
    if let Some(s) = items.first().filter(|s| s.is_form("type")) {
        let l = s.list().unwrap();
        if l.len() != 2 {
            return fail("unexpected token", s);
        }
        tu.index = Some(ctx.type_names.resolve(&l[1], "type")?);
        i = 1;
    }
    while let Some(s) = items.get(i).filter(|s| s.is_form("param")) {
        let l = &s.list().unwrap()[1..];
        if let Some(name) = l.first().and_then(|x| x.id()) {
            if !allow_names {
                return fail("unexpected token", s);
            }
            if l.len() != 2 {
                return fail("unexpected token", s);
            }
            tu.params
                .push((Some(name.to_string()), valtype(&l[1], &ctx.type_names)?));
        } else {
            for t in l {
                tu.params.push((None, valtype(t, &ctx.type_names)?));
            }
        }
        tu.inline = true;
        i += 1;
    }
    while let Some(s) = items.get(i).filter(|s| s.is_form("result")) {
        for t in &s.list().unwrap()[1..] {
            tu.results.push(valtype(t, &ctx.type_names)?);
        }
        tu.inline = true;
        i += 1;
    }
    Ok((tu, i))
}

/// A type definition: `(sub final? $super? comptype)` or a comptype, which is
/// `(func …)`, `(struct (field …)*)` or `(array fieldtype)`. Also returns the
/// struct's field names.
fn type_def(def: &Sexp, ctx: &Ctx) -> Result<(FuncType, SubType, Space)> {
    let (is_final, sup, comp) = if def.is_form("sub") {
        let mut l = &def.list().unwrap()[1..];
        let is_final = l.first().and_then(|x| x.atom()) == Some("final");
        if is_final {
            l = &l[1..];
        }
        let Some((comp, sups)) = l.split_last() else {
            return fail("unexpected token", def);
        };
        if sups.len() > 1 {
            return fail("multiple supertypes", def);
        }
        let sup = match sups.first() {
            Some(s) => Some(ctx.type_names.resolve(s, "type")?),
            None => None,
        };
        (is_final, sup, comp)
    } else {
        (true, None, def)
    };
    let mut names = Space::default();
    let body = comp.list().map(|l| &l[1..]).unwrap_or(&[]);
    let (ft, comp) = match comp.head() {
        Some("func") => {
            let (tu, used) = parse_typeuse(body, ctx, true)?;
            if used != body.len() || tu.index.is_some() {
                return fail("unexpected token", comp);
            }
            let ft = FuncType {
                params: tu.params.iter().map(|p| p.1).collect(),
                results: tu.results,
            };
            (ft, CompType::Func)
        }
        Some("struct") => {
            let mut fs = Vec::new();
            for field in body {
                if !field.is_form("field") {
                    return fail("unexpected token", field);
                }
                let l = &field.list().unwrap()[1..];
                if let Some(id) = l.first().and_then(|x| x.id()) {
                    let [_, t] = l else {
                        return fail("unexpected token", field);
                    };
                    names.add(Some(id), field, "field")?;
                    fs.push(field_type(t, ctx)?);
                } else {
                    for t in l {
                        names.add(None, field, "field")?;
                        fs.push(field_type(t, ctx)?);
                    }
                }
            }
            (FuncType::default(), CompType::Struct(fs))
        }
        Some("array") => {
            let [t] = body else {
                return fail("unexpected token", comp);
            };
            (FuncType::default(), CompType::Array(field_type(t, ctx)?))
        }
        _ => return fail("unexpected token", comp),
    };
    let d = SubType {
        is_final,
        sup,
        comp,
        group: (0, 0),
    };
    Ok((ft, d, names))
}

/// `(mut storagetype)` or `storagetype`: `i8`, `i16` or a value type.
fn field_type(s: &Sexp, ctx: &Ctx) -> Result<FieldType> {
    let (mutable, st) = if s.is_form("mut") {
        match &s.list().unwrap()[1..] {
            [t] => (true, t),
            _ => return fail("unexpected token", s),
        }
    } else {
        (false, s)
    };
    let storage = match st.atom() {
        Some("i8") => Storage::I8,
        Some("i16") => Storage::I16,
        _ => Storage::Val(valtype(st, &ctx.type_names)?),
    };
    Ok(FieldType { storage, mutable })
}

/// Turns a typeuse into a type index, appending an implicit type when needed.
fn resolve_typeuse(
    tu: &TypeUse,
    types: &mut Vec<FuncType>,
    defs: &[SubType],
    at: &Sexp,
) -> Result<u32> {
    // An implicit type matches only a plain function type: final, with no
    // supertype, alone in its recursion group.
    let plain = |i: usize| {
        defs.get(i).is_none_or(|d| {
            d.is_final && d.sup.is_none() && d.group.1 == 1 && d.comp == CompType::Func
        })
    };
    let inline = FuncType {
        params: tu.params.iter().map(|p| p.1).collect(),
        results: tu.results.clone(),
    };
    match tu.index {
        Some(idx) => {
            if tu.inline {
                match types.get(idx as usize) {
                    Some(t)
                        if *t == inline
                            && defs
                                .get(idx as usize)
                                .is_none_or(|d| d.comp == CompType::Func) => {}
                    Some(_) => return fail("inline function type", at),
                    None => return fail("unknown type", at),
                }
            }
            Ok(idx)
        }
        None => {
            if let Some(pos) = (0..types.len()).position(|i| types[i] == inline && plain(i)) {
                Ok(pos as u32)
            } else {
                types.push(inline);
                Ok(types.len() as u32 - 1)
            }
        }
    }
}

/// Splits off leading `(export "…")` forms and an optional `(import "m" "n")`.
/// Inline `(export …)` names, an inline `(import "m" "n")`, and the items after them.
type Inline<'a> = (Vec<String>, Option<(String, String)>, &'a [Sexp]);

fn inline_exports_imports(items: &[Sexp]) -> Result<Inline<'_>> {
    let mut i = 0;
    let mut exports = Vec::new();
    let mut import = None;
    loop {
        match items.get(i) {
            Some(s) if s.is_form("export") => {
                let l = s.list().unwrap();
                if l.len() != 2 {
                    return fail("unexpected token", s);
                }
                exports.push(string_of(&l[1])?);
                i += 1;
            }
            Some(s) if s.is_form("import") && import.is_none() => {
                let l = s.list().unwrap();
                if l.len() != 3 {
                    return fail("unexpected token", s);
                }
                import = Some((string_of(&l[1])?, string_of(&l[2])?));
                i += 1;
            }
            _ => break,
        }
    }
    Ok((exports, import, &items[i..]))
}

/// An optional address type before a memory's or table's limits: `i64` makes it 64-bit.
fn addr_type(items: &[Sexp]) -> (bool, &[Sexp]) {
    match items.first().and_then(|s| s.atom()) {
        Some("i64") => (true, &items[1..]),
        Some("i32") => (false, &items[1..]),
        _ => (false, items),
    }
}

fn limits(items: &[Sexp], at: &Sexp) -> Result<Limits> {
    let (is64, items) = addr_type(items);
    // A trailing `shared` (threads); the validator allows it only on memories.
    let (shared, items) = match items.split_last() {
        Some((last, rest)) if last.atom() == Some("shared") => (true, rest),
        _ => (false, items),
    };
    let nat = |s: &Sexp| -> Result<u64> {
        match s.atom().and_then(parse_nat) {
            // Any u64: the validator rejects sizes too large for the type.
            Some(v) => Ok(v),
            None => fail("unexpected token", s),
        }
    };
    match items {
        [min] => Ok(Limits {
            min: nat(min)?,
            max: None,
            is64,
            shared,
        }),
        [min, max] => Ok(Limits {
            min: nat(min)?,
            max: Some(nat(max)?),
            is64,
            shared,
        }),
        _ => fail("unexpected token", at),
    }
}

fn global_type(s: &Sexp, names: &Space) -> Result<GlobalType> {
    if s.is_form("mut") {
        let l = s.list().unwrap();
        if l.len() != 2 {
            return fail("unexpected token", s);
        }
        Ok(GlobalType {
            ty: valtype(&l[1], names)?,
            mutable: true,
        })
    } else {
        Ok(GlobalType {
            ty: valtype(s, names)?,
            mutable: false,
        })
    }
}

fn field_id(items: &[Sexp]) -> (Option<&str>, &[Sexp]) {
    match items.first().and_then(|s| s.id()) {
        Some(id) => (Some(id), &items[1..]),
        None => (None, items),
    }
}

pub fn parse_module_fields(fields: &[Sexp]) -> Result<Module> {
    let mut ctx = Ctx {
        types: Vec::new(),
        defs: Vec::new(),
        fields: Vec::new(),
        type_names: Space::default(),
        funcs: Space::default(),
        tables: Space::default(),
        memories: Space::default(),
        globals: Space::default(),
        tags: Space::default(),
        elems: Space::default(),
        datas: Space::default(),
    };

    // Pass 0: the explicit types' names, so a type can refer to itself (or,
    // in a reference type, to any type by name).
    for f in fields {
        let group: &[Sexp] = match f.head() {
            Some("type") => core::slice::from_ref(f),
            Some("rec") => &f.list().unwrap()[1..],
            _ => continue,
        };
        for t in group {
            if !t.is_form("type") {
                return fail("unexpected token", t);
            }
            let (id, _) = field_id(&t.list().unwrap()[1..]);
            ctx.type_names.add(id, t, "type")?;
        }
    }

    // Pass 1: explicit types, and every index space's names, in order.
    let mut defined = [false; 5]; // a non-import definition of each kind seen
    for f in fields {
        let Some(head) = f.head() else {
            return fail("unexpected token", f);
        };
        let items = &f.list().unwrap()[1..];
        let (id, rest) = field_id(items);
        let mut note = |kind: Kind, is_import: bool, ctx: &mut Ctx| -> Result<()> {
            let k = kind as usize;
            if is_import && defined.iter().any(|&d| d) {
                return fail(
                    format!(
                        "import after {}",
                        ["function", "table", "memory", "global", "tag"]
                            [defined.iter().position(|&d| d).unwrap()]
                    ),
                    f,
                );
            }
            if !is_import {
                defined[k] = true;
            }
            let (space, what) = match kind {
                Kind::Func => (&mut ctx.funcs, "function"),
                Kind::Table => (&mut ctx.tables, "table"),
                Kind::Memory => (&mut ctx.memories, "memory"),
                Kind::Global => (&mut ctx.globals, "global"),
                Kind::Tag => (&mut ctx.tags, "tag"),
            };
            space.add(id, f, what).map(|_| ())
        };
        match head {
            "type" | "rec" => {
                let group: &[Sexp] = if head == "rec" {
                    items
                } else {
                    core::slice::from_ref(f)
                };
                let start = ctx.types.len() as u32;
                for t in group {
                    let (_, rest) = field_id(&t.list().unwrap()[1..]);
                    let [def] = rest else {
                        return fail("unexpected token", t);
                    };
                    let (ft, mut d, names) = type_def(def, &ctx)?;
                    d.group = (start, group.len() as u32);
                    ctx.types.push(ft);
                    ctx.defs.push(d);
                    ctx.fields.push(names);
                }
            }
            "import" => {
                let [_, _, desc] = items else {
                    return fail("unexpected token", f);
                };
                let kind = match desc.head() {
                    Some("func") => Kind::Func,
                    Some("table") => Kind::Table,
                    Some("memory") => Kind::Memory,
                    Some("global") => Kind::Global,
                    Some("tag") => Kind::Tag,
                    _ => return fail("unexpected token", desc),
                };
                let (did, _) = field_id(&desc.list().unwrap()[1..]);
                let k = kind as usize;
                if defined.iter().any(|&d| d) {
                    return fail(
                        format!(
                            "import after {}",
                            ["function", "table", "memory", "global", "tag"]
                                [defined.iter().position(|&d| d).unwrap()]
                        ),
                        f,
                    );
                }
                let _ = k;
                let (space, what) = match kind {
                    Kind::Func => (&mut ctx.funcs, "function"),
                    Kind::Table => (&mut ctx.tables, "table"),
                    Kind::Memory => (&mut ctx.memories, "memory"),
                    Kind::Global => (&mut ctx.globals, "global"),
                    Kind::Tag => (&mut ctx.tags, "tag"),
                };
                space.add(did, desc, what)?;
            }
            "func" | "table" | "memory" | "global" | "tag" => {
                let kind = match head {
                    "func" => Kind::Func,
                    "table" => Kind::Table,
                    "memory" => Kind::Memory,
                    "tag" => Kind::Tag,
                    _ => Kind::Global,
                };
                let (_, import, _) = inline_exports_imports(rest)?;
                note(kind, import.is_some(), &mut ctx)?;
            }
            "elem" => {
                ctx.elems.add(id, f, "elem segment")?;
            }
            "data" => {
                ctx.datas.add(id, f, "data segment")?;
            }
            "export" | "start" => {}
            _ => return fail("unexpected token", f),
        }
    }

    // Pass 2: build the module in text order.
    let mut m = Module::default();
    let mut func_imports_done = 0u32;
    let _ = &mut func_imports_done;
    for f in fields {
        let head = f.head().unwrap();
        let items = &f.list().unwrap()[1..];
        let (id, rest) = field_id(items);
        match head {
            "type" | "rec" => {}
            "import" => {
                let module = string_of(&items[0])?;
                let name = string_of(&items[1])?;
                let desc_s = &items[2];
                let (_, d) = field_id(&desc_s.list().unwrap()[1..]);
                let desc = import_desc(desc_s.head().unwrap(), d, desc_s, &mut ctx)?;
                m.imports.push(Import { module, name, desc });
            }
            "func" => {
                let (exports, import, rest) = inline_exports_imports(rest)?;
                let index = ctx
                    .funcs
                    .names
                    .get(id.unwrap_or(""))
                    .copied()
                    .filter(|_| id.is_some());
                let my_index = index.unwrap_or_else(|| m.func_count() as u32);
                for e in exports {
                    m.exports.push(Export {
                        name: e,
                        kind: ExternKind::Func,
                        index: my_index,
                    });
                }
                if let Some((module, name)) = import {
                    let (tu, used) = parse_typeuse(rest, &ctx, true)?;
                    if used != rest.len() {
                        return fail("unexpected token", &rest[used]);
                    }
                    let t = resolve_typeuse(&tu, &mut ctx.types, &ctx.defs, f)?;
                    m.imports.push(Import {
                        module,
                        name,
                        desc: ImportDesc::Func(t),
                    });
                } else {
                    let func = parse_func(rest, id, f, &mut ctx)?;
                    m.funcs.push(func);
                }
            }
            "table" => {
                let (exports, import, rest) = inline_exports_imports(rest)?;
                let my_index = m.table_count() as u32;
                for e in exports {
                    m.exports.push(Export {
                        name: e,
                        kind: ExternKind::Table,
                        index: my_index,
                    });
                }
                if let Some((module, name)) = import {
                    let (t, extra) = table_type(rest, f, &ctx.type_names)?;
                    if let Some(x) = extra.first() {
                        return fail("unexpected token", x);
                    }
                    m.imports.push(Import {
                        module,
                        name,
                        desc: ImportDesc::Table(t),
                    });
                } else if addr_type(rest).1.len() == 2 && addr_type(rest).1[1].is_form("elem") {
                    // (table [i64] reftype (elem …)): a table exactly as big as its active segment.
                    let (is64, rest) = addr_type(rest);
                    let ty = reftype(&rest[0], &ctx.type_names)?;
                    let items = &rest[1].list().unwrap()[1..];
                    let init = elem_items(items, ty, &mut ctx)?;
                    let n = init.len() as u64;
                    m.tables.push(TableType {
                        elem: ty,
                        limits: Limits {
                            min: n,
                            max: Some(n),
                            is64,
                            shared: false,
                        },
                    });
                    m.table_inits.push(None);
                    m.elems.push(Elem {
                        ty,
                        mode: SegMode::Active {
                            index: my_index,
                            offset: vec![
                                if is64 {
                                    Instr::I64Const(0)
                                } else {
                                    Instr::I32Const(0)
                                },
                                Instr::End,
                            ],
                        },
                        init,
                    });
                } else {
                    // A table, and its initial value if one follows the type.
                    let (t, init) = table_type(rest, f, &ctx.type_names)?;
                    m.tables.push(t);
                    m.table_inits.push(if init.is_empty() {
                        None
                    } else {
                        Some(const_expr(init, &mut ctx, f)?)
                    });
                }
            }
            "memory" => {
                let (exports, import, rest) = inline_exports_imports(rest)?;
                let my_index = m.memory_count() as u32;
                for e in exports {
                    m.exports.push(Export {
                        name: e,
                        kind: ExternKind::Memory,
                        index: my_index,
                    });
                }
                if let Some((module, name)) = import {
                    m.imports.push(Import {
                        module,
                        name,
                        desc: ImportDesc::Memory(limits(rest, f)?),
                    });
                } else if addr_type(rest).1.len() == 1 && addr_type(rest).1[0].is_form("data") {
                    let (is64, rest) = addr_type(rest);
                    let mut bytes = Vec::new();
                    for s in &rest[0].list().unwrap()[1..] {
                        match s.string() {
                            Some(b) => bytes.extend_from_slice(b),
                            None => return fail("unexpected token", s),
                        }
                    }
                    let pages = (bytes.len() as u64).div_ceil(65536);
                    m.memories.push(Limits {
                        min: pages,
                        max: Some(pages),
                        is64,
                        shared: false,
                    });
                    m.datas.push(Data {
                        mode: SegMode::Active {
                            index: my_index,
                            offset: vec![
                                if is64 {
                                    Instr::I64Const(0)
                                } else {
                                    Instr::I32Const(0)
                                },
                                Instr::End,
                            ],
                        },
                        bytes,
                    });
                } else {
                    m.memories.push(limits(rest, f)?);
                }
            }
            "global" => {
                let (exports, import, rest) = inline_exports_imports(rest)?;
                let my_index = m.global_count() as u32;
                for e in exports {
                    m.exports.push(Export {
                        name: e,
                        kind: ExternKind::Global,
                        index: my_index,
                    });
                }
                let Some(ty_s) = rest.first() else {
                    return fail("unexpected token", f);
                };
                let ty = global_type(ty_s, &ctx.type_names)?;
                if let Some((module, name)) = import {
                    if rest.len() != 1 {
                        return fail("unexpected token", &rest[1]);
                    }
                    m.imports.push(Import {
                        module,
                        name,
                        desc: ImportDesc::Global(ty),
                    });
                } else {
                    let init = const_expr(&rest[1..], &mut ctx, f)?;
                    m.globals.push(Global { ty, init });
                }
            }
            "tag" => {
                let (exports, import, rest) = inline_exports_imports(rest)?;
                let my_index = m.tag_count() as u32;
                for e in exports {
                    m.exports.push(Export {
                        name: e,
                        kind: ExternKind::Tag,
                        index: my_index,
                    });
                }
                let t = tag_type(rest, f, &mut ctx)?;
                match import {
                    Some((module, name)) => m.imports.push(Import {
                        module,
                        name,
                        desc: ImportDesc::Tag(t),
                    }),
                    None => m.tags.push(t),
                }
            }
            "export" => {
                let [name, desc] = items else {
                    return fail("unexpected token", f);
                };
                let name = string_of(name)?;
                let Some(dl) = desc.list().filter(|l| l.len() == 2) else {
                    return fail("unexpected token", desc);
                };
                let (kind, index) = match desc.head() {
                    Some("func") => (ExternKind::Func, ctx.funcs.resolve(&dl[1], "function")?),
                    Some("table") => (ExternKind::Table, ctx.tables.resolve(&dl[1], "table")?),
                    Some("memory") => (ExternKind::Memory, ctx.memories.resolve(&dl[1], "memory")?),
                    Some("global") => (ExternKind::Global, ctx.globals.resolve(&dl[1], "global")?),
                    Some("tag") => (ExternKind::Tag, ctx.tags.resolve(&dl[1], "tag")?),
                    _ => return fail("unexpected token", desc),
                };
                m.exports.push(Export { name, kind, index });
            }
            "start" => {
                let [x] = items else {
                    return fail("unexpected token", f);
                };
                if m.start.is_some() {
                    return fail("multiple start sections", f);
                }
                m.start = Some(ctx.funcs.resolve(x, "function")?);
            }
            "elem" => {
                // (elem $id? declare? (table x)? (offset …)? elemlist), and 1.0's (elem x? (offset) f*).
                let mut r = rest;
                let mut declare = false;
                if r.first().and_then(|x| x.atom()) == Some("declare") {
                    declare = true;
                    r = &r[1..];
                }
                let mut table = None;
                if let Some(x) = r.first().filter(|x| x.is_form("table")) {
                    let l = x.list().unwrap();
                    if l.len() != 2 {
                        return fail("unexpected token", x);
                    }
                    table = Some(ctx.tables.resolve(&l[1], "table")?);
                    r = &r[1..];
                } else if let Some(x) = r.first().filter(|x| is_index(x)) {
                    table = Some(ctx.tables.resolve(x, "table")?);
                    r = &r[1..];
                }
                let mut offset = None;
                if let Some(x) = r
                    .first()
                    .filter(|x| x.list().is_some() && !x.is_form("item") && !x.is_form("ref"))
                {
                    offset = Some(offset_expr(x, &mut ctx)?);
                    r = &r[1..];
                }
                // A list of function indices is a segment of `(ref func)` (3.0).
                let func = ValType::non_null(HeapType::Func);
                let is_reftype =
                    |x: &Sexp| x.is_form("ref") || x.atom().is_some_and(|a| a.ends_with("ref"));
                let (ty, init) = match r.first() {
                    Some(x) if x.atom() == Some("func") => {
                        (func, elem_items(&r[1..], func, &mut ctx)?)
                    }
                    Some(x) if is_reftype(x) => {
                        let ty = reftype(x, &ctx.type_names)?;
                        (ty, elem_items(&r[1..], ty, &mut ctx)?)
                    }
                    // 1.0: plain function indices
                    _ => (func, elem_items(r, func, &mut ctx)?),
                };
                let mode = match (declare, offset) {
                    (true, None) => SegMode::Declarative,
                    (false, Some(offset)) => SegMode::Active {
                        index: table.unwrap_or(0),
                        offset,
                    },
                    (false, None) if table.is_none() => SegMode::Passive,
                    _ => return fail("unexpected token", f),
                };
                m.elems.push(Elem { ty, mode, init });
            }
            "data" => {
                // (data $id? (memory x)? (offset …)? string*): passive when there is no offset.
                let mut r = rest;
                let mut memory = None;
                if let Some(x) = r.first().filter(|x| x.is_form("memory")) {
                    let l = x.list().unwrap();
                    if l.len() != 2 {
                        return fail("unexpected token", x);
                    }
                    memory = Some(ctx.memories.resolve(&l[1], "memory")?);
                    r = &r[1..];
                } else if let Some(x) = r.first().filter(|x| is_index(x)) {
                    memory = Some(ctx.memories.resolve(x, "memory")?);
                    r = &r[1..];
                }
                let mut offset = None;
                if let Some(x) = r.first().filter(|x| x.list().is_some()) {
                    offset = Some(offset_expr(x, &mut ctx)?);
                    r = &r[1..];
                }
                let mut bytes = Vec::new();
                for x in r {
                    match x.string() {
                        Some(b) => bytes.extend_from_slice(b),
                        None => return fail("unexpected token", x),
                    }
                }
                let mode = match offset {
                    Some(offset) => SegMode::Active {
                        index: memory.unwrap_or(0),
                        offset,
                    },
                    None if memory.is_none() => SegMode::Passive,
                    None => return fail("unexpected token", f),
                };
                m.datas.push(Data { mode, bytes });
            }
            _ => unreachable!(),
        }
    }
    m.types = ctx.types;
    m.defs = ctx.defs;
    Ok(m)
}

/// `i64? limits reftype`, then (for a defined table) an initial value: returns
/// the table type and the items after the reference type.
fn table_type<'s>(items: &'s [Sexp], at: &Sexp, names: &Space) -> Result<(TableType, &'s [Sexp])> {
    let is_ref = |s: &Sexp| s.is_form("ref") || s.atom().is_some_and(|a| a.ends_with("ref"));
    match items.iter().position(is_ref) {
        Some(k) => Ok((
            TableType {
                elem: reftype(&items[k], names)?,
                limits: limits(&items[..k], at)?,
            },
            &items[k + 1..],
        )),
        None => fail("unexpected token", at),
    }
}

/// An element list's items: function indices (each becomes `ref.func f`), or
/// expressions, each `(item instr*)` or one folded instruction.
fn elem_items(items: &[Sexp], ty: ValType, ctx: &mut Ctx) -> Result<Vec<Vec<Instr>>> {
    let mut out = Vec::new();
    for x in items {
        if x.list().is_none() {
            if ty.ref_type().map(|r| r.heap.top()) != Some(HeapType::Func) {
                return fail("unexpected token", x);
            }
            out.push(vec![
                Instr::RefFunc(ctx.funcs.resolve(x, "function")?),
                Instr::End,
            ]);
        } else if x.is_form("item") {
            out.push(const_expr(&x.list().unwrap()[1..], ctx, x)?);
        } else {
            out.push(const_expr(core::slice::from_ref(x), ctx, x)?);
        }
    }
    Ok(out)
}

fn import_desc(kind: &str, items: &[Sexp], at: &Sexp, ctx: &mut Ctx) -> Result<ImportDesc> {
    Ok(match kind {
        "func" => {
            let (tu, used) = parse_typeuse(items, ctx, true)?;
            if used != items.len() {
                return fail("unexpected token", &items[used]);
            }
            ImportDesc::Func(resolve_typeuse(&tu, &mut ctx.types, &ctx.defs, at)?)
        }
        "table" => match table_type(items, at, &ctx.type_names)? {
            (t, []) => ImportDesc::Table(t),
            (_, rest) => return fail("unexpected token", &rest[0]),
        },
        "memory" => ImportDesc::Memory(limits(items, at)?),
        "global" => {
            let [t] = items else {
                return fail("unexpected token", at);
            };
            ImportDesc::Global(global_type(t, &ctx.type_names)?)
        }
        "tag" => ImportDesc::Tag(tag_type(items, at, ctx)?),
        _ => return fail("unexpected token", at),
    })
}

/// A tag's type: a typeuse with no results (checked by the validator).
fn tag_type(items: &[Sexp], at: &Sexp, ctx: &mut Ctx) -> Result<u32> {
    let (tu, used) = parse_typeuse(items, ctx, true)?;
    if used != items.len() {
        return fail("unexpected token", &items[used]);
    }
    resolve_typeuse(&tu, &mut ctx.types, &ctx.defs, at)
}

/// `(offset instr*)` or a single folded instruction.
fn offset_expr(s: &Sexp, ctx: &mut Ctx) -> Result<Vec<Instr>> {
    if s.is_form("offset") {
        const_expr(&s.list().unwrap()[1..], ctx, s)
    } else if s.list().is_some() {
        const_expr(std::slice::from_ref(s), ctx, s)
    } else {
        fail("unexpected token", s)
    }
}

fn const_expr(items: &[Sexp], ctx: &mut Ctx, _at: &Sexp) -> Result<Vec<Instr>> {
    let mut b = Body::new(ctx, Space::default());
    b.instrs(items)?;
    let mut out = b.out;
    out.push(Instr::End);
    Ok(out)
}

fn parse_func(items: &[Sexp], name: Option<&str>, at: &Sexp, ctx: &mut Ctx) -> Result<Func> {
    let (tu, used) = parse_typeuse(items, ctx, true)?;
    let type_idx = resolve_typeuse(&tu, &mut ctx.types, &ctx.defs, at)?;
    let mut locals_space = Space::default();
    let mut local_names = Vec::new();
    // Parameters come from the inline list, or from the referenced type when there is none.
    let param_count = if tu.inline || tu.index.is_none() {
        for (n, _) in &tu.params {
            locals_space.add(n.as_deref(), at, "local")?;
            local_names.push(n.clone());
        }
        tu.params.len()
    } else {
        let n = ctx
            .types
            .get(type_idx as usize)
            .map(|t| t.params.len())
            .unwrap_or(0);
        for _ in 0..n {
            locals_space.add(None, at, "local")?;
            local_names.push(None);
        }
        n
    };
    let _ = param_count;
    let mut rest = &items[used..];
    let mut locals = Vec::new();
    while let Some(s) = rest.first().filter(|s| s.is_form("local")) {
        let l = &s.list().unwrap()[1..];
        if let Some(n) = l.first().and_then(|x| x.id()) {
            if l.len() != 2 {
                return fail("unexpected token", s);
            }
            locals_space.add(Some(n), s, "local")?;
            local_names.push(Some(n.to_string()));
            locals.push(valtype(&l[1], &ctx.type_names)?);
        } else {
            for t in l {
                locals_space.add(None, s, "local")?;
                local_names.push(None);
                locals.push(valtype(t, &ctx.type_names)?);
            }
        }
        rest = &rest[1..];
    }
    let mut b = Body::new(ctx, locals_space);
    b.instrs(rest)?;
    let end_offset = match at {
        Sexp::List(_, _, close) => *close,
        _ => at.offset(),
    };
    let mut body = b.out;
    let mut offsets = b.offsets;
    body.push(Instr::End);
    offsets.push(end_offset as u32);
    link_blocks(&mut body).map_err(|e| ParseError {
        message: e.into(),
        offset: at.offset(),
    })?;
    Ok(Func {
        type_idx,
        locals,
        body,
        name: name.map(String::from),
        local_names,
        offsets,
    })
}

// ---------------------------------------------------------------- instructions

struct Body<'c> {
    ctx: &'c mut Ctx,
    locals: Space,
    labels: Vec<Option<String>>,
    out: Vec<Instr>,
    offsets: Vec<u32>,
    /// How deeply folded expressions nest right now (bounded, so hostile input
    /// gets an error instead of overflowing the browser's small stack).
    depth: usize,
}

/// Far deeper than any real code (the spec tests stay under 100).
pub const MAX_NESTING: usize = 300;

impl<'c> Body<'c> {
    fn new(ctx: &'c mut Ctx, locals: Space) -> Self {
        Body {
            ctx,
            locals,
            labels: Vec::new(),
            out: Vec::new(),
            offsets: Vec::new(),
            depth: 0,
        }
    }

    fn emit(&mut self, i: Instr, at: usize) {
        self.out.push(i);
        self.offsets.push(at as u32);
    }

    fn label(&self, s: &Sexp) -> Result<u32> {
        match s {
            Sexp::Tok(Tok::Id(n), _) => match self
                .labels
                .iter()
                .rev()
                .position(|l| l.as_deref() == Some(n))
            {
                Some(depth) => Ok(depth as u32),
                None => fail("unknown label", s),
            },
            _ => self.locals_like_nat(s),
        }
    }

    fn locals_like_nat(&self, s: &Sexp) -> Result<u32> {
        match s.atom().and_then(parse_nat) {
            Some(v) if v <= u32::MAX as u64 => Ok(v as u32),
            Some(_) => fail("constant out of range", s),
            None => fail("unexpected token", s),
        }
    }

    /// `$label? (type x)? (param t*)* (result t*)*`, returning the label, the block
    /// type and how many items were used. One result and nothing else is the short
    /// form; anything more names (or adds) a function type: multi-value.
    fn block_header(
        &mut self,
        op: &Sexp,
        items: &[Sexp],
    ) -> Result<(Option<String>, BlockType, usize)> {
        let mut i = 0;
        let label = items.first().and_then(|s| s.id()).map(String::from);
        if label.is_some() {
            i += 1;
        }
        let (tu, used) = parse_typeuse(&items[i..], self.ctx, false)?;
        let at = items.get(i).unwrap_or(op);
        i += used;
        let ty = if tu.index.is_none() && tu.params.is_empty() && tu.results.len() <= 1 {
            match tu.results.first() {
                None => BlockType::Empty,
                Some(t) => BlockType::Value(*t),
            }
        } else {
            BlockType::Type(resolve_typeuse(
                &tu,
                &mut self.ctx.types,
                &self.ctx.defs,
                at,
            )?)
        };
        Ok((label, ty, i))
    }

    /// A try_table's catch clauses; their labels count from outside it.
    fn catches(&mut self, items: &[Sexp]) -> Result<(Box<[Catch]>, usize)> {
        let mut out = Vec::new();
        for c in items {
            let Some(head) = c.head() else { break };
            if !matches!(head, "catch" | "catch_ref" | "catch_all" | "catch_all_ref") {
                break;
            }
            let l = &c.list().unwrap()[1..];
            let arity = if head.starts_with("catch_all") { 1 } else { 2 };
            if l.len() != arity {
                return fail("unexpected token", c);
            }
            let label = self.label(&l[arity - 1])?;
            out.push(match head {
                "catch_all" => Catch::CatchAll(label),
                "catch_all_ref" => Catch::CatchAllRef(label),
                _ => {
                    let tag = self.ctx.tags.resolve(&l[0], "tag")?;
                    if head == "catch" {
                        Catch::Catch(tag, label)
                    } else {
                        Catch::CatchRef(tag, label)
                    }
                }
            });
        }
        let n = out.len();
        Ok((out.into(), n))
    }

    /// A flat sequence of instructions (plain and folded mixed).
    fn instrs(&mut self, items: &[Sexp]) -> Result<()> {
        let mut i = 0;
        // Open plain blocks in this sequence: (kind, label)
        let mut open: Vec<(&'static str, Option<String>)> = Vec::new();
        while i < items.len() {
            let s = &items[i];
            if let Sexp::List(..) = s {
                self.folded(s)?;
                i += 1;
                continue;
            }
            let Some(op) = s.atom() else {
                return fail("unexpected token", s);
            };
            let at = s.offset();
            i += 1;
            match op {
                "block" | "loop" | "if" | "try_table" => {
                    let (label, ty, used) = self.block_header(s, &items[i..])?;
                    i += used;
                    let ins = match op {
                        "try_table" => {
                            let (catches, used) = self.catches(&items[i..])?;
                            i += used;
                            Instr::TryTable {
                                ty,
                                catches,
                                end: UNLINKED,
                            }
                        }
                        "block" => Instr::Block { ty, end: UNLINKED },
                        "loop" => Instr::Loop { ty, end: UNLINKED },
                        _ => Instr::If {
                            ty,
                            else_: UNLINKED,
                            end: UNLINKED,
                        },
                    };
                    self.emit(ins, at);
                    self.labels.push(label.clone());
                    open.push((if op == "if" { "if" } else { "block" }, label));
                }
                "else" | "end" => {
                    let Some((kind, label)) = open.last().cloned() else {
                        return fail("unexpected token", s);
                    };
                    if let Some(id) = items.get(i).and_then(|x| x.id()) {
                        if label.as_deref() != Some(id) {
                            return fail("mismatching label", &items[i]);
                        }
                        i += 1;
                    }
                    if op == "else" {
                        if kind != "if" {
                            return fail("unexpected token", s);
                        }
                        open.last_mut().unwrap().0 = "else";
                        self.emit(Instr::Else { end: UNLINKED }, at);
                    } else {
                        open.pop();
                        self.labels.pop();
                        self.emit(Instr::End, at);
                    }
                }
                _ => {
                    let used = self.plain(op, &items[i..], s)?;
                    i += used;
                }
            }
        }
        if let Some(_unclosed) = open.last() {
            return fail("unexpected end", items.last().unwrap());
        }
        Ok(())
    }

    /// `(op immediates… operands…)`, `(block …)`, `(loop …)`, `(if … (then …) (else …))`.
    fn folded(&mut self, s: &Sexp) -> Result<()> {
        if self.depth >= MAX_NESTING {
            return fail("nesting too deep", s);
        }
        self.depth += 1;
        let r = self.folded_inner(s);
        self.depth -= 1;
        r
    }

    fn folded_inner(&mut self, s: &Sexp) -> Result<()> {
        let l = s.list().unwrap();
        let Some(head) = l.first() else {
            return fail("unexpected token", s);
        };
        let Some(op) = head.atom() else {
            return fail("unexpected token", head);
        };
        let at = head.offset();
        let rest = &l[1..];
        match op {
            "block" | "loop" | "try_table" => {
                let (label, ty, mut used) = self.block_header(head, rest)?;
                let ins = match op {
                    "block" => Instr::Block { ty, end: UNLINKED },
                    "loop" => Instr::Loop { ty, end: UNLINKED },
                    _ => {
                        let (catches, n) = self.catches(&rest[used..])?;
                        used += n;
                        Instr::TryTable {
                            ty,
                            catches,
                            end: UNLINKED,
                        }
                    }
                };
                self.emit(ins, at);
                self.labels.push(label);
                self.instrs(&rest[used..])?;
                self.labels.pop();
                let end_at = if let Sexp::List(_, _, close) = s {
                    *close
                } else {
                    at
                };
                self.emit(Instr::End, end_at);
            }
            "if" => {
                let (label, ty, used) = self.block_header(head, rest)?;
                let mut j = used;
                while let Some(c) = rest
                    .get(j)
                    .filter(|c| c.list().is_some() && !c.is_form("then"))
                {
                    self.folded(c)?;
                    j += 1;
                }
                let Some(then) = rest.get(j).filter(|c| c.is_form("then")) else {
                    return fail("unexpected token", rest.get(j).unwrap_or(s));
                };
                j += 1;
                let els = rest.get(j).filter(|c| c.is_form("else"));
                if els.is_some() {
                    j += 1;
                }
                if j != rest.len() {
                    return fail("unexpected token", &rest[j]);
                }
                self.emit(
                    Instr::If {
                        ty,
                        else_: UNLINKED,
                        end: UNLINKED,
                    },
                    at,
                );
                self.labels.push(label);
                self.instrs(&then.list().unwrap()[1..])?;
                if let Some(e) = els {
                    self.emit(Instr::Else { end: UNLINKED }, e.offset());
                    self.instrs(&e.list().unwrap()[1..])?;
                }
                self.labels.pop();
                let end_at = if let Sexp::List(_, _, close) = s {
                    *close
                } else {
                    at
                };
                self.emit(Instr::End, end_at);
            }
            _ => {
                // Immediates are the leading non-list items (and reference types,
                // `(ref …)`); the rest are folded operands.
                let n_imm = rest
                    .iter()
                    .take_while(|x| x.list().is_none() || x.is_form("ref"))
                    .count();
                // call_indirect's typeuse is made of lists; it is part of the immediates.
                let typeuse_len =
                    if op == "call_indirect" || op == "return_call_indirect" || op == "select" {
                        n_imm
                            + rest[n_imm..]
                                .iter()
                                .take_while(|x| {
                                    x.is_form("type") || x.is_form("param") || x.is_form("result")
                                })
                                .count()
                    } else {
                        0
                    };
                let imm_end = n_imm.max(typeuse_len);
                for operand in &rest[imm_end..] {
                    if operand.list().is_none() {
                        return fail("unexpected token", operand);
                    }
                    self.folded(operand)?;
                }
                let used = self.plain(op, &rest[..imm_end], head)?;
                if used != imm_end {
                    return fail("unexpected token", &rest[used]);
                }
            }
        }
        Ok(())
    }

    /// A SIMD instruction with its immediates; returns how many items it used.
    fn simd(&mut self, o: &crate::simd::SimdOp, imm: &[Sexp], at_s: &Sexp) -> Result<usize> {
        use crate::simd::Kind;
        let at = at_s.offset();
        // A lane index: a natural number below 256.
        let lane_at = |k: usize| -> Result<u8> {
            let Some(x) = imm.get(k) else {
                return fail("unexpected token", at_s);
            };
            match x.atom().and_then(parse_nat) {
                Some(v) if v <= 255 => Ok(v as u8),
                Some(_) => fail("malformed lane index", x),
                None => fail("unexpected token", x),
            }
        };
        let (ins, used) = match o.kind {
            Kind::Load(n) => {
                let (mem, k) = self.mem_index(imm, false)?;
                let (arg, used) = memarg_imm(&imm[k..], n)?;
                (Instr::SimdMem(o.code, MemArg { mem, ..arg }), k + used)
            }
            Kind::Store => {
                let (mem, k) = self.mem_index(imm, false)?;
                let (arg, used) = memarg_imm(&imm[k..], 16)?;
                (Instr::SimdMem(o.code, MemArg { mem, ..arg }), k + used)
            }
            Kind::LoadLane(n) | Kind::StoreLane(n) => {
                let (mem, k) = self.mem_index(imm, true)?;
                let (arg, used) = memarg_imm(&imm[k..], n)?;
                let lane = lane_at(k + used)?;
                (
                    Instr::SimdMemLane(o.code, MemArg { mem, ..arg }, lane),
                    k + used + 1,
                )
            }
            Kind::Extract(..) | Kind::Replace(..) => (Instr::SimdLane(o.code, lane_at(0)?), 1),
            Kind::Shuffle => {
                let mut lanes = [0u8; 16];
                for (k, l) in lanes.iter_mut().enumerate() {
                    if imm.get(k).is_none() {
                        return fail("invalid lane length", at_s);
                    }
                    *l = lane_at(k)?;
                }
                (Instr::Shuffle(lanes), 16)
            }
            Kind::Const => {
                let (bytes, used) = v128_const(imm, at_s)?;
                (Instr::V128Const(bytes), used)
            }
            _ => (Instr::Simd(o.code), 0),
        };
        self.emit(ins, at);
        Ok(used)
    }

    /// An optional memory index before a memory instruction's other immediates: (index, items
    /// used). With `lane`, a lone number is the lane, so an index needs a lane or memarg after it.
    fn mem_index(&self, imm: &[Sexp], lane: bool) -> Result<(u32, usize)> {
        let Some(first) = imm.first().filter(|x| is_index(x)) else {
            return Ok((0, 0));
        };
        if lane {
            let next_is_arg = imm.get(1).is_some_and(|x| {
                is_index(x)
                    || x.atom()
                        .is_some_and(|a| a.starts_with("offset=") || a.starts_with("align="))
            });
            if !next_is_arg && !matches!(first, Sexp::Tok(Tok::Id(_), _)) {
                return Ok((0, 0));
            }
        }
        Ok((self.ctx.memories.resolve(first, "memory")?, 1))
    }

    /// One plain (non-block) instruction with its immediates; returns how many items it used.
    fn plain(&mut self, op: &str, imm: &[Sexp], at_s: &Sexp) -> Result<usize> {
        let at = at_s.offset();
        let need = |n: usize| -> Result<()> {
            if imm.len() < n {
                return fail("unexpected token", at_s);
            }
            Ok(())
        };
        let simple = match op {
            "unreachable" => Some(Instr::Unreachable),
            "nop" => Some(Instr::Nop),
            "return" => Some(Instr::Return),
            "drop" => Some(Instr::Drop),
            "ref.is_null" => Some(Instr::RefIsNull),
            "ref.as_non_null" => Some(Instr::RefAsNonNull),
            "throw_ref" => Some(Instr::ThrowRef),
            "ref.eq" => Some(Instr::RefEq),
            "array.len" => Some(Instr::ArrayLen),
            "any.convert_extern" => Some(Instr::AnyConvertExtern),
            "extern.convert_any" => Some(Instr::ExternConvertAny),
            "ref.i31" => Some(Instr::RefI31),
            "i31.get_s" => Some(Instr::I31Get(true)),
            "i31.get_u" => Some(Instr::I31Get(false)),
            _ => None,
        };
        // Memory instructions take an optional memory index (multiple memories).
        if matches!(op, "memory.size" | "memory.grow" | "memory.fill") {
            let (m, k) = self.mem_index(imm, false)?;
            let ins = match op {
                "memory.size" => Instr::MemorySize(m),
                "memory.grow" => Instr::MemoryGrow(m),
                _ => Instr::MemoryFill(m),
            };
            self.emit(ins, at);
            return Ok(k);
        }
        if op == "memory.copy" {
            let (d, k) = self.mem_index(imm, false)?;
            let (s, k2) = if k == 1 {
                self.mem_index(&imm[1..], false)?
            } else {
                (0, 0)
            };
            if k == 1 && k2 == 0 {
                return fail("unexpected token", at_s);
            }
            self.emit(Instr::MemoryCopy(d, if k == 1 { s } else { 0 }), at);
            return Ok(k + k2);
        }
        if let Some(ins) = simple {
            self.emit(ins, at);
            return Ok(0);
        }
        if let Some(n) = num_op_by_name(op) {
            self.emit(Instr::Num(n.code), at);
            return Ok(0);
        }
        if let Some(k) = crate::opcodes::TRUNC_SAT.iter().position(|t| t.0 == op) {
            self.emit(Instr::TruncSat(k as u8), at);
            return Ok(0);
        }
        if let Some(mop) = mem_op_by_name(op) {
            let (mem, k) = self.mem_index(imm, false)?;
            let (arg, used) = memarg_imm(&imm[k..], mop.bytes)?;
            let arg = MemArg { mem, ..arg };
            self.emit(
                if crate::opcodes::is_store(mop.code) {
                    Instr::Store(mop.code, arg)
                } else {
                    Instr::Load(mop.code, arg)
                },
                at,
            );
            return Ok(k + used);
        }
        if let Some(o) = crate::simd::simd_by_name(op) {
            return self.simd(o, imm, at_s);
        }
        if op == "atomic.fence" {
            self.emit(Instr::AtomicFence, at);
            return Ok(0);
        }
        if let Some(o) = crate::atomic::by_name(op) {
            let (mem, k) = self.mem_index(imm, false)?;
            let (arg, used) = memarg_imm(&imm[k..], o.bytes)?;
            self.emit(Instr::Atomic(o.code, MemArg { mem, ..arg }), at);
            return Ok(k + used);
        }
        let ins = match op {
            "br" | "br_if" => {
                need(1)?;
                let l = self.label(&imm[0])?;
                self.emit(
                    if op == "br" {
                        Instr::Br(l)
                    } else {
                        Instr::BrIf(l)
                    },
                    at,
                );
                return Ok(1);
            }
            "br_table" => {
                let n = imm.iter().take_while(|s| is_index(s)).count();
                if n == 0 {
                    return fail("unexpected token", at_s);
                }
                let mut ls = Vec::with_capacity(n);
                for s in &imm[..n] {
                    ls.push(self.label(s)?);
                }
                let default = ls.pop().unwrap();
                self.emit(Instr::BrTable(ls.into_boxed_slice(), default), at);
                return Ok(n);
            }
            "throw" => {
                need(1)?;
                let x = self.ctx.tags.resolve(&imm[0], "tag")?;
                self.emit(Instr::Throw(x), at);
                return Ok(1);
            }
            "call_ref" | "return_call_ref" => {
                need(1)?;
                let t = self.ctx.type_names.resolve(&imm[0], "type")?;
                self.emit(
                    if op == "call_ref" {
                        Instr::CallRef(t)
                    } else {
                        Instr::ReturnCallRef(t)
                    },
                    at,
                );
                return Ok(1);
            }
            "br_on_null" | "br_on_non_null" => {
                need(1)?;
                let l = self.label(&imm[0])?;
                self.emit(
                    if op == "br_on_null" {
                        Instr::BrOnNull(l)
                    } else {
                        Instr::BrOnNonNull(l)
                    },
                    at,
                );
                return Ok(1);
            }
            "call" | "return_call" => {
                need(1)?;
                let f = self.ctx.funcs.resolve(&imm[0], "function")?;
                if op == "call" {
                    Instr::Call(f)
                } else {
                    Instr::ReturnCall(f)
                }
            }
            "call_indirect" | "return_call_indirect" => {
                // An optional table index, then the typeuse.
                let mut table = 0;
                let mut k = 0;
                if let Some(x) = imm.first().filter(|x| is_index(x)) {
                    table = self.ctx.tables.resolve(x, "table")?;
                    k = 1;
                }
                let (tu, used) = parse_typeuse(&imm[k..], self.ctx, false)?;
                let t = resolve_typeuse(&tu, &mut self.ctx.types, &self.ctx.defs, at_s)?;
                self.emit(
                    if op == "call_indirect" {
                        Instr::CallIndirect(t, table)
                    } else {
                        Instr::ReturnCallIndirect(t, table)
                    },
                    at,
                );
                return Ok(k + used);
            }
            "select" => {
                // `select` or `select (result t)`.
                let mut ts = Vec::new();
                let mut k = 0;
                while let Some(x) = imm.get(k).filter(|x| x.is_form("result")) {
                    for t in &x.list().unwrap()[1..] {
                        ts.push(valtype(t, &self.ctx.type_names)?);
                    }
                    k += 1;
                }
                let ins = if k == 0 {
                    Instr::Select
                } else {
                    Instr::SelectT(ts)
                };
                self.emit(ins, at);
                return Ok(k);
            }
            "struct.new" | "struct.new_default" | "array.new" | "array.new_default"
            | "array.get" | "array.get_s" | "array.get_u" | "array.set" | "array.fill" => {
                need(1)?;
                let t = self.ctx.type_names.resolve(&imm[0], "type")?;
                let ins = match op {
                    "struct.new" => Instr::StructNew(t),
                    "struct.new_default" => Instr::StructNewDefault(t),
                    "array.new" => Instr::ArrayNew(t),
                    "array.new_default" => Instr::ArrayNewDefault(t),
                    "array.get" => Instr::ArrayGet(t, None),
                    "array.get_s" => Instr::ArrayGet(t, Some(true)),
                    "array.get_u" => Instr::ArrayGet(t, Some(false)),
                    "array.set" => Instr::ArraySet(t),
                    _ => Instr::ArrayFill(t),
                };
                self.emit(ins, at);
                return Ok(1);
            }
            "struct.get" | "struct.get_s" | "struct.get_u" | "struct.set" => {
                need(2)?;
                let t = self.ctx.type_names.resolve(&imm[0], "type")?;
                let f = match self.ctx.fields.get(t as usize) {
                    Some(names) => names.resolve(&imm[1], "field")?,
                    None => Space::default().resolve(&imm[1], "field")?,
                };
                let ins = match op {
                    "struct.get" => Instr::StructGet(t, f, None),
                    "struct.get_s" => Instr::StructGet(t, f, Some(true)),
                    "struct.get_u" => Instr::StructGet(t, f, Some(false)),
                    _ => Instr::StructSet(t, f),
                };
                self.emit(ins, at);
                return Ok(2);
            }
            "array.new_fixed" | "array.new_data" | "array.new_elem" | "array.copy"
            | "array.init_data" | "array.init_elem" => {
                need(2)?;
                let t = self.ctx.type_names.resolve(&imm[0], "type")?;
                let ins = match op {
                    "array.new_fixed" => Instr::ArrayNewFixed(t, self.locals_like_nat(&imm[1])?),
                    "array.new_data" => {
                        Instr::ArrayNewData(t, self.ctx.datas.resolve(&imm[1], "data segment")?)
                    }
                    "array.init_data" => {
                        Instr::ArrayInitData(t, self.ctx.datas.resolve(&imm[1], "data segment")?)
                    }
                    "array.new_elem" => {
                        Instr::ArrayNewElem(t, self.ctx.elems.resolve(&imm[1], "elem segment")?)
                    }
                    "array.init_elem" => {
                        Instr::ArrayInitElem(t, self.ctx.elems.resolve(&imm[1], "elem segment")?)
                    }
                    _ => Instr::ArrayCopy(t, self.ctx.type_names.resolve(&imm[1], "type")?),
                };
                self.emit(ins, at);
                return Ok(2);
            }
            "ref.test" | "ref.cast" => {
                need(1)?;
                let r = ref_of_type(&imm[0], &self.ctx.type_names)?;
                self.emit(
                    if op == "ref.test" {
                        Instr::RefTest(r)
                    } else {
                        Instr::RefCast(r)
                    },
                    at,
                );
                return Ok(1);
            }
            "br_on_cast" | "br_on_cast_fail" => {
                need(3)?;
                let l = self.label(&imm[0])?;
                let from = ref_of_type(&imm[1], &self.ctx.type_names)?;
                let to = ref_of_type(&imm[2], &self.ctx.type_names)?;
                self.emit(
                    if op == "br_on_cast" {
                        Instr::BrOnCast(l, from, to)
                    } else {
                        Instr::BrOnCastFail(l, from, to)
                    },
                    at,
                );
                return Ok(3);
            }
            "ref.null" => {
                need(1)?;
                Instr::RefNull(ValType::null_ref(heaptype(&imm[0], &self.ctx.type_names)?))
            }
            "ref.func" => {
                need(1)?;
                Instr::RefFunc(self.ctx.funcs.resolve(&imm[0], "function")?)
            }
            "table.get" | "table.set" | "table.size" | "table.grow" | "table.fill" => {
                // The table index is optional (0).
                let (x, k) = match imm.first().filter(|x| is_index(x)) {
                    Some(x) => (self.ctx.tables.resolve(x, "table")?, 1),
                    None => (0, 0),
                };
                let ins = match op {
                    "table.get" => Instr::TableGet(x),
                    "table.set" => Instr::TableSet(x),
                    "table.size" => Instr::TableSize(x),
                    "table.grow" => Instr::TableGrow(x),
                    _ => Instr::TableFill(x),
                };
                self.emit(ins, at);
                return Ok(k);
            }
            "table.copy" => {
                let n = imm.iter().take_while(|x| is_index(x)).count().min(2);
                let (d, s2) = if n == 2 {
                    (
                        self.ctx.tables.resolve(&imm[0], "table")?,
                        self.ctx.tables.resolve(&imm[1], "table")?,
                    )
                } else {
                    (0, 0)
                };
                self.emit(Instr::TableCopy(d, s2), at);
                return Ok(n);
            }
            "table.init" => {
                let n = imm.iter().take_while(|x| is_index(x)).count().min(2);
                let ins = match n {
                    2 => Instr::TableInit(
                        self.ctx.tables.resolve(&imm[0], "table")?,
                        self.ctx.elems.resolve(&imm[1], "elem segment")?,
                    ),
                    1 => Instr::TableInit(0, self.ctx.elems.resolve(&imm[0], "elem segment")?),
                    _ => return fail("unexpected token", at_s),
                };
                self.emit(ins, at);
                return Ok(n);
            }
            "elem.drop" => {
                need(1)?;
                Instr::ElemDrop(self.ctx.elems.resolve(&imm[0], "elem segment")?)
            }
            "memory.init" => {
                need(1)?;
                // `memory.init mem? data`: two indices name the memory first.
                if imm.len() >= 2 && is_index(&imm[0]) && is_index(&imm[1]) {
                    let m = self.ctx.memories.resolve(&imm[0], "memory")?;
                    let d = self.ctx.datas.resolve(&imm[1], "data segment")?;
                    self.emit(Instr::MemoryInit(d, m), at);
                    return Ok(2);
                }
                Instr::MemoryInit(self.ctx.datas.resolve(&imm[0], "data segment")?, 0)
            }
            "data.drop" => {
                need(1)?;
                Instr::DataDrop(self.ctx.datas.resolve(&imm[0], "data segment")?)
            }
            "local.get" | "local.set" | "local.tee" => {
                need(1)?;
                let x = self.locals.resolve(&imm[0], "local")?;
                match op {
                    "local.get" => Instr::LocalGet(x),
                    "local.set" => Instr::LocalSet(x),
                    _ => Instr::LocalTee(x),
                }
            }
            "global.get" | "global.set" => {
                need(1)?;
                let x = self.ctx.globals.resolve(&imm[0], "global")?;
                if op == "global.get" {
                    Instr::GlobalGet(x)
                } else {
                    Instr::GlobalSet(x)
                }
            }
            "i32.const" | "i64.const" => {
                need(1)?;
                let Some(text) = imm[0].atom() else {
                    return fail("unexpected token", &imm[0]);
                };
                let bits = if op == "i32.const" { 32 } else { 64 };
                let v = parse_int(text, bits).or_else(|e| fail(e, &imm[0]))?;
                if bits == 32 {
                    Instr::I32Const(v as u32 as i32)
                } else {
                    Instr::I64Const(v as i64)
                }
            }
            "f32.const" => {
                need(1)?;
                Instr::F32Const(parse_float_lit(&imm[0], float::F32)? as u32)
            }
            "f64.const" => {
                need(1)?;
                Instr::F64Const(parse_float_lit(&imm[0], float::F64)?)
            }
            _ => return fail("unknown operator", at_s),
        };
        self.emit(ins, at);
        Ok(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_and_flat_forms_agree() {
        let a =
            parse_module_text("(module (func (result i32) (i32.add (i32.const 1) (i32.const 2))))")
                .unwrap();
        let b = parse_module_text("(module (func (result i32) i32.const 1 i32.const 2 i32.add))")
            .unwrap();
        assert_eq!(a.funcs[0].body, b.funcs[0].body);
        assert_eq!(
            a.funcs[0].body,
            vec![
                Instr::I32Const(1),
                Instr::I32Const(2),
                Instr::Num(0x6a),
                Instr::End
            ]
        );
    }

    #[test]
    fn resolves_names_labels_and_implicit_types() {
        let m = parse_module_text(
            "(module (type $t (func (param i32)))
               (func $f (param $x i32) (result i32)
                 (block $out (result i32) (br_if $out (local.get $x) (local.get $x)) (i32.const 7)))
               (func (export \"g\") (call $f (i32.const 1)) drop))",
        )
        .unwrap();
        assert_eq!(m.types.len(), 3); // [i32]->[], [i32]->[i32], []->[]
        assert_eq!(m.funcs[0].type_idx, 1);
        assert_eq!(
            m.funcs[0].body[0],
            Instr::Block {
                ty: BlockType::Value(ValType::I32),
                end: 5
            }
        );
        assert_eq!(m.funcs[0].body[3], Instr::BrIf(0));
        assert_eq!(m.funcs[1].body[1], Instr::Call(0));
        assert_eq!(
            m.exports[0],
            Export {
                name: "g".into(),
                kind: ExternKind::Func,
                index: 1
            }
        );
    }

    #[test]
    fn if_then_else_and_abbreviations() {
        let m = parse_module_text(
            "(module (memory (data \"hi\")) (table funcref (elem $a))
               (func $a (if (i32.const 1) (then nop) (else nop))))",
        )
        .unwrap();
        assert_eq!(
            m.memories[0],
            Limits {
                min: 1,
                max: Some(1),
                is64: false,
                shared: false
            }
        );
        assert_eq!(m.datas[0].bytes, b"hi");
        assert_eq!(
            m.tables[0],
            TableType {
                elem: ValType::FUNCREF,
                limits: Limits {
                    min: 1,
                    max: Some(1),
                    is64: false,
                    shared: false
                }
            }
        );
        assert_eq!(
            m.funcs[0].body,
            vec![
                Instr::I32Const(1),
                Instr::If {
                    ty: BlockType::Empty,
                    else_: 3,
                    end: 5
                },
                Instr::Nop,
                Instr::Else { end: 5 },
                Instr::Nop,
                Instr::End,
                Instr::End
            ]
        );
    }

    #[test]
    fn rejects_malformed_text() {
        let bad = |s: &str| parse_module_text(s).unwrap_err().message;
        assert_eq!(bad("(module (func block $a end $b))"), "mismatching label");
        assert_eq!(
            bad("(module (func i32.const 0x100000000 drop))"),
            "constant out of range"
        );
        assert_eq!(bad("(module (func (br $nowhere)))"), "unknown label");
        assert_eq!(bad("(module (func i32.foo))"), "unknown operator");
        assert_eq!(
            bad("(module (type $t (func)) (func (type $t) (param i32)))"),
            "inline function type"
        );
        assert_eq!(
            bad("(module (func) (import \"a\" \"b\" (func)))"),
            "import after function"
        );
        assert_eq!(
            bad("(module (func (i32.load align=3 (i32.const 0)) drop))"),
            "alignment"
        );
        // Valid text but invalid module: left for the validator.
        assert!(parse_module_text("(module (func (result i32) (i64.const 1)))").is_ok());
        assert!(parse_module_text("(module (func br 9))").is_ok());
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let deep = format!(
            "(module (func (result i32) {}(i32.const 1){}))",
            "(i32.eqz ".repeat(5000),
            ")".repeat(5000)
        );
        assert_eq!(
            parse_module_text(&deep).unwrap_err().message,
            "nesting too deep"
        );
        let ok = format!(
            "(module (func (result i32) {}(i32.const 1){}))",
            "(i32.eqz ".repeat(200),
            ")".repeat(200)
        );
        assert!(parse_module_text(&ok).is_ok());
    }

    #[test]
    fn integer_literal_ranges() {
        assert_eq!(parse_int("-0x8000_0000", 32), Ok(0x8000_0000));
        assert_eq!(parse_int("0xffff_ffff", 32), Ok(0xffff_ffff));
        assert_eq!(parse_int("-0x8000_0001", 32), Err("constant out of range"));
        assert_eq!(parse_int("18446744073709551615", 64), Ok(u64::MAX));
        assert_eq!(parse_int("1_", 32), Err("unknown operator"));
        assert_eq!(parse_int("0x1_0000_0000", 32), Err("constant out of range"));
    }
}
