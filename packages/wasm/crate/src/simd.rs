//! WebAssembly 2.0's SIMD: the 128-bit vector type `v128` and its 236
//! instructions (prefix 0xFD), shared by the decoder, the text parser, the
//! validator, the interpreter and the debugger.
//!
//! A `v128` is kept as its 16 bytes in little-endian order, which is also how
//! it sits in linear memory, so lane `i` of a shape with `w`-bit lanes is bytes
//! `i*w/8 ..`. Floating-point lanes go through the scalar instructions' own
//! code (`exec_num`), so NaNs, rounding and min/max match them exactly.

#[allow(unused_imports)]
use crate::prelude::*;

use crate::exec::{exec_num, range};
use crate::module::{Instr, ValType, Value};
use crate::runtime::Trap;
use ValType::*;

pub type V128 = [u8; 16];

/// How an instruction uses the stack and its immediates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `v128.load*` (memarg): [i32] -> [v128], reading this many bytes.
    Load(u32),
    /// `v128.store` (memarg): [i32 v128] -> [].
    Store,
    /// `v128.const`: [] -> [v128].
    Const,
    /// `i8x16.shuffle` (16 lane indices): [v128 v128] -> [v128].
    Shuffle,
    /// `*.extract_lane` (lane): [v128] -> [t]; the shape has this many lanes.
    Extract(ValType, u8),
    /// `*.replace_lane` (lane): [v128 t] -> [v128].
    Replace(ValType, u8),
    /// `v128.loadN_lane` (memarg, lane): [i32 v128] -> [v128], N/8 bytes.
    LoadLane(u32),
    /// `v128.storeN_lane` (memarg, lane): [i32 v128] -> [].
    StoreLane(u32),
    /// `*.splat`: [t] -> [v128].
    Splat(ValType),
    /// [v128] -> [v128]
    Unary,
    /// [v128 v128] -> [v128]
    Binary,
    /// `v128.bitselect`: [v128 v128 v128] -> [v128]
    Ternary,
    /// `any_true`, `all_true`, `bitmask`: [v128] -> [i32]
    Test,
    /// shifts: [v128 i32] -> [v128]
    Shift,
}

pub struct SimdOp {
    pub code: u16,
    pub name: &'static str,
    pub kind: Kind,
}

use Kind::*;

macro_rules! ops {
    ($($code:literal $name:literal $kind:expr;)*) => {
        &[$(SimdOp { code: $code, name: $name, kind: $kind }),*]
    };
}

/// Every SIMD instruction, by its 0xFD sub-opcode (in ascending order).
pub const SIMD_OPS: &[SimdOp] = ops! {
    0x00 "v128.load" Load(16);
    0x01 "v128.load8x8_s" Load(8);
    0x02 "v128.load8x8_u" Load(8);
    0x03 "v128.load16x4_s" Load(8);
    0x04 "v128.load16x4_u" Load(8);
    0x05 "v128.load32x2_s" Load(8);
    0x06 "v128.load32x2_u" Load(8);
    0x07 "v128.load8_splat" Load(1);
    0x08 "v128.load16_splat" Load(2);
    0x09 "v128.load32_splat" Load(4);
    0x0a "v128.load64_splat" Load(8);
    0x0b "v128.store" Store;
    0x0c "v128.const" Const;
    0x0d "i8x16.shuffle" Shuffle;
    0x0e "i8x16.swizzle" Binary;
    0x0f "i8x16.splat" Splat(I32);
    0x10 "i16x8.splat" Splat(I32);
    0x11 "i32x4.splat" Splat(I32);
    0x12 "i64x2.splat" Splat(I64);
    0x13 "f32x4.splat" Splat(F32);
    0x14 "f64x2.splat" Splat(F64);
    0x15 "i8x16.extract_lane_s" Extract(I32, 16);
    0x16 "i8x16.extract_lane_u" Extract(I32, 16);
    0x17 "i8x16.replace_lane" Replace(I32, 16);
    0x18 "i16x8.extract_lane_s" Extract(I32, 8);
    0x19 "i16x8.extract_lane_u" Extract(I32, 8);
    0x1a "i16x8.replace_lane" Replace(I32, 8);
    0x1b "i32x4.extract_lane" Extract(I32, 4);
    0x1c "i32x4.replace_lane" Replace(I32, 4);
    0x1d "i64x2.extract_lane" Extract(I64, 2);
    0x1e "i64x2.replace_lane" Replace(I64, 2);
    0x1f "f32x4.extract_lane" Extract(F32, 4);
    0x20 "f32x4.replace_lane" Replace(F32, 4);
    0x21 "f64x2.extract_lane" Extract(F64, 2);
    0x22 "f64x2.replace_lane" Replace(F64, 2);
    0x23 "i8x16.eq" Binary;
    0x24 "i8x16.ne" Binary;
    0x25 "i8x16.lt_s" Binary;
    0x26 "i8x16.lt_u" Binary;
    0x27 "i8x16.gt_s" Binary;
    0x28 "i8x16.gt_u" Binary;
    0x29 "i8x16.le_s" Binary;
    0x2a "i8x16.le_u" Binary;
    0x2b "i8x16.ge_s" Binary;
    0x2c "i8x16.ge_u" Binary;
    0x2d "i16x8.eq" Binary;
    0x2e "i16x8.ne" Binary;
    0x2f "i16x8.lt_s" Binary;
    0x30 "i16x8.lt_u" Binary;
    0x31 "i16x8.gt_s" Binary;
    0x32 "i16x8.gt_u" Binary;
    0x33 "i16x8.le_s" Binary;
    0x34 "i16x8.le_u" Binary;
    0x35 "i16x8.ge_s" Binary;
    0x36 "i16x8.ge_u" Binary;
    0x37 "i32x4.eq" Binary;
    0x38 "i32x4.ne" Binary;
    0x39 "i32x4.lt_s" Binary;
    0x3a "i32x4.lt_u" Binary;
    0x3b "i32x4.gt_s" Binary;
    0x3c "i32x4.gt_u" Binary;
    0x3d "i32x4.le_s" Binary;
    0x3e "i32x4.le_u" Binary;
    0x3f "i32x4.ge_s" Binary;
    0x40 "i32x4.ge_u" Binary;
    0x41 "f32x4.eq" Binary;
    0x42 "f32x4.ne" Binary;
    0x43 "f32x4.lt" Binary;
    0x44 "f32x4.gt" Binary;
    0x45 "f32x4.le" Binary;
    0x46 "f32x4.ge" Binary;
    0x47 "f64x2.eq" Binary;
    0x48 "f64x2.ne" Binary;
    0x49 "f64x2.lt" Binary;
    0x4a "f64x2.gt" Binary;
    0x4b "f64x2.le" Binary;
    0x4c "f64x2.ge" Binary;
    0x4d "v128.not" Unary;
    0x4e "v128.and" Binary;
    0x4f "v128.andnot" Binary;
    0x50 "v128.or" Binary;
    0x51 "v128.xor" Binary;
    0x52 "v128.bitselect" Ternary;
    0x53 "v128.any_true" Test;
    0x54 "v128.load8_lane" LoadLane(1);
    0x55 "v128.load16_lane" LoadLane(2);
    0x56 "v128.load32_lane" LoadLane(4);
    0x57 "v128.load64_lane" LoadLane(8);
    0x58 "v128.store8_lane" StoreLane(1);
    0x59 "v128.store16_lane" StoreLane(2);
    0x5a "v128.store32_lane" StoreLane(4);
    0x5b "v128.store64_lane" StoreLane(8);
    0x5c "v128.load32_zero" Load(4);
    0x5d "v128.load64_zero" Load(8);
    0x5e "f32x4.demote_f64x2_zero" Unary;
    0x5f "f64x2.promote_low_f32x4" Unary;
    0x60 "i8x16.abs" Unary;
    0x61 "i8x16.neg" Unary;
    0x62 "i8x16.popcnt" Unary;
    0x63 "i8x16.all_true" Test;
    0x64 "i8x16.bitmask" Test;
    0x65 "i8x16.narrow_i16x8_s" Binary;
    0x66 "i8x16.narrow_i16x8_u" Binary;
    0x67 "f32x4.ceil" Unary;
    0x68 "f32x4.floor" Unary;
    0x69 "f32x4.trunc" Unary;
    0x6a "f32x4.nearest" Unary;
    0x6b "i8x16.shl" Shift;
    0x6c "i8x16.shr_s" Shift;
    0x6d "i8x16.shr_u" Shift;
    0x6e "i8x16.add" Binary;
    0x6f "i8x16.add_sat_s" Binary;
    0x70 "i8x16.add_sat_u" Binary;
    0x71 "i8x16.sub" Binary;
    0x72 "i8x16.sub_sat_s" Binary;
    0x73 "i8x16.sub_sat_u" Binary;
    0x74 "f64x2.ceil" Unary;
    0x75 "f64x2.floor" Unary;
    0x76 "i8x16.min_s" Binary;
    0x77 "i8x16.min_u" Binary;
    0x78 "i8x16.max_s" Binary;
    0x79 "i8x16.max_u" Binary;
    0x7a "f64x2.trunc" Unary;
    0x7b "i8x16.avgr_u" Binary;
    0x7c "i16x8.extadd_pairwise_i8x16_s" Unary;
    0x7d "i16x8.extadd_pairwise_i8x16_u" Unary;
    0x7e "i32x4.extadd_pairwise_i16x8_s" Unary;
    0x7f "i32x4.extadd_pairwise_i16x8_u" Unary;
    0x80 "i16x8.abs" Unary;
    0x81 "i16x8.neg" Unary;
    0x82 "i16x8.q15mulr_sat_s" Binary;
    0x83 "i16x8.all_true" Test;
    0x84 "i16x8.bitmask" Test;
    0x85 "i16x8.narrow_i32x4_s" Binary;
    0x86 "i16x8.narrow_i32x4_u" Binary;
    0x87 "i16x8.extend_low_i8x16_s" Unary;
    0x88 "i16x8.extend_high_i8x16_s" Unary;
    0x89 "i16x8.extend_low_i8x16_u" Unary;
    0x8a "i16x8.extend_high_i8x16_u" Unary;
    0x8b "i16x8.shl" Shift;
    0x8c "i16x8.shr_s" Shift;
    0x8d "i16x8.shr_u" Shift;
    0x8e "i16x8.add" Binary;
    0x8f "i16x8.add_sat_s" Binary;
    0x90 "i16x8.add_sat_u" Binary;
    0x91 "i16x8.sub" Binary;
    0x92 "i16x8.sub_sat_s" Binary;
    0x93 "i16x8.sub_sat_u" Binary;
    0x94 "f64x2.nearest" Unary;
    0x95 "i16x8.mul" Binary;
    0x96 "i16x8.min_s" Binary;
    0x97 "i16x8.min_u" Binary;
    0x98 "i16x8.max_s" Binary;
    0x99 "i16x8.max_u" Binary;
    0x9b "i16x8.avgr_u" Binary;
    0x9c "i16x8.extmul_low_i8x16_s" Binary;
    0x9d "i16x8.extmul_high_i8x16_s" Binary;
    0x9e "i16x8.extmul_low_i8x16_u" Binary;
    0x9f "i16x8.extmul_high_i8x16_u" Binary;
    0xa0 "i32x4.abs" Unary;
    0xa1 "i32x4.neg" Unary;
    0xa3 "i32x4.all_true" Test;
    0xa4 "i32x4.bitmask" Test;
    0xa7 "i32x4.extend_low_i16x8_s" Unary;
    0xa8 "i32x4.extend_high_i16x8_s" Unary;
    0xa9 "i32x4.extend_low_i16x8_u" Unary;
    0xaa "i32x4.extend_high_i16x8_u" Unary;
    0xab "i32x4.shl" Shift;
    0xac "i32x4.shr_s" Shift;
    0xad "i32x4.shr_u" Shift;
    0xae "i32x4.add" Binary;
    0xb1 "i32x4.sub" Binary;
    0xb5 "i32x4.mul" Binary;
    0xb6 "i32x4.min_s" Binary;
    0xb7 "i32x4.min_u" Binary;
    0xb8 "i32x4.max_s" Binary;
    0xb9 "i32x4.max_u" Binary;
    0xba "i32x4.dot_i16x8_s" Binary;
    0xbc "i32x4.extmul_low_i16x8_s" Binary;
    0xbd "i32x4.extmul_high_i16x8_s" Binary;
    0xbe "i32x4.extmul_low_i16x8_u" Binary;
    0xbf "i32x4.extmul_high_i16x8_u" Binary;
    0xc0 "i64x2.abs" Unary;
    0xc1 "i64x2.neg" Unary;
    0xc3 "i64x2.all_true" Test;
    0xc4 "i64x2.bitmask" Test;
    0xc7 "i64x2.extend_low_i32x4_s" Unary;
    0xc8 "i64x2.extend_high_i32x4_s" Unary;
    0xc9 "i64x2.extend_low_i32x4_u" Unary;
    0xca "i64x2.extend_high_i32x4_u" Unary;
    0xcb "i64x2.shl" Shift;
    0xcc "i64x2.shr_s" Shift;
    0xcd "i64x2.shr_u" Shift;
    0xce "i64x2.add" Binary;
    0xd1 "i64x2.sub" Binary;
    0xd5 "i64x2.mul" Binary;
    0xd6 "i64x2.eq" Binary;
    0xd7 "i64x2.ne" Binary;
    0xd8 "i64x2.lt_s" Binary;
    0xd9 "i64x2.gt_s" Binary;
    0xda "i64x2.le_s" Binary;
    0xdb "i64x2.ge_s" Binary;
    0xdc "i64x2.extmul_low_i32x4_s" Binary;
    0xdd "i64x2.extmul_high_i32x4_s" Binary;
    0xde "i64x2.extmul_low_i32x4_u" Binary;
    0xdf "i64x2.extmul_high_i32x4_u" Binary;
    0xe0 "f32x4.abs" Unary;
    0xe1 "f32x4.neg" Unary;
    0xe3 "f32x4.sqrt" Unary;
    0xe4 "f32x4.add" Binary;
    0xe5 "f32x4.sub" Binary;
    0xe6 "f32x4.mul" Binary;
    0xe7 "f32x4.div" Binary;
    0xe8 "f32x4.min" Binary;
    0xe9 "f32x4.max" Binary;
    0xea "f32x4.pmin" Binary;
    0xeb "f32x4.pmax" Binary;
    0xec "f64x2.abs" Unary;
    0xed "f64x2.neg" Unary;
    0xef "f64x2.sqrt" Unary;
    0xf0 "f64x2.add" Binary;
    0xf1 "f64x2.sub" Binary;
    0xf2 "f64x2.mul" Binary;
    0xf3 "f64x2.div" Binary;
    0xf4 "f64x2.min" Binary;
    0xf5 "f64x2.max" Binary;
    0xf6 "f64x2.pmin" Binary;
    0xf7 "f64x2.pmax" Binary;
    0xf8 "i32x4.trunc_sat_f32x4_s" Unary;
    0xf9 "i32x4.trunc_sat_f32x4_u" Unary;
    0xfa "f32x4.convert_i32x4_s" Unary;
    0xfb "f32x4.convert_i32x4_u" Unary;
    0xfc "i32x4.trunc_sat_f64x2_s_zero" Unary;
    0xfd "i32x4.trunc_sat_f64x2_u_zero" Unary;
    0xfe "f64x2.convert_low_i32x4_s" Unary;
    0xff "f64x2.convert_low_i32x4_u" Unary;
    // Relaxed SIMD (WebAssembly 3.0).
    0x100 "i8x16.relaxed_swizzle" Binary;
    0x101 "i32x4.relaxed_trunc_f32x4_s" Unary;
    0x102 "i32x4.relaxed_trunc_f32x4_u" Unary;
    0x103 "i32x4.relaxed_trunc_f64x2_s_zero" Unary;
    0x104 "i32x4.relaxed_trunc_f64x2_u_zero" Unary;
    0x105 "f32x4.relaxed_madd" Ternary;
    0x106 "f32x4.relaxed_nmadd" Ternary;
    0x107 "f64x2.relaxed_madd" Ternary;
    0x108 "f64x2.relaxed_nmadd" Ternary;
    0x109 "i8x16.relaxed_laneselect" Ternary;
    0x10a "i16x8.relaxed_laneselect" Ternary;
    0x10b "i32x4.relaxed_laneselect" Ternary;
    0x10c "i64x2.relaxed_laneselect" Ternary;
    0x10d "f32x4.relaxed_min" Binary;
    0x10e "f32x4.relaxed_max" Binary;
    0x10f "f64x2.relaxed_min" Binary;
    0x110 "f64x2.relaxed_max" Binary;
    0x111 "i16x8.relaxed_q15mulr_s" Binary;
    0x112 "i16x8.relaxed_dot_i8x16_i7x16_s" Binary;
    0x113 "i32x4.relaxed_dot_i8x16_i7x16_add_s" Ternary;
};

/// The instruction with this sub-opcode, if there is one.
pub fn simd_op(code: u32) -> Option<&'static SimdOp> {
    let code = u16::try_from(code).ok()?;
    SIMD_OPS
        .binary_search_by_key(&code, |o| o.code)
        .ok()
        .map(|i| &SIMD_OPS[i])
}

pub fn simd_by_name(name: &str) -> Option<&'static SimdOp> {
    SIMD_OPS.iter().find(|o| o.name == name)
}

/// The name of the instruction with this sub-opcode ("?" if none).
pub fn simd_name(code: u16) -> &'static str {
    simd_op(code as u32).map_or("?", |o| o.name)
}

// ---------------------------------------------------------------- lanes

/// Lane `i` of a vector with `w`-bit lanes, zero-extended.
pub fn lane(v: &V128, w: u32, i: usize) -> u64 {
    let b = (w / 8) as usize;
    let mut x = [0u8; 8];
    x[..b].copy_from_slice(&v[i * b..i * b + b]);
    u64::from_le_bytes(x)
}

/// Sign-extends the low `w` bits.
fn sx(x: u64, w: u32) -> i64 {
    ((x << (64 - w)) as i64) >> (64 - w)
}

/// A vector of `w`-bit lanes, lane `i` being the low bits of `f(i)`.
pub fn build(w: u32, mut f: impl FnMut(usize) -> u64) -> V128 {
    let b = (w / 8) as usize;
    let mut o = [0u8; 16];
    for i in 0..16 / b {
        o[i * b..i * b + b].copy_from_slice(&f(i).to_le_bytes()[..b]);
    }
    o
}

fn lanes(w: u32) -> usize {
    (128 / w) as usize
}

fn sat_s(x: i64, w: u32) -> u64 {
    let (lo, hi) = (-(1i64 << (w - 1)), (1i64 << (w - 1)) - 1);
    x.clamp(lo, hi) as u64
}

fn sat_u(x: i64, w: u32) -> u64 {
    x.clamp(0, (1i64 << w) - 1) as u64
}

/// A scalar numeric instruction on one lane (floats keep exact scalar semantics).
fn scalar(op: u8, args: &[Value]) -> Value {
    let mut s: Vec<Value> = args.to_vec();
    exec_num(&mut s, op).expect("these scalar operations never trap");
    s[0]
}

fn f32_lanes(a: &V128, op: u8) -> V128 {
    build(32, |i| {
        match scalar(op, &[Value::F32(lane(a, 32, i) as u32)]) {
            Value::F32(r) => r as u64,
            _ => unreachable!(),
        }
    })
}

fn f64_lanes(a: &V128, op: u8) -> V128 {
    build(64, |i| match scalar(op, &[Value::F64(lane(a, 64, i))]) {
        Value::F64(r) => r,
        _ => unreachable!(),
    })
}

/// Binary float op lane by lane; comparisons (which give an i32) become lane masks.
fn f_binary(a: &V128, b: &V128, w: u32, op: u8) -> V128 {
    build(w, |i| {
        let (x, y) = (lane(a, w, i), lane(b, w, i));
        let args = if w == 32 {
            [Value::F32(x as u32), Value::F32(y as u32)]
        } else {
            [Value::F64(x), Value::F64(y)]
        };
        match scalar(op, &args) {
            Value::F32(r) => r as u64,
            Value::F64(r) => r,
            Value::I32(c) => {
                if c != 0 {
                    u64::MAX
                } else {
                    0
                }
            }
            _ => unreachable!(),
        }
    })
}

/// Integer comparison `k` (eq ne lt_s lt_u gt_s gt_u le_s le_u ge_s ge_u).
fn icmp(a: &V128, b: &V128, w: u32, k: u8) -> V128 {
    build(w, |i| {
        let (x, y) = (lane(a, w, i), lane(b, w, i));
        let (xs, ys) = (sx(x, w), sx(y, w));
        let r = match k {
            0 => x == y,
            1 => x != y,
            2 => xs < ys,
            3 => x < y,
            4 => xs > ys,
            5 => x > y,
            6 => xs <= ys,
            7 => x <= y,
            8 => xs >= ys,
            _ => x >= y,
        };
        if r {
            u64::MAX
        } else {
            0
        }
    })
}

fn pop(s: &mut Vec<Value>) -> Value {
    s.pop().expect("validated: operand stack underflow")
}

pub fn pop_v128(s: &mut Vec<Value>) -> V128 {
    match pop(s) {
        Value::V128(v) => v,
        v => unreachable!("validated: expected v128, got {v}"),
    }
}

/// `*.splat`: a vector with every lane `v`.
pub fn splat(op: u16, v: Value) -> V128 {
    let (w, x) = match (op, v) {
        (0x0f, Value::I32(x)) => (8, x as u32 as u64),
        (0x10, Value::I32(x)) => (16, x as u32 as u64),
        (0x11, Value::I32(x)) => (32, x as u32 as u64),
        (0x12, Value::I64(x)) => (64, x as u64),
        (0x13, Value::F32(x)) => (32, x as u64),
        (0x14, Value::F64(x)) => (64, x),
        _ => unreachable!("validated splat"),
    };
    build(w, |_| x)
}

/// `*.extract_lane`.
pub fn extract(op: u16, v: &V128, i: usize) -> Value {
    match op {
        0x15 => Value::I32(sx(lane(v, 8, i), 8) as i32),
        0x16 => Value::I32(lane(v, 8, i) as i32),
        0x18 => Value::I32(sx(lane(v, 16, i), 16) as i32),
        0x19 => Value::I32(lane(v, 16, i) as i32),
        0x1b => Value::I32(lane(v, 32, i) as u32 as i32),
        0x1d => Value::I64(lane(v, 64, i) as i64),
        0x1f => Value::F32(lane(v, 32, i) as u32),
        _ => Value::F64(lane(v, 64, i)),
    }
}

/// `*.replace_lane`.
pub fn replace(op: u16, v: &V128, i: usize, x: Value) -> V128 {
    let (w, bits) = match (op, x) {
        (0x17, Value::I32(x)) => (8, x as u32 as u64),
        (0x1a, Value::I32(x)) => (16, x as u32 as u64),
        (0x1c, Value::I32(x)) => (32, x as u32 as u64),
        (0x1e, Value::I64(x)) => (64, x as u64),
        (0x20, Value::F32(x)) => (32, x as u64),
        (0x22, Value::F64(x)) => (64, x),
        _ => unreachable!("validated replace_lane"),
    };
    build(w, |j| if j == i { bits } else { lane(v, w, j) })
}

/// `i8x16.shuffle`: byte `i` of the result is byte `s[i]` of a‖b.
pub fn shuffle(a: &V128, b: &V128, s: &V128) -> V128 {
    core::array::from_fn(|i| {
        let k = s[i] as usize;
        if k < 16 {
            a[k]
        } else {
            b[k - 16]
        }
    })
}

/// The vector a SIMD load produces from the bytes it read.
pub fn load_value(op: u16, bytes: &[u8]) -> V128 {
    let at = |w: u32, i: usize| {
        let b = (w / 8) as usize;
        let mut x = [0u8; 8];
        x[..b].copy_from_slice(&bytes[i * b..i * b + b]);
        u64::from_le_bytes(x)
    };
    match op {
        0x00 => bytes.try_into().unwrap(),
        0x01 => build(16, |i| sx(at(8, i), 8) as u64),
        0x02 => build(16, |i| at(8, i)),
        0x03 => build(32, |i| sx(at(16, i), 16) as u64),
        0x04 => build(32, |i| at(16, i)),
        0x05 => build(64, |i| sx(at(32, i), 32) as u64),
        0x06 => build(64, |i| at(32, i)),
        0x07 => build(8, |_| at(8, 0)),
        0x08 => build(16, |_| at(16, 0)),
        0x09 => build(32, |_| at(32, 0)),
        0x0a => build(64, |_| at(64, 0)),
        0x5c => build(32, |i| if i == 0 { at(32, 0) } else { 0 }),
        _ => build(64, |i| if i == 0 { at(64, 0) } else { 0 }), // 0x5d
    }
}

/// Every instruction of kind Unary, Binary, Ternary, Test or Shift, on the operand stack.
pub fn exec_simd(s: &mut Vec<Value>, op: u16) {
    if op >= 0x100 {
        return relaxed(s, op);
    }
    let kind = simd_op(op as u32).expect("validated").kind;
    let op = op as u8;
    let r = match kind {
        Test => {
            let a = pop_v128(s);
            let r = test(op, &a);
            s.push(Value::I32(r));
            return;
        }
        Shift => {
            let n = match pop(s) {
                Value::I32(n) => n as u32,
                _ => unreachable!(),
            };
            let a = pop_v128(s);
            shift(op, &a, n)
        }
        Unary => {
            let a = pop_v128(s);
            unary(op, &a)
        }
        Binary => {
            let b = pop_v128(s);
            let a = pop_v128(s);
            binary(op, &a, &b)
        }
        Ternary => {
            let c = pop_v128(s);
            let b = pop_v128(s);
            let a = pop_v128(s);
            core::array::from_fn(|i| (a[i] & c[i]) | (b[i] & !c[i]))
        }
        _ => unreachable!("not a plain SIMD instruction"),
    };
    s.push(Value::V128(r));
}

/// Relaxed SIMD. The standard lets each of these pick among a few results;
/// Glass Wasm always picks the same one, the deterministic choice the spec
/// lists first: the plain SIMD instruction where there is one, multiply then
/// add (not fused) for madd, a bit select for laneselect, and signed bytes for
/// the dot products.
fn relaxed(s: &mut Vec<Value>, op: u16) {
    let r = match op {
        0x100 => {
            let b = pop_v128(s);
            let a = pop_v128(s);
            binary(0x0e, &a, &b) // i8x16.swizzle
        }
        0x101..=0x104 => {
            let a = pop_v128(s);
            unary([0xf8, 0xf9, 0xfc, 0xfd][(op - 0x101) as usize], &a)
        }
        0x105..=0x108 => {
            let c = pop_v128(s);
            let b = pop_v128(s);
            let a = pop_v128(s);
            let neg = op == 0x106 || op == 0x108;
            if op <= 0x106 {
                build(32, |i| {
                    let f = |v: &V128| f32::from_bits(lane(v, 32, i) as u32);
                    let p = f(&a) * f(&b);
                    (if neg { -p } else { p } + f(&c)).to_bits() as u64
                })
            } else {
                build(64, |i| {
                    let f = |v: &V128| f64::from_bits(lane(v, 64, i));
                    let p = f(&a) * f(&b);
                    (if neg { -p } else { p } + f(&c)).to_bits()
                })
            }
        }
        0x109..=0x10c => {
            let c = pop_v128(s);
            let b = pop_v128(s);
            let a = pop_v128(s);
            core::array::from_fn(|i| (a[i] & c[i]) | (b[i] & !c[i]))
        }
        0x10d..=0x111 => {
            let b = pop_v128(s);
            let a = pop_v128(s);
            binary(
                [0xe8, 0xe9, 0xf4, 0xf5, 0x82][(op - 0x10d) as usize],
                &a,
                &b,
            )
        }
        0x112 => {
            let b = pop_v128(s);
            let a = pop_v128(s);
            build(16, |i| dot_pair(&a, &b, i) as u16 as u64)
        }
        0x113 => {
            let c = pop_v128(s);
            let b = pop_v128(s);
            let a = pop_v128(s);
            build(32, |i| {
                let d = dot_pair(&a, &b, 2 * i) as i32 + dot_pair(&a, &b, 2 * i + 1) as i32;
                d.wrapping_add(lane(&c, 32, i) as u32 as i32) as u32 as u64
            })
        }
        _ => unreachable!("not a relaxed SIMD instruction"),
    };
    s.push(Value::V128(r));
}

/// Signed bytes 2i and 2i+1 of `a` times those of `b`, summed and wrapped to 16 bits.
fn dot_pair(a: &V128, b: &V128, i: usize) -> i16 {
    let m = |j: usize| (a[j] as i8 as i16).wrapping_mul(b[j] as i8 as i16);
    m(2 * i).wrapping_add(m(2 * i + 1))
}

fn test(op: u8, a: &V128) -> i32 {
    let all = |w: u32| (0..lanes(w)).all(|i| lane(a, w, i) != 0) as i32;
    let mask = |w: u32| {
        (0..lanes(w)).fold(0i32, |m, i| {
            m | (((lane(a, w, i) >> (w - 1)) & 1) as i32) << i
        })
    };
    match op {
        0x53 => a.iter().any(|&b| b != 0) as i32,
        0x63 => all(8),
        0x83 => all(16),
        0xa3 => all(32),
        0xc3 => all(64),
        0x64 => mask(8),
        0x84 => mask(16),
        0xa4 => mask(32),
        _ => mask(64), // 0xc4
    }
}

fn shift(op: u8, a: &V128, n: u32) -> V128 {
    let (w, k) = match op {
        0x6b..=0x6d => (8, op - 0x6b),
        0x8b..=0x8d => (16, op - 0x8b),
        0xab..=0xad => (32, op - 0xab),
        _ => (64, op - 0xcb),
    };
    let n = n % w;
    build(w, |i| {
        let x = lane(a, w, i);
        match k {
            0 => x << n,
            1 => (sx(x, w) >> n) as u64,
            _ => x >> n,
        }
    })
}

fn unary(op: u8, a: &V128) -> V128 {
    let ext = |from: u32, high: bool, signed: bool| {
        let base = if high { lanes(from) / 2 } else { 0 };
        build(from * 2, |i| {
            let x = lane(a, from, base + i);
            if signed {
                sx(x, from) as u64
            } else {
                x
            }
        })
    };
    let pairwise = |from: u32, signed: bool| {
        build(from * 2, |i| {
            let (x, y) = (lane(a, from, 2 * i), lane(a, from, 2 * i + 1));
            if signed {
                (sx(x, from) + sx(y, from)) as u64
            } else {
                x + y
            }
        })
    };
    match op {
        0x4d => core::array::from_fn(|i| !a[i]),
        0x5e => build(32, |i| {
            if i < 2 {
                crate::float::demote(lane(a, 64, i)) as u64
            } else {
                0
            }
        }),
        0x5f => build(64, |i| crate::float::promote(lane(a, 32, i) as u32)),
        0x60 | 0x80 | 0xa0 | 0xc0 => {
            let w = [8, 16, 32, 64][((op - 0x60) / 0x20) as usize];
            build(w, |i| sx(lane(a, w, i), w).unsigned_abs())
        }
        0x61 | 0x81 | 0xa1 | 0xc1 => {
            let w = [8, 16, 32, 64][((op - 0x61) / 0x20) as usize];
            build(w, |i| lane(a, w, i).wrapping_neg())
        }
        0x62 => core::array::from_fn(|i| a[i].count_ones() as u8),
        0x67 => f32_lanes(a, 0x8d),
        0x68 => f32_lanes(a, 0x8e),
        0x69 => f32_lanes(a, 0x8f),
        0x6a => f32_lanes(a, 0x90),
        0x74 => f64_lanes(a, 0x9b),
        0x75 => f64_lanes(a, 0x9c),
        0x7a => f64_lanes(a, 0x9d),
        0x94 => f64_lanes(a, 0x9e),
        0x7c => pairwise(8, true),
        0x7d => pairwise(8, false),
        0x7e => pairwise(16, true),
        0x7f => pairwise(16, false),
        0x87 => ext(8, false, true),
        0x88 => ext(8, true, true),
        0x89 => ext(8, false, false),
        0x8a => ext(8, true, false),
        0xa7 => ext(16, false, true),
        0xa8 => ext(16, true, true),
        0xa9 => ext(16, false, false),
        0xaa => ext(16, true, false),
        0xc7 => ext(32, false, true),
        0xc8 => ext(32, true, true),
        0xc9 => ext(32, false, false),
        0xca => ext(32, true, false),
        0xe0 => f32_lanes(a, 0x8b),
        0xe1 => f32_lanes(a, 0x8c),
        0xe3 => f32_lanes(a, 0x91),
        0xec => f64_lanes(a, 0x99),
        0xed => f64_lanes(a, 0x9a),
        0xef => f64_lanes(a, 0x9f),
        0xf8 | 0xf9 => {
            let sub = op - 0xf8; // i32.trunc_sat_f32_s / _u
            build(32, |i| trunc_sat(sub, Value::F32(lane(a, 32, i) as u32)))
        }
        0xfc | 0xfd => {
            let sub = op - 0xfc + 2; // i32.trunc_sat_f64_s / _u
            build(32, |i| {
                if i < 2 {
                    trunc_sat(sub, Value::F64(lane(a, 64, i)))
                } else {
                    0
                }
            })
        }
        0xfa | 0xfb => {
            let sop = if op == 0xfa { 0xb2 } else { 0xb3 }; // f32.convert_i32_s / _u
            build(32, |i| {
                match scalar(sop, &[Value::I32(lane(a, 32, i) as i32)]) {
                    Value::F32(r) => r as u64,
                    _ => unreachable!(),
                }
            })
        }
        _ => {
            // 0xfe, 0xff: f64x2.convert_low_i32x4_s / _u
            let sop = if op == 0xfe { 0xb7 } else { 0xb8 };
            build(64, |i| {
                match scalar(sop, &[Value::I32(lane(a, 32, i) as i32)]) {
                    Value::F64(r) => r,
                    _ => unreachable!(),
                }
            })
        }
    }
}

fn trunc_sat(sub: u8, v: Value) -> u64 {
    let mut s = vec![v];
    crate::exec::exec_trunc_sat(&mut s, sub);
    match s[0] {
        Value::I32(r) => r as u32 as u64,
        _ => unreachable!(),
    }
}

fn binary(op: u8, a: &V128, b: &V128) -> V128 {
    let int = |w: u32, f: &dyn Fn(u64, u64) -> u64| build(w, |i| f(lane(a, w, i), lane(b, w, i)));
    let narrow = |from: u32, signed: bool| {
        let n = lanes(from);
        build(from / 2, |i| {
            let x = if i < n {
                lane(a, from, i)
            } else {
                lane(b, from, i - n)
            };
            let x = sx(x, from);
            if signed {
                sat_s(x, from / 2)
            } else {
                sat_u(x, from / 2)
            }
        })
    };
    let extmul = |from: u32, high: bool, signed: bool| {
        let base = if high { lanes(from) / 2 } else { 0 };
        build(from * 2, |i| {
            let (x, y) = (lane(a, from, base + i), lane(b, from, base + i));
            if signed {
                (sx(x, from).wrapping_mul(sx(y, from))) as u64
            } else {
                x.wrapping_mul(y)
            }
        })
    };
    // min_s min_u max_s max_u
    let minmax = |w: u32, k: u8| {
        int(w, &|x, y| {
            let (xs, ys) = (sx(x, w), sx(y, w));
            match k {
                0 => {
                    if xs < ys {
                        x
                    } else {
                        y
                    }
                }
                1 => x.min(y),
                2 => {
                    if xs > ys {
                        x
                    } else {
                        y
                    }
                }
                _ => x.max(y),
            }
        })
    };
    match op {
        0x0e => core::array::from_fn(|i| {
            let k = b[i] as usize;
            if k < 16 {
                a[k]
            } else {
                0
            }
        }),
        0x23..=0x2c => icmp(a, b, 8, op - 0x23),
        0x2d..=0x36 => icmp(a, b, 16, op - 0x2d),
        0x37..=0x40 => icmp(a, b, 32, op - 0x37),
        0xd6..=0xdb => icmp(a, b, 64, [0, 1, 2, 4, 6, 8][(op - 0xd6) as usize]),
        0x41..=0x46 => f_binary(a, b, 32, 0x5b + (op - 0x41)),
        0x47..=0x4c => f_binary(a, b, 64, 0x61 + (op - 0x47)),
        0x4e => core::array::from_fn(|i| a[i] & b[i]),
        0x4f => core::array::from_fn(|i| a[i] & !b[i]),
        0x50 => core::array::from_fn(|i| a[i] | b[i]),
        0x51 => core::array::from_fn(|i| a[i] ^ b[i]),
        0x65 => narrow(16, true),
        0x66 => narrow(16, false),
        0x85 => narrow(32, true),
        0x86 => narrow(32, false),
        0x6e => int(8, &|x, y| x.wrapping_add(y)),
        0x8e => int(16, &|x, y| x.wrapping_add(y)),
        0xae => int(32, &|x, y| x.wrapping_add(y)),
        0xce => int(64, &|x, y| x.wrapping_add(y)),
        0x71 => int(8, &|x, y| x.wrapping_sub(y)),
        0x91 => int(16, &|x, y| x.wrapping_sub(y)),
        0xb1 => int(32, &|x, y| x.wrapping_sub(y)),
        0xd1 => int(64, &|x, y| x.wrapping_sub(y)),
        0x6f => int(8, &|x, y| sat_s(sx(x, 8) + sx(y, 8), 8)),
        0x70 => int(8, &|x, y| sat_u(x as i64 + y as i64, 8)),
        0x72 => int(8, &|x, y| sat_s(sx(x, 8) - sx(y, 8), 8)),
        0x73 => int(8, &|x, y| sat_u(x as i64 - y as i64, 8)),
        0x8f => int(16, &|x, y| sat_s(sx(x, 16) + sx(y, 16), 16)),
        0x90 => int(16, &|x, y| sat_u(x as i64 + y as i64, 16)),
        0x92 => int(16, &|x, y| sat_s(sx(x, 16) - sx(y, 16), 16)),
        0x93 => int(16, &|x, y| sat_u(x as i64 - y as i64, 16)),
        0x76..=0x79 => minmax(8, op - 0x76),
        0x96..=0x99 => minmax(16, op - 0x96),
        0xb6..=0xb9 => minmax(32, op - 0xb6),
        0x7b => int(8, &|x, y| (x + y).div_ceil(2)),
        0x9b => int(16, &|x, y| (x + y).div_ceil(2)),
        0x82 => int(16, &|x, y| {
            sat_s((sx(x, 16) * sx(y, 16) + 0x4000) >> 15, 16)
        }),
        0x95 => int(16, &|x, y| x.wrapping_mul(y)),
        0xb5 => int(32, &|x, y| x.wrapping_mul(y)),
        0xd5 => int(64, &|x, y| x.wrapping_mul(y)),
        0x9c => extmul(8, false, true),
        0x9d => extmul(8, true, true),
        0x9e => extmul(8, false, false),
        0x9f => extmul(8, true, false),
        0xbc => extmul(16, false, true),
        0xbd => extmul(16, true, true),
        0xbe => extmul(16, false, false),
        0xbf => extmul(16, true, false),
        0xdc => extmul(32, false, true),
        0xdd => extmul(32, true, true),
        0xde => extmul(32, false, false),
        0xdf => extmul(32, true, false),
        0xba => build(32, |i| {
            let p = |k: usize| sx(lane(a, 16, k), 16) * sx(lane(b, 16, k), 16);
            p(2 * i).wrapping_add(p(2 * i + 1)) as u64
        }),
        0xe4..=0xe9 => f_binary(a, b, 32, 0x92 + (op - 0xe4)),
        0xf0..=0xf5 => f_binary(a, b, 64, 0xa0 + (op - 0xf0)),
        // pmin: b < a ? b : a; pmax: a < b ? b : a (no NaN handling: a plain select).
        0xea | 0xeb | 0xf6 | 0xf7 => {
            let (w, lt) = if op <= 0xeb { (32, 0x5d) } else { (64, 0x63) };
            let max = op == 0xeb || op == 0xf7;
            let less = f_binary(if max { a } else { b }, if max { b } else { a }, w, lt);
            build(w, |i| {
                if lane(&less, w, i) != 0 {
                    lane(b, w, i)
                } else {
                    lane(a, w, i)
                }
            })
        }
        _ => unreachable!("not a binary SIMD instruction: {op:#x}"),
    }
}

/// One SIMD instruction on an operand stack; `mem` is linear memory for the
/// loads and stores. Returns the memory access made (address, bytes, store?),
/// for the debugger. Shared by the interpreter and the JIT's helper.
pub fn exec_instr(
    ins: &Instr,
    stack: &mut Vec<Value>,
    mem: Option<&mut [u8]>,
) -> Result<Option<(u64, u32, bool)>, Trap> {
    match ins {
        Instr::V128Const(b) => stack.push(Value::V128(*b)),
        Instr::Shuffle(lanes) => {
            let b = pop_v128(stack);
            let a = pop_v128(stack);
            stack.push(Value::V128(shuffle(&a, &b, lanes)));
        }
        Instr::SimdLane(op, l) => {
            let l = *l as usize;
            let r = match simd_op(*op as u32).unwrap().kind {
                Kind::Extract(..) => {
                    let v = pop_v128(stack);
                    extract(*op, &v, l)
                }
                _ => {
                    let x = pop(stack);
                    let v = pop_v128(stack);
                    Value::V128(replace(*op, &v, l, x))
                }
            };
            stack.push(r);
        }
        Instr::Simd(op) => match simd_op(*op as u32).unwrap().kind {
            Kind::Splat(_) => {
                let x = pop(stack);
                stack.push(Value::V128(splat(*op, x)));
            }
            _ => exec_simd(stack, *op),
        },
        Instr::SimdMem(op, arg) => {
            let mem = mem.expect("validated: a memory");
            return match simd_op(*op as u32).unwrap().kind {
                Kind::Load(n) => {
                    let addr = crate::exec::addr_of(stack.pop().unwrap());
                    let r = range(mem.len(), addr, arg.offset, n as usize)?;
                    stack.push(Value::V128(load_value(*op, &mem[r])));
                    Ok(Some((addr.wrapping_add(arg.offset), n, false)))
                }
                _ => {
                    let v = pop_v128(stack);
                    let addr = crate::exec::addr_of(stack.pop().unwrap());
                    let r = range(mem.len(), addr, arg.offset, 16)?;
                    mem[r].copy_from_slice(&v);
                    Ok(Some((addr.wrapping_add(arg.offset), 16, true)))
                }
            };
        }
        Instr::SimdMemLane(op, arg, l) => {
            let mem = mem.expect("validated: a memory");
            let v = pop_v128(stack);
            let addr = crate::exec::addr_of(stack.pop().unwrap());
            let (n, is_store) = match simd_op(*op as u32).unwrap().kind {
                Kind::LoadLane(n) => (n as usize, false),
                Kind::StoreLane(n) => (n as usize, true),
                _ => unreachable!(),
            };
            let r = range(mem.len(), addr, arg.offset, n)?;
            let at = *l as usize * n;
            if is_store {
                mem[r].copy_from_slice(&v[at..at + n]);
            } else {
                let mut v = v;
                v[at..at + n].copy_from_slice(&mem[r]);
                stack.push(Value::V128(v));
            }
            return Ok(Some((addr.wrapping_add(arg.offset), n as u32, is_store)));
        }
        _ => unreachable!("not a SIMD instruction"),
    }
    Ok(None)
}

/// Operands taken and results left by a SIMD instruction.
pub fn arity(ins: &Instr) -> (usize, usize) {
    match ins {
        Instr::V128Const(_) => (0, 1),
        Instr::Shuffle(_) => (2, 1),
        Instr::SimdLane(op, _)
        | Instr::SimdMem(op, _)
        | Instr::SimdMemLane(op, ..)
        | Instr::Simd(op) => match simd_op(*op as u32).unwrap().kind {
            Load(_) | Extract(..) | Splat(_) | Unary | Test => (1, 1),
            Store | StoreLane(_) => (2, 0),
            Replace(..) | LoadLane(_) | Binary | Shift | Shuffle => (2, 1),
            Ternary => (3, 1),
            Const => (0, 1),
        },
        _ => unreachable!("not a SIMD instruction"),
    }
}

/// The types of a SIMD instruction's operands (for the JIT's helper, which reads them from slots).
pub fn operand_types(ins: &Instr) -> Vec<ValType> {
    match ins {
        Instr::V128Const(_) => vec![],
        Instr::Shuffle(_) => vec![V128, V128],
        Instr::SimdLane(op, _)
        | Instr::SimdMem(op, _)
        | Instr::SimdMemLane(op, ..)
        | Instr::Simd(op) => match simd_op(*op as u32).unwrap().kind {
            Load(_) => vec![I32],
            Store | LoadLane(_) | StoreLane(_) => vec![I32, V128],
            Extract(..) | Unary | Test => vec![V128],
            Replace(t, _) => vec![V128, t],
            Splat(t) => vec![t],
            Binary => vec![V128, V128],
            Shift => vec![V128, I32],
            Ternary => vec![V128, V128, V128],
            Shuffle | Const => unreachable!(),
        },
        _ => unreachable!("not a SIMD instruction"),
    }
}

/// `v128.const` written as lanes: `i8x16 …`, `i16x8 …`, `i32x4 …`, `i64x2 …`, `f32x4 …`, `f64x2 …`.
/// `lane` parses one lane's literal at the given width (floats as bits).
pub fn shape_width(shape: &str) -> Option<(u32, bool)> {
    Some(match shape {
        "i8x16" => (8, false),
        "i16x8" => (16, false),
        "i32x4" => (32, false),
        "i64x2" => (64, false),
        "f32x4" => (32, true),
        "f64x2" => (64, true),
        _ => return None,
    })
}

/// Text for a vector, as `i32x4` lanes in hex (the debugger and messages).
pub fn fmt_v128(v: &V128) -> String {
    let l: Vec<String> = (0..4)
        .map(|i| format!("0x{:08x}", lane(v, 32, i)))
        .collect();
    format!("i32x4 {}", l.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_names_are_unique() {
        assert!(SIMD_OPS.windows(2).all(|w| w[0].code < w[1].code));
        for o in SIMD_OPS {
            assert_eq!(simd_by_name(o.name).unwrap().code, o.code, "{}", o.name);
        }
        assert_eq!(SIMD_OPS.len(), 236 + 20); // SIMD and relaxed SIMD
    }

    #[test]
    fn lanes_are_little_endian() {
        let v = build(32, |i| i as u64 + 1);
        assert_eq!(v[0], 1);
        assert_eq!(v[4], 2);
        assert_eq!(lane(&v, 16, 2), 2);
        assert_eq!(extract(0x15, &build(8, |_| 0xff), 3), Value::I32(-1));
    }
}
