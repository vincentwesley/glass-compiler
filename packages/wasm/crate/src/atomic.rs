//! The threads proposal's atomic memory instructions (prefix 0xFE), shared by
//! the decoder, the text parser, the validator, the interpreter and the
//! debugger.
//!
//! Glass Wasm runs threads by interleaving them on one host thread (DECISIONS
//! S40), so every instruction is atomic already: an atomic load is a load
//! that also checks its alignment, and a read-modify-write is a load and a
//! store with nothing in between. `wait` and `notify` are the only ones that
//! talk to other threads; the interpreter handles their blocking.

#[allow(unused_imports)]
use crate::prelude::*;

use crate::exec::range;
use crate::module::{ValType, Value};
use crate::runtime::Trap;

/// What a read-modify-write does with the old value and the operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rmw {
    Add,
    Sub,
    And,
    Or,
    Xor,
    Xchg,
}

/// How an instruction uses the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `memory.atomic.notify`: [addr i32] -> [i32], the number woken.
    Notify,
    /// `memory.atomic.wait32/64`: [addr expected timeout:i64] -> [i32].
    Wait,
    /// [addr] -> [t]
    Load,
    /// [addr t] -> []
    Store,
    /// [addr t] -> [t], the old value.
    Rmw(Rmw),
    /// [addr expected replacement] -> [t], the old value.
    Cmpxchg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    pub code: u8,
    pub name: &'static str,
    pub kind: Kind,
    /// The value type it loads, stores or compares (i32 for notify).
    pub ty: ValType,
    /// Bytes of memory it touches; its alignment must be exactly this.
    pub bytes: u32,
}

/// `atomic.fence`'s sub-opcode; it has no memory argument.
pub const FENCE: u8 = 0x03;

const NAMES: [&str; 63] = [
    "i32.atomic.load",
    "i64.atomic.load",
    "i32.atomic.load8_u",
    "i32.atomic.load16_u",
    "i64.atomic.load8_u",
    "i64.atomic.load16_u",
    "i64.atomic.load32_u",
    "i32.atomic.store",
    "i64.atomic.store",
    "i32.atomic.store8",
    "i32.atomic.store16",
    "i64.atomic.store8",
    "i64.atomic.store16",
    "i64.atomic.store32",
    "i32.atomic.rmw.add",
    "i64.atomic.rmw.add",
    "i32.atomic.rmw8.add_u",
    "i32.atomic.rmw16.add_u",
    "i64.atomic.rmw8.add_u",
    "i64.atomic.rmw16.add_u",
    "i64.atomic.rmw32.add_u",
    "i32.atomic.rmw.sub",
    "i64.atomic.rmw.sub",
    "i32.atomic.rmw8.sub_u",
    "i32.atomic.rmw16.sub_u",
    "i64.atomic.rmw8.sub_u",
    "i64.atomic.rmw16.sub_u",
    "i64.atomic.rmw32.sub_u",
    "i32.atomic.rmw.and",
    "i64.atomic.rmw.and",
    "i32.atomic.rmw8.and_u",
    "i32.atomic.rmw16.and_u",
    "i64.atomic.rmw8.and_u",
    "i64.atomic.rmw16.and_u",
    "i64.atomic.rmw32.and_u",
    "i32.atomic.rmw.or",
    "i64.atomic.rmw.or",
    "i32.atomic.rmw8.or_u",
    "i32.atomic.rmw16.or_u",
    "i64.atomic.rmw8.or_u",
    "i64.atomic.rmw16.or_u",
    "i64.atomic.rmw32.or_u",
    "i32.atomic.rmw.xor",
    "i64.atomic.rmw.xor",
    "i32.atomic.rmw8.xor_u",
    "i32.atomic.rmw16.xor_u",
    "i64.atomic.rmw8.xor_u",
    "i64.atomic.rmw16.xor_u",
    "i64.atomic.rmw32.xor_u",
    "i32.atomic.rmw.xchg",
    "i64.atomic.rmw.xchg",
    "i32.atomic.rmw8.xchg_u",
    "i32.atomic.rmw16.xchg_u",
    "i64.atomic.rmw8.xchg_u",
    "i64.atomic.rmw16.xchg_u",
    "i64.atomic.rmw32.xchg_u",
    "i32.atomic.rmw.cmpxchg",
    "i64.atomic.rmw.cmpxchg",
    "i32.atomic.rmw8.cmpxchg_u",
    "i32.atomic.rmw16.cmpxchg_u",
    "i64.atomic.rmw8.cmpxchg_u",
    "i64.atomic.rmw16.cmpxchg_u",
    "i64.atomic.rmw32.cmpxchg_u",
];

/// The instruction with this sub-opcode (every one but `atomic.fence` takes a memarg).
pub fn op(code: u8) -> Option<Op> {
    use ValType::{I32, I64};
    let (name, kind, ty, bytes) = match code {
        0x00 => ("memory.atomic.notify", Kind::Notify, I32, 4),
        0x01 => ("memory.atomic.wait32", Kind::Wait, I32, 4),
        0x02 => ("memory.atomic.wait64", Kind::Wait, I64, 8),
        0x10..=0x4e => {
            let k = code - 0x10;
            // Each group of seven: i32, i64, i32 8, i32 16, i64 8, i64 16, i64 32.
            let (ty, bytes) = [
                (I32, 4),
                (I64, 8),
                (I32, 1),
                (I32, 2),
                (I64, 1),
                (I64, 2),
                (I64, 4),
            ][(k % 7) as usize];
            let kind = match k / 7 {
                0 => Kind::Load,
                1 => Kind::Store,
                2 => Kind::Rmw(Rmw::Add),
                3 => Kind::Rmw(Rmw::Sub),
                4 => Kind::Rmw(Rmw::And),
                5 => Kind::Rmw(Rmw::Or),
                6 => Kind::Rmw(Rmw::Xor),
                7 => Kind::Rmw(Rmw::Xchg),
                _ => Kind::Cmpxchg,
            };
            (NAMES[k as usize], kind, ty, bytes)
        }
        _ => return None,
    };
    Some(Op {
        code,
        name,
        kind,
        ty,
        bytes,
    })
}

/// The instruction with this name (text format), `atomic.fence` aside.
pub fn by_name(name: &str) -> Option<Op> {
    (0x00..=0x02u8)
        .chain(0x10..=0x4e)
        .filter_map(op)
        .find(|o| o.name == name)
}

/// The bytes an atomic access touches: in bounds first, then naturally aligned.
pub fn atomic_range(
    len: usize,
    addr: u64,
    offset: u64,
    bytes: u32,
) -> Result<core::ops::Range<usize>, Trap> {
    let r = range(len, addr, offset, bytes as usize)?;
    if r.start % bytes as usize != 0 {
        return Err(Trap::new("unaligned atomic"));
    }
    Ok(r)
}

fn read(mem: &[u8], r: core::ops::Range<usize>) -> u64 {
    let mut buf = [0u8; 8];
    buf[..r.len()].copy_from_slice(&mem[r]);
    u64::from_le_bytes(buf)
}

fn write(mem: &mut [u8], r: core::ops::Range<usize>, v: u64) {
    let n = r.len();
    mem[r].copy_from_slice(&v.to_le_bytes()[..n]);
}

fn raw(v: Value) -> u64 {
    match v {
        Value::I32(x) => x as u32 as u64,
        Value::I64(x) => x as u64,
        v => unreachable!("validated: an integer operand, got {v}"),
    }
}

fn value(ty: ValType, x: u64) -> Value {
    match ty {
        ValType::I32 => Value::I32(x as u32 as i32),
        _ => Value::I64(x as i64),
    }
}

/// Runs a load, store, read-modify-write or compare-exchange on `mem`.
/// `args` are the operands after the address, in order.
pub fn exec(
    mem: &mut [u8],
    o: Op,
    addr: u64,
    offset: u64,
    args: &[Value],
) -> Result<Option<Value>, Trap> {
    let r = atomic_range(mem.len(), addr, offset, o.bytes)?;
    let mask = if o.bytes == 8 {
        u64::MAX
    } else {
        (1u64 << (o.bytes * 8)) - 1
    };
    let old = read(mem, r.clone());
    Ok(match o.kind {
        Kind::Load => Some(value(o.ty, old)),
        Kind::Store => {
            write(mem, r, raw(args[0]));
            None
        }
        Kind::Rmw(op) => {
            let x = raw(args[0]);
            let new = match op {
                Rmw::Add => old.wrapping_add(x),
                Rmw::Sub => old.wrapping_sub(x),
                Rmw::And => old & x,
                Rmw::Or => old | x,
                Rmw::Xor => old ^ x,
                Rmw::Xchg => x,
            };
            write(mem, r, new & mask);
            Some(value(o.ty, old))
        }
        Kind::Cmpxchg => {
            // The expected value is compared at the access's width.
            if raw(args[0]) & mask == old {
                write(mem, r, raw(args[1]) & mask);
            }
            Some(value(o.ty, old))
        }
        Kind::Notify | Kind::Wait => unreachable!("wait and notify are run by the interpreter"),
    })
}

/// The value a `wait` compares with its expected operand.
pub fn wait_value(mem: &[u8], o: Op, addr: u64, offset: u64) -> Result<(usize, u64), Trap> {
    let r = atomic_range(mem.len(), addr, offset, o.bytes)?;
    Ok((r.start, read(mem, r)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_complete_and_names_are_unique() {
        let all: Vec<Op> = (0..=255u8).filter_map(op).collect();
        assert_eq!(all.len(), 66);
        for o in &all {
            assert_eq!(by_name(o.name), Some(*o));
            let width = o.name.split('.').nth(2).unwrap_or("");
            if width.starts_with("rmw8")
                || width.starts_with("load8")
                || width.starts_with("store8")
            {
                assert_eq!(o.bytes, 1, "{}", o.name);
            }
        }
        assert_eq!(op(0x4e).unwrap().name, "i64.atomic.rmw32.cmpxchg_u");
        assert_eq!(op(0x1e).unwrap().kind, Kind::Rmw(Rmw::Add));
    }

    #[test]
    fn narrow_operations_wrap_and_compare_at_their_width() {
        let mut mem = vec![0x11u8; 16];
        let cx = by_name("i64.atomic.rmw8.cmpxchg_u").unwrap();
        let old = exec(
            &mut mem,
            cx,
            0,
            0,
            &[Value::I64(0x1111_1111_1111_1111), Value::I64(0x4242)],
        )
        .unwrap();
        assert_eq!(old, Some(Value::I64(0x11)));
        assert_eq!(mem[0], 0x42);
        assert_eq!(mem[1], 0x11);
        let add = by_name("i32.atomic.rmw16.add_u").unwrap();
        mem[2] = 0xff;
        mem[3] = 0xff;
        assert_eq!(
            exec(&mut mem, add, 2, 0, &[Value::I32(1)]).unwrap(),
            Some(Value::I32(0xffff))
        );
        assert_eq!(&mem[2..4], &[0, 0]);
        assert_eq!(
            exec(&mut mem, add, 1, 0, &[Value::I32(1)]).unwrap_err().0,
            "unaligned atomic"
        );
        assert_eq!(
            exec(&mut mem, add, 16, 0, &[Value::I32(1)]).unwrap_err().0,
            "out of bounds memory access"
        );
    }
}
