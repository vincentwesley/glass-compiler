# Acceptance checks

Every check a script can run, per package. A package counts as done only when all
of its checks pass. Then come the `visual-check` and `design-review` skills and a
stranger's review at 375px and desktop, in dark and light. Results that a page
shows come from scripts and are never typed in by hand.

Run everything (about two minutes):

```sh
npm ci --ignore-scripts
npm run acceptance   # verify + site check + recorded-results check + every e2e suite
```

If the sandbox's Chromium build doesn't match Playwright, prefix the e2e runs with
`PW_CHROMIUM_PATH=/opt/pw-browsers/chromium-<build>/chrome-linux64/chrome`.

## Whole site

| Check | Command | Pass means |
| --- | --- | --- |
| Typecheck, lint, unit tests, build for every package | `npm run verify` | exit 0 |
| Assembled site | `npm run check:site` | every page has the strict CSP (no inline code, no other hosts), the credits card, the sign-off and the logo credit; every same-site link and asset resolves; no CSS or JS references another origin |
| Old URLs still served | `npm run check:site` (the link check) plus `packages/hub/tests/e2e` | `/glass-compiler/` is Glass Compiler; `/glass-compiler/series/` is the hub |

## glass-ui (`packages/glass-ui`)

| Check | Command | Pass means |
| --- | --- | --- |
| Kit unit tests | `npm test -w @glass/ui` | Store, Highlighter, Stepper actions and ticks, page partials (credits, sign-off, logo credit, escaping, no inline style or script) |
| Regression through its users | the Glass Compiler e2e suite | the compiler behaves exactly as before the extraction |

## Glass Compiler (`packages/compiler`)

| Check | Command | Pass means |
| --- | --- | --- |
| Unit tests (lexer, parser, compiler, VM, UI logic, README sample, every example's known output) | `npm test -w @glass/compiler` | 251 of 251 pass (167 for the language and UI, 84 for the WebAssembly back end) |
| Recorded results are current | `npm run check:results` | `packages/compiler/results.json` matches a fresh run |
| Browser flows, both themes, 1440px and 375px, axe, CSP | `npm run test:e2e -w @glass/compiler` | 80 pass, 4 skipped on purpose (the README screenshot generator) |
| Pixel identity through the M1 restructure | a one-off screenshot diff, recorded in HANDOVER | identical at 1440 and 375, dark and light, before the credits card was added |

## Hub (`packages/hub`)

| Check | Command | Pass means |
| --- | --- | --- |
| Renderer unit tests | `npm test -w @glass/hub` | site config invariants (compiler at the root, unique slugs and paths), live cards link, planned tiles never link, grades and escaping |
| Browser flows on the assembled site | `npm run test:e2e -w @glass/hub` | both pages in both themes at both widths: no console errors, no other origins, no overflow, axe clean. Dark by default under an OS light preference. The toggle persists. Hub ↔ compiler navigation works. The page works with JavaScript off. |

## Glass Wasm (`packages/wasm`)

Needs the testsuite submodules (`spec` and `threads`): `git submodule update --init --depth 1`.

| Check | Command | Pass means |
| --- | --- | --- |
| Rust format and lints | `cargo fmt --check -p glass-wasm && cargo clippy -p glass-wasm --all-targets -- -D warnings` | clean |
| Rust unit tests | `cargo test -p glass-wasm` | 44 pass: the SIMD op table (sorted, names unique, little-endian lanes), float literals and rounding, the no_std float maths against std, LEB128 and binary errors, lexer, text parser (names, folding, abbreviations, malformed cases), validator, debugger sessions, a small spec script, exceptions, GC structs, arrays and casts, the collector freeing garbage and keeping what is live, the atomic op table and narrow read-modify-writes, threads in the debugger (turns, a race, wait, a deadlock, a timeout); the JIT's encoder byte patterns, a script of every kind of instruction and trap compiled from the first call and mixed with the interpreter at several thresholds (scalar and SIMD), the register cache (aliased locals, register pressure, pinned locals across calls, fused branches), tail calls a million deep in constant stack, on-stack replacement of four long-running calls, and the benchmarks agreeing across the interpreter, the JIT and on-stack replacement |
| **The spec testsuite with the JIT** (x86-64 Linux) | `cargo run --release -p glass-wasm -- spec packages/wasm/spec/test/core --jit` | **the same 65,199 of 65,199 commands as the interpreter**, 5,635 functions compiled and 986 left to the interpreter (tail calls, typed function references, exceptions, GC, several memories, 64-bit memories or tables) (DECISIONS S32, S36, S37, S38) |
| The JIT against the interpreter | `cargo run --release -p glass-wasm -- bench` | every benchmark gives the interpreter's answer; the times are printed (no fixed threshold: they depend on the machine) |
| **The WebAssembly 3.0 spec testsuite** (WebAssembly/spec `wg-3.0`, `test/core` and its subdirectories, 258 files) | `npm run spec -w @glass/wasm` | **65,199 of 65,199 commands pass, 258 of 258 files**: every 2.0 feature, SIMD, relaxed SIMD, multiple memories, 64-bit memories, tail calls, typed function references, exceptions and garbage collection (grading rules: DECISIONS S14, S36, S37, S38) |
| **The threads testsuite** (WebAssembly/threads `test/core/threads`, 13 files) | `cargo run --release -p glass-wasm -- spec packages/wasm/threads/test/core/threads` (also part of `npm run spec -w @glass/wasm`) | **551 of 551 commands pass, 13 of 13 files**, interpreted and with `--jit`: atomics, alignment and bounds traps, wait and notify, script threads with shared memories and the litmus tests (DECISIONS S40) |
| Recorded results are current | `npm run check:results` | `packages/wasm/results.json` matches a fresh CLI run |
| The VM built for the browser | `npm test -w @glass/wasm` | 17 pass: spec scripts run, errors are explained, every example gives its known answer (120, 55, "ssalg" in memory, five printed squares, a jump-table result, 1,126,125,250 with garbage collected, 100 and 50 from two threads, a divide-by-zero trap), and replaying to any step agrees with the trace |
| Debugger flows, both themes, 1440px and 375px | `npm run test:e2e -w @glass/wasm` | 29 pass: axe clean, no console errors, no other origins, no overflow, step forwards and back, recursion frames, instruction ↔ source ↔ timeline linking, keyboard navigation, memory reads and writes, the heap and its collections, threads taking turns and waiting, host output, traps, invalid modules, arguments, share links, the page without JavaScript, and **the whole testsuite run in the browser matching the recorded counts** |

## The pipeline: Pane → WebAssembly (M3)

| Check | Command | Pass means |
| --- | --- | --- |
| Back end vs bytecode VM on this engine's WebAssembly | `npm test -w @glass/compiler` (`wasm-backend.test.ts`) | 84 pass: every operator and formatting case, all runtime errors with identical text, scope, recursion, call-depth limit, every example and the README sample, UTF-8 source offsets, the 255-parameter limit |
| The same modules in Glass Wasm | `npm test -w @glass/wasm` (`pane.test.ts`) | every example and error case identical; source map and names decoded; number formatting identical to JavaScript on 100,000 random values |
| The WebAssembly stage in the browser | `npm run test:e2e -w @glass/compiler` (`wasm-stage.spec.ts`) | live check "same output as the VM", node ↔ instruction linking, errors, no module for broken programs, no native run for runaway programs |
| Compiler → Glass Wasm → back | `npm run test:e2e -w @glass/hub` (`pipeline.spec.ts`) | the link carries the module; output, traps and Pane-decoded values appear in Glass Wasm; "Edit it in Glass Compiler" returns |

## Small C (`packages/small-c`) and the shared encoder (`packages/wasm-encode`)

Needs the testsuite submodule (`git submodule update --init --depth 1`) and, for
the second engine, Glass Wasm built for the browser (`npm run build:wasm -w @glass/wasm`).

| Check | Command | Pass means |
| --- | --- | --- |
| Encoder unit tests | `npm test -w @glass/wasm-encode` | 6 pass: named locals and labels, `br_table`, f32/f64/i64 constants, an exported memory with data, a table starting at 1, custom sections, refusing unknown names |
| Compiler unit tests | `npm test -w @glass/small-c` | 29 pass: every example's known output, ILP32 integer rules, structs by value, designated initialisers, unions, bit-fields, switch and goto, stdarg, exit status and traps, stack overflow, in-memory files, printf exact against a BigInt reference on 400 random doubles, the preprocessor (hide sets, `#`, `##`, `#if`), errors with line numbers, the shape of the WebAssembly |
| **c-testsuite** (`tests/single-exec`, 220 programs) | `npm run testsuite -w @glass/small-c` (through `node scripts/record-results.mjs small-c`) | **220 of 220 pass on Node's WebAssembly and 220 of 220 on Glass Wasm**, the two engines agree on every test, nothing skipped (grading rules: DECISIONS S20) |
| Recorded results are current | `npm run check:results` | `packages/small-c/results.json` matches a fresh run on both engines plus the unit tests |
| The same programs in Glass Wasm | `npm test -w @glass/wasm` (`c.test.ts`) | every example gives the same output and exit status as on Node; the debugger reports C source, **Exited** with the status, and the lines printed so far |
| Page flows, both themes, 1440px and 375px | `npm run test:e2e -w @glass/small-c` | 18 pass: axe clean, no console errors, no other origins, no overflow; every example runs to its output; errors point at the line and stop the run; an endless loop is stopped after 4 s; tree ↔ tokens ↔ WebAssembly ↔ source linking; share links; the grade; the page without JavaScript |
| C → Glass Wasm → back | `npm run test:e2e -w @glass/hub` (`pipeline.spec.ts`) | the link carries the module; Glass Wasm shows the C source, runs it to **Exited, exit status 0** with the output; "Edit it in Small C" returns |

## Glass Console (`packages/console`)

Needs the test suite submodule (`git submodule update --init --depth 1`).

| Check | Command | Pass means |
| --- | --- | --- |
| Rust format and lints | `cargo fmt --check -p glass-console && cargo clippy -p glass-console --all-targets -- -D warnings` | clean |
| Rust unit tests | `cargo test -p glass-console` | 14 pass: CHIP-8 (arithmetic and flags, VF as an operand, the VIP quirks, drawing with collision and clipping, calls and errors, Fx0A press-and-release, exact rewind) and Game Boy (power-on state, flags and DAA, call timing, serial output, EI delay, exact rewind) |
| **Timendus's CHIP-8 test suite** | `npm run grade -w @glass/console` | **9 of 9 graded tests pass** (logos, Corax+ opcodes, flags, quirks, the three keypad opcodes, beep), each final screen equal to the suite's reference picture pixel for pixel; 1 skipped with its reason (scrolling needs SUPER-CHIP) (DECISIONS S22) |
| Recorded results are current | `npm run check:results` | `packages/console/results.json` matches a fresh run |
| The machine built for the browser | `npm test -w @glass/console` | 38 pass (with the Game Boy's below): every bundled program runs 10 s without an error and draws, oversize programs are refused, step and pixel origin and exact rewind, errors are reported, keys reach Fx0A, the disassembler |
| **The Game Boy's test ROMs** | `node packages/console/scripts/grade-gb.mjs` (downloads the pinned collection once) | **235 of 259 graded tests pass**: every Blargg CPU, instruction-timing, memory-timing and dmg_sound test, halt_bug, dmg-acid2 pixel for pixel, all 94 Mooneye DMG tests, 74 of 95 of wilbertpol's Mooneye fork, 9 of 10 picture tests (Bully, TurtleTests, Scribbltests, firstwhite; not Strikethrough) 22 of 24 of Mealybug Tearoom's PPU tests, all 3 parts of rtc3test and mbc3-tester; each test that does not pass is listed with its reason (DECISIONS S25, S44, S45, S46, S47) |
| **The Game Boy Color's test ROMs** | the same command (its second half) | **218 of 250 graded tests pass** on the Game Boy Color: all 32 Blargg (every CPU and timing test, interrupt_time in double speed, all of cgb_sound), cgb-acid2 pixel for pixel, all 86 Mooneye CGB tests, 67 of 91 of wilbertpol's fork, 8 of 10 picture tests (not Strikethrough or cgb-acid-hell) 21 of 27 of Mealybug Tearoom's PPU tests and all 3 parts of rtc3test; each test that does not pass is listed with its reason (DECISIONS S35, S44, S45, S46, S47) |
| **Gambatte's hardware tests** | `node packages/console/scripts/grade-gambatte.mjs` (the same pinned collection) | **1,490 of 1,873 on the DMG and 2,375 of 3,352 on the Game Boy Color**, graded by the rules of Gambatte's own test runner: 15 frames' time from power on, then the hex digits the file name gives, the sound silent or changing, or the reference picture pixel for pixel (DECISIONS S48 to S50). Recorded by folder in `results.json` |
| The Game Boy built for the browser | `npm test -w @glass/console` (`gameboy.test.ts`) | both bundled cartridges run and draw, dmg-acid2's pixels trace to background, window and sprites, exact single-instruction rewind, a locked CPU is reported, sound samples and muting, the SM83 disassembler |
| Page flows, both themes, 1440px and 375px | `npm run test:e2e -w @glass/console` | 32 pass across the CHIP-8 and Game Boy pages: axe clean, no console errors, no other origins, no overflow; step and back; clicking a pixel names the instruction that drew it; keyboard and keypad; every bundled program runs; a broken program stops with its reason; quirks; the grade without JavaScript |

## Glass Kernel (`packages/kernel`)

Needs the riscv-tests submodule with its nested `env`
(`git submodule update --init --recursive --depth 1 packages/kernel/riscv-tests`),
clang and lld.

| Check | Command | Pass means |
| --- | --- | --- |
| Rust format and lints | `cargo fmt --check -p glass-kernel && cargo clippy -p glass-kernel --all-targets -- -D warnings` | clean |
| Rust tests | `cargo test -p glass-kernel` | 20 pass: arithmetic, illegal-instruction traps, Sv32 translation and faults, mip read-modify-writes, paged snapshots, mkfs, the disassembler, the ELF loader (and its refusals), exact step-back across snapshots, breakpoints, both demo programs' known answers, and Glass OS's (below) |
| **Glass OS: every system call** | `cargo test -p glass-kernel --test os` | 7 pass: `systest` reports **46 passed, 0 failed** (every system call, with bad pointers, bad descriptors and faults); **every Pane and C example prints exactly its own page's output** on Glass OS; files, pipes and redirection; processes, kill, Control-C and init restarting the shell; strace; halt; mkfs agrees with `fs.h` (DECISIONS S30) |
| Glass OS is reproducible | `node packages/kernel/scripts/build-os.mjs` then `git diff --exit-code packages/kernel/public/os` | no change (needs clang 18, lld and the `riscv32im-unknown-none-elf` Rust target) |
| Glass Wasm's VM without std | `cargo clippy -p glass-wasm --lib --no-default-features --target riscv32im-unknown-none-elf -- -D warnings` | clean (DECISIONS S29) |
| **riscv-tests** | `npm run grade -w @glass/kernel` | **141 of 141 graded tests pass**: rv32ui, rv32um and rv32ua in the physical (p) and virtual-memory (v) environments, rv32mi and rv32si; 1 skipped with its reason (rv32mi-p-pmpaddr: no PMP) (DECISIONS S27) |
| Recorded results are current | `npm run check:results` | `packages/kernel/results.json` matches a fresh run |
| The machine built for the browser | `npm test -w @glass/kernel` | 6 pass: both demo programs run to the end through every kind of trap, page-table walks explain addresses, breakpoints and exact step back, bad files are refused; Glass OS boots to its shell, the page decodes its process table, address spaces and disk, and a typed command makes a file |
| Page flows, both themes, 1440px and 375px | `npm run test:e2e -w @glass/kernel` | 16 pass: axe clean, no console errors, no other origins, no overflow; Glass OS boots, takes typed commands, and the process and file panels follow; a Pane program followed from source to a Glass OS process prints what its page does; the traps program runs to the end; step and back; jumping back to a trap and walking addresses; breakpoints |
| Demo programs are reproducible | `npm run programs -w @glass/kernel` then `git diff --exit-code packages/kernel/public/programs` | no change (needs clang 18 and lld) |

## Glass Language Tools (`packages/tools`)

| Check | Command | Pass means |
| --- | --- | --- |
| Lint and types | `npx eslint packages/tools && npm run typecheck -w @glass/tools` | clean |
| Unit tests | `npm test -w @glass/tools` | 50 pass: the resilient parser accepts every example and keeps going after mistakes (reported once each, no overflow on deep nesting); names follow the compiler's scope rules and its compile-time errors are the compiler's own messages; run-time warnings quote the VM; rename refuses captures; the formatter leaves every example as it is and keeps comments; completion, signature help and outline; all 32 LSP sessions in memory; the VS Code extension against the real server, through a stand-in for the VS Code API |
| **LSP known answers** | `npm run grade -w @glass/tools` | **32 / 32 sessions**: the bundled server, run over stdio as an editor runs it, sends back exactly the recorded (and hand-checked) messages and exit code: lifecycle and its error codes, diagnostics, incremental changes, hover, definition, references, highlights, rename (and its refusals), symbols, completion, signature help, formatting, folding, UTF-16 positions (DECISIONS S31) |
| Recorded results are current | `node scripts/record-results.mjs tools --check` | `packages/tools/results.json` matches a fresh run |
| The extension builds, the same every time | `node packages/tools/scripts/build-vsix.mjs` twice, then `unzip -t packages/tools/generated/pane-language-1.0.0.vsix` | identical bytes; the zip tests clean |
| Page flows, both themes, 1440px and 375px | `npm run test:e2e -w @glass/tools` | 10 pass: axe clean, no console errors, no other origins, no overflow; the mistakes are reported and the rest is understood; hover, definition and references; typing fixes a problem; rename refuses a capture and then renames; formatting; the `.vsix` is served |

## Later members

Each gets its section here when its milestone starts, in the same shape: the
grading suite, the exact command, and what "pass" means.

| Member | Grading suite |
| --- | --- |
| Wasm JIT | the spec testsuite plus benchmarks against the interpreter |
