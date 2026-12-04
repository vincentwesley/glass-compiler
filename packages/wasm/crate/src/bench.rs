//! `glass-wasm bench [--json]`: the JIT against the interpreter on five small
//! programs (bench/*.wat). Each runs once on each engine (the interpreter, the
//! JIT, and the JIT by on-stack replacement only); the results must agree,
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

/// How a benchmark runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Interpreter,
    /// The JIT, compiling every function before its first call.
    Jit,
    /// The JIT, compiling only by on-stack replacement: a call starts in the
    /// interpreter and moves into compiled code once its loops are hot.
    Osr,
}

/// Runs one benchmark on an engine.
pub fn run(b: &Bench, engine: Engine) -> Result<Timing, String> {
    let m = crate::text::parse_module_text(b.src).map_err(|e| e.message)?;
    let mut r = Runner::new();
    #[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
    match engine {
        Engine::Interpreter => {}
        Engine::Jit => r.store.jit = Some(crate::jit::Jit::new(1)?),
        Engine::Osr => r.store.jit = Some(crate::jit::Jit::new(u32::MAX)?),
    }
    #[cfg(not(all(feature = "jit", target_arch = "x86_64", target_os = "linux")))]
    if engine != Engine::Interpreter {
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
