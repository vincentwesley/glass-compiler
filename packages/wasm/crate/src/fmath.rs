//! The float functions `core` lacks (they live in `std`, which calls the C maths
//! library): square root, truncation and the fractional part. With the `std`
//! feature these are `std`'s; without it they are done here in integer
//! arithmetic, correctly rounded, so the no_std build gives the same bits.

#[allow(unused_imports)]
use crate::prelude::*;
#[cfg(feature = "std")]
pub fn sqrt64(x: f64) -> f64 {
    x.sqrt()
}

#[cfg(feature = "std")]
pub fn trunc64(x: f64) -> f64 {
    x.trunc()
}

#[cfg(not(feature = "std"))]
pub fn sqrt64(x: f64) -> f64 {
    soft_sqrt64(x)
}

#[cfg(not(feature = "std"))]
pub fn trunc64(x: f64) -> f64 {
    soft_trunc64(x)
}

/// Square root of an f32: rounding the f64 square root again is exact, because
/// 53 bits is more than twice 24 + 2 (so no double-rounding error is possible).
pub fn sqrt32(x: f32) -> f32 {
    sqrt64(x as f64) as f32
}

pub fn fract64(x: f64) -> f64 {
    x - trunc64(x)
}

pub fn floor64(x: f64) -> f64 {
    let t = trunc64(x);
    if t > x {
        t - 1.0
    } else {
        t
    }
}

pub fn ceil64(x: f64) -> f64 {
    let t = trunc64(x);
    if t < x {
        t + 1.0
    } else {
        t
    }
}

/// Rounds to the nearest integer, ties to even (WebAssembly's `nearest`).
pub fn nearest64(x: f64) -> f64 {
    if x.is_nan() || x.abs() >= 4_503_599_627_370_496.0 {
        return x; // 2^52 and above are integers already; NaN and infinities stay
    }
    let t = trunc64(x);
    let d = (x - t).abs(); // exact
    let odd = trunc64(t * 0.5) != t * 0.5;
    let away = if x < 0.0 { t - 1.0 } else { t + 1.0 };
    if d > 0.5 || (d == 0.5 && odd) {
        away
    } else {
        t
    }
}

// The f32 forms go through f64: every f32 is exact as an f64 and every integer
// they round to is exact as an f32, so nothing is rounded twice.
pub fn trunc32(x: f32) -> f32 {
    trunc64(x as f64) as f32
}
pub fn floor32(x: f32) -> f32 {
    floor64(x as f64) as f32
}
pub fn ceil32(x: f32) -> f32 {
    ceil64(x as f64) as f32
}
pub fn nearest32(x: f32) -> f32 {
    nearest64(x as f64) as f32
}

/// Rounds toward zero by clearing the fraction bits.
pub fn soft_trunc64(x: f64) -> f64 {
    let b = x.to_bits();
    let e = ((b >> 52) & 0x7ff) as i32 - 1023;
    if e >= 52 {
        return x; // already an integer, or infinite, or NaN
    }
    if e < 0 {
        return f64::from_bits(b & (1 << 63)); // |x| < 1: a signed zero
    }
    f64::from_bits(b & !((1u64 << (52 - e)) - 1))
}

/// The integer square root of `n` and the remainder `n - r * r`, bit by bit.
fn isqrt(n: u128) -> (u128, u128) {
    let (mut x, mut r) = (n, 0u128);
    let mut bit = 1u128 << 126;
    while bit > n {
        bit >>= 2;
    }
    while bit != 0 {
        if x >= r + bit {
            x -= r + bit;
            r = (r >> 1) + bit;
        } else {
            r >>= 1;
        }
        bit >>= 2;
    }
    (r, x)
}

/// IEEE 754 square root, rounded to nearest even.
pub fn soft_sqrt64(x: f64) -> f64 {
    let b = x.to_bits();
    if x.is_nan() || x == 0.0 || x == f64::INFINITY {
        return x;
    }
    if b >> 63 != 0 {
        return f64::NAN;
    }
    // x = m * 2^(e - 52) with m a 53-bit integer (subnormals normalised).
    let mut e = ((b >> 52) & 0x7ff) as i64;
    let mut m = b & ((1 << 52) - 1);
    if e == 0 {
        e = 1;
        while m & (1 << 52) == 0 {
            m <<= 1;
            e -= 1;
        }
    } else {
        m |= 1 << 52;
    }
    e -= 1023;
    if e & 1 != 0 {
        m <<= 1;
        e -= 1;
    }
    // sqrt(m * 2^54) is in [2^53, 2^54): 53 bits and one more to round with.
    let (r, rem) = isqrt((m as u128) << 54);
    let mut r = r as u64;
    let guard = r & 1;
    r >>= 1;
    let mut exp = (e - 52 - 54) / 2 + 1 + 52;
    if guard == 1 && (rem != 0 || r & 1 == 1) {
        r += 1;
        if r == 1 << 53 {
            r >>= 1;
            exp += 1;
        }
    }
    f64::from_bits((((exp + 1023) as u64) << 52) | (r & ((1 << 52) - 1)))
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    #[test]
    fn soft_matches_std() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let specials = [
            0.0,
            -0.0,
            1.0,
            2.0,
            4.0,
            0.5,
            1e-310,
            5e-324,
            f64::MAX,
            f64::MIN_POSITIVE,
            1.5,
            -2.5,
            1e300,
            0.1,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -0.5,
            0.5,
            2.5,
            -2.5,
            3.5,
            -0.3,
            -0.7,
            0.49999999999999994,
            4503599627370495.5,
            -4503599627370495.5,
        ];
        let smalls: Vec<f64> = (0..100_000).map(|i| (i as f64 - 50_000.0) / 64.0).collect();
        let randoms: Vec<f64> = (0..200_000).map(|_| f64::from_bits(next())).collect();
        for x in specials.into_iter().chain(smalls).chain(randoms) {
            if x.is_nan() {
                assert!(soft_sqrt64(x).is_nan());
                continue;
            }
            let (a, b) = (soft_sqrt64(x), x.sqrt());
            assert!(
                a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
                "sqrt {x:e}: {a:e} vs {b:e}"
            );
            assert_eq!(
                soft_trunc64(x).to_bits(),
                x.trunc().to_bits(),
                "trunc {x:e}"
            );
            assert_eq!(floor64(x).to_bits(), x.floor().to_bits(), "floor {x:e}");
            assert_eq!(ceil64(x).to_bits(), x.ceil().to_bits(), "ceil {x:e}");
            assert_eq!(
                nearest64(x).to_bits(),
                x.round_ties_even().to_bits(),
                "nearest {x:e}"
            );
        }
        for _ in 0..100_000 {
            let x = f32::from_bits(next() as u32);
            if !x.is_nan() {
                assert_eq!(
                    nearest32(x).to_bits(),
                    x.round_ties_even().to_bits(),
                    "nearest32 {x:e}"
                );
                assert_eq!(floor32(x).to_bits(), x.floor().to_bits(), "floor32 {x:e}");
                assert_eq!(ceil32(x).to_bits(), x.ceil().to_bits(), "ceil32 {x:e}");
                let a = (soft_sqrt64(x as f64) as f32).to_bits();
                assert!(a == x.sqrt().to_bits() || x < 0.0, "sqrt32 {x:e}");
            }
        }
    }
}
