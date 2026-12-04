# Glass Wasm

**A WebAssembly machine you can see through.** A WebAssembly virtual machine
written from scratch in Rust, with no dependencies: all of WebAssembly 3.0,
garbage collection included, and the threads proposal (shared memory, atomics,
wait and notify). It is compiled to
WebAssembly itself, so its debugger runs in your browser: the value stack, call
frames and their locals, open blocks, linear memory, the garbage-collected
heap and every thread are on show at every step.

**Try it:** https://vincentwesley.github.io/glass-compiler/wasm/

![Glass Wasm stepping through a recursive factorial: four frames deep, i64.mul selected](../../docs/screenshots/wasm-desktop-dark.png)

## Graded by the official testsuite

Glass Wasm runs the WebAssembly working group's own testsuite: every `.wast`
file in `test/core` of [WebAssembly/spec at tag `wg-3.0`](https://github.com/WebAssembly/spec/tree/wg-3.0/test/core)
and its subdirectories, a shallow git submodule at `packages/wasm/spec`.

**All 65,199 commands pass, in all 258 files**: every feature of
WebAssembly 3.0, garbage collection included (DECISIONS S36, S37, S38).

Threads are not part of 3.0, so they are graded by the threads proposal's own
testsuite: the 13 files of `test/core/threads` in
[WebAssembly/threads](https://github.com/WebAssembly/threads/tree/main/test/core/threads)
(a shallow submodule at `packages/wasm/threads`). **All 551 commands pass**:
every atomic instruction, `wait` and `notify`, and the scripts' own threads,
which share a memory, run side by side and wait for each other (DECISIONS S40).

The page shows the recorded count per file and can run the same files again
in your browser.

### Threads

Glass Wasm runs threads by taking turns on one host thread, a few instructions
each, always in the same order, so a run is the same every time and the
debugger can replay it to any step. A blocked `memory.atomic.wait` gives up
its turn until a `notify` wakes it; when every thread is waiting, the oldest
wait with a timeout times out, and with none it is a deadlock trap rather than
a hang. In the debugger a program starts a thread with the `thread` host's
`spawn(funcref, i32)`; the Threads box lists them, and the panels show the one
whose turn it is. The "Threads and a data race" example counts to 100 twice
with two threads: the atomic counter gets there, and the plain one loses half
its updates.

How it's graded:

- `assert_return`, `assert_return_canonical_nan` and
  `assert_return_arithmetic_nan` compare results bit for bit.
  An `(either …)` result accepts any of its choices (relaxed SIMD); Glass
  Wasm always gives the first one the spec lists (DECISIONS S36).
- `assert_trap` and `assert_exhaustion` need a trap whose message starts with
  the expected text, as in the reference interpreter. `assert_exception` needs
  an exception to escape (DECISIONS S37).
- `assert_malformed`, `assert_invalid` and `assert_unlinkable` need the module
  to be rejected at the right stage: decoding or parsing, validation, or
  linking. They don't need the exact wording, as is usual for independent
  implementations.

## Pane programs, compiled

Glass Compiler compiles Pane to WebAssembly, and its **Open in Glass Wasm** link
opens the module here. The Module panel shows the Pane source, values on the
stack and in locals read as Pane values, and selecting an instruction shows the
Pane line it came from. The module imports a five-function `pane` host
(`crate/src/pane_host.rs`), which Glass Wasm provides.

## C programs, compiled

Small C compiles C to WebAssembly, and its **Open in Glass Wasm** link opens the
module here too. The Module panel shows the C source, selecting an instruction
shows the C line it came from, and a program's output appears line by line as
you step. A C program imports a two-function `c` host (`crate/src/c_host.rs`):
`write` for stdout and stderr, and `exit`, which ends the run with **Exited** and
its status.

## What's inside (`crate/`)

| Module | What it does |
| --- | --- |
| `text/` | The text format: lexer, S-expressions, module parser (names, abbreviations, folded instructions), all of it from scratch |
| `binary.rs` | Binary decoder, with the spec's error messages |
| `validate.rs` | The spec's validation algorithm (operand and control stacks) |
| `runtime.rs` | Store, linking, instantiation, a steppable interpreter with explicit stack, frames and labels, and the mark-and-sweep garbage collector (DECISIONS S39) |
| `exec.rs`, `float.rs` | Numeric semantics: NaN propagation, signed zeros, ties-to-even, trapping conversions, correctly rounded literals |
| `spec.rs` | The `.wast` script runner and the `spectest` host module |
| `pane_host.rs`, `jsnum.rs`, `c_host.rs` | The hosts compiled Pane and C programs import |
| `debug.rs`, `disasm.rs` | The debugger's view of a run: replay to any step, frames with named locals, the per-step trace |
| `web.rs` | C-ABI exports for the page (no wasm-bindgen) |
| `jit/` | The x86-64 JIT of the command-line build: `x64.rs` (an assembler), `codegen.rs` (one pass from WebAssembly to machine code), `mod.rs` (executable memory, entry and traps, the helpers) |
| `fmath.rs` | sqrt, trunc, floor, ceil and nearest without `std`, correctly rounded, for the no_std build |
| `bench.rs`, `bench/` | The JIT against the interpreter |

## A JIT, in the command-line build

On Linux x86-64 the command-line build can compile WebAssembly to machine code
(the page stays an interpreter, so it can be stepped through):

- **One pass, values in registers.** Validation fixes the operand-stack
  height at every instruction, so every value has a slot known when
  compiling. While compiling, the JIT tracks where each value really is: a
  constant, a local not yet read, a register, or a comparison still in the
  flags. A value is written to its slot only at a join, a call or an
  instruction done by a helper. The four most used integer locals live in
  registers for the whole function. A comparison followed by `br_if` or `if`
  becomes `cmp` and one conditional jump, and `x = x + y` becomes one `add`.
  Integer arithmetic and comparisons, locals, memory, branches, `br_table`,
  calls between compiled functions (a recursive call goes straight to the
  function's start) and f32/f64 add, sub, mul, div and comparisons are
  native. Everything else (other float operations, conversions, globals,
  host and indirect calls, `memory.grow`) calls the interpreter's own code
  through a helper, so every function compiles.
- **W^X**, through mmap and mprotect: code is never writable and executable at
  once. No dependencies.
- **Traps** come back to the entry with the interpreter's own messages.
- **Hot functions:** a function is compiled once it has been called a set
  number of times (`Jit::new(n)`); the spec run and the benchmarks compile
  every function before its first call.
- **On-stack replacement:** a call stuck in a long loop doesn't wait for the
  next call. Once its loops have been entered 1,000 times, the function is
  compiled, the frame's locals and operands move into the compiled code's
  slots, and the call carries on natively from the loop's head.

**Graded by the same testsuite:** `glass-wasm spec spec/test/core --jit` passes
the same **65,199 of 65,199** commands as the interpreter. 5,677 functions are
compiled; 944 are left to the interpreter: those with typed function
references, exceptions, atomics or GC instructions, and those in modules with
several memories, 64-bit memories or tables, or GC types.

**Tail calls are native:** `return_call` and `return_call_indirect` move the
arguments to the start of the frame, leave it and jump to the callee, which
returns straight to the caller. A loop of tail calls a million deep runs in
constant native stack. Targets in another instance, host functions and ones
not compiled yet are called through the interpreter, then returned from.

`glass-wasm bench` (on a 4-core Intel Xeon at 2.1 GHz; your numbers will differ):

| Program | Interpreter | JIT | Faster | OSR only |
| --- | --- | --- | --- | --- |
| fib(30), recursive: calls and i32 arithmetic | 0.22 s | 0.005 s | about 45x | 0.22 s |
| an i64 checksum loop, 10 million times round | 1.05 s | 0.004 s | about 260x | 0.005 s |
| the sieve of Eratosthenes below 2 million (memory) | 0.47 s | 0.006 s | about 75x | 0.006 s |
| Mandelbrot on a 200 by 200 grid (f64) | 0.16 s | 0.007 s | about 23x | 0.007 s |
| 64 KiB summed sixteen bytes at a time, 500 passes (v128) | 0.89 s | 0.011 s | about 80x | 0.012 s |

"OSR only" never compiles a function at a call. Each program's one call
starts in the interpreter and moves into compiled code at its loop. fib has
no loop, so it stays interpreted.

Keeping values in registers (M17) made the loop 7 times faster, the sieve 2.5
times and fib 1.6 times faster than the first JIT, which kept every value in
its slot.

Design notes: [docs/DECISIONS.md](../../docs/DECISIONS.md) S32, S41, S42 and S43.

## Running it yourself

From the repository root, with Rust (pinned in `rust-toolchain.toml`) and Node 24:

```sh
git submodule update --init --depth 1   # the testsuite
cargo test -p glass-wasm                # unit tests
npm run spec -w @glass/wasm             # the whole testsuite, file by file
npm run dev -w @glass/wasm              # the debugger at http://localhost:5173/glass-compiler/wasm/
npm run test:e2e -w @glass/wasm         # Playwright + axe on the built site
node scripts/record-results.mjs wasm    # re-record results.json after a change
cargo run --release -p glass-wasm -- spec packages/wasm/spec/test/core --jit   # the testsuite with the JIT
cargo run --release -p glass-wasm -- bench                                    # the JIT against the interpreter
```

## Licence and credits

MIT, copyright (c) 2026 Vin's Atelier (Vincent Wesley). The testsuite files are
Apache License 2.0, by the WebAssembly Community Group (see
[THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md)). Designed and built by
Vin, Vin's Atelier. The logo (by @portus_workstation / @wason25_pz) and the
credits-card art are all rights reserved; see [NOTICE.md](../../NOTICE.md).
Provided as is, no warranty.
