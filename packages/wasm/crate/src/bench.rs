//! `glass-wasm bench [--json]`: the JIT against the interpreter on five small
//! programs (bench/*.wat). Each runs once on each engine; the results must agree,
//! and the times are wall-clock on this machine.

use std::time::Instant;

use crate::module::Value;
use crate::runtime::ExternVal;
use crate::spec::Runner;

#[derive(Clone, Copy)]
pub struct Bench {
    pub name: &'static str,
    pub what: &'static str,
    pub src: &'static str,
    pub arg: i32,
}

pub const BENCHES: &[Bench] = &[
    Bench {
        name: "fib",
        what: "recursive Fibonacci of 30: calls and i32 arithmetic",
        src: include_str!("../bench/fib.wat"),
        arg: 30,
    },
    Bench {
        name: "loop",
        what: "an i64 checksum loop, 10 million times round",
        src: include_str!("../bench/loop.wat"),
        arg: 10_000_000,
    },
    Bench {
        name: "sieve",
        what: "the sieve of Eratosthenes below 2 million, in linear memory",
        src: include_str!("../bench/sieve.wat"),
        arg: 2_000_000,
    },
    Bench {
        name: "mandel",
        what: "Mandelbrot escape counts on a 200 by 200 grid: f64 arithmetic and comparisons",
        src: include_str!("../bench/mandel.wat"),
        arg: 200,
    },
    Bench {
        name: "simd",
        what:
            "64 KiB of bytes, sixteen at a time, 500 passes: v128 loads, stores and lane arithmetic",
        src: include_str!("../bench/simd.wat"),
        arg: 500,
    },
];

pub struct Timing {
    pub result: i32,
    pub seconds: f64,
}

/// Runs one benchmark on the interpreter (`jit` false) or with the JIT.
pub fn run(b: &Bench, jit: bool) -> Result<Timing, String> {
    let m = crate::text::parse_module_text(b.src).map_err(|e| e.message)?;
    let mut r = Runner::new();
    #[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
    if jit {
        r.store.jit = Some(crate::jit::Jit::new(1)?);
    }
    #[cfg(not(all(feature = "jit", target_arch = "x86_64", target_os = "linux")))]
    if jit {
        return Err("the JIT is only built for Linux on x86-64".into());
    }
    let inst = r.instantiate_module(&m)?;
    let Some(ExternVal::Func(f)) = inst.exports.get("run").copied() else {
        return Err("no run export".into());
    };
    let t0 = Instant::now();
    let out = r.store.invoke(f, &[Value::I32(b.arg)]).map_err(|t| t.0)?;
    let seconds = t0.elapsed().as_secs_f64();
    match out.first() {
        Some(Value::I32(v)) => Ok(Timing {
            result: *v,
            seconds,
        }),
        _ => Err("run returned no i32".into()),
    }
}
