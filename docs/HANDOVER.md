# Handover

Current state of the Glass series. The plan is in [PLAN.md](PLAN.md), the reasons
in [DECISIONS.md](DECISIONS.md), the scripted checks in
[ACCEPTANCE.md](ACCEPTANCE.md), and the owner's to-do list in
[NEEDS-VIN.md](NEEDS-VIN.md). Glass Compiler's own history (its M0–M4 and the
robustness pass) is in `packages/compiler/docs/`.

## Milestones

| # | Milestone | State |
| --- | --- | --- |
| M1 | Restructure into a series monorepo, glass-ui, hub | **Done** (2026-11-26) |
| M2 + M2b | Glass Wasm: the whole WebAssembly 1.0 testsuite, debugger page | **Done** (2026-11-26) |
| M3 | Pane → Wasm backend, "Open in Glass Wasm" | **Done** (2026-11-26) |
| M4 | Small C | **Done** (2026-11-26) |
| M5a | Glass Console: CHIP-8 | **Done** (2026-12-01) |
| M5b | Glass Console: Game Boy | **Done** (2026-12-01) |
| M6a | Glass Kernel: the RISC-V machine | **Done** (2026-12-01) |
| M6b | Glass Kernel: the kernel (Glass OS) | **Done** (2026-12-01) |
| M7 | Glass Language Tools | **Done** (2026-12-01) |
| M8 | Wasm JIT | **Done** (2026-12-02) |
| M9 | Glass Wasm: WebAssembly 2.0 (all but SIMD) | **Done** (2026-12-02) |
| M10 | Glass Wasm: SIMD | **Done** (2026-12-03) |
| M11 | Glass Console: Game Boy Color | **Done** (2026-12-03) |
| M12 | Glass Wasm: WebAssembly 3.0, part 1 | **Done** (2026-12-03) |
| M13 | Glass Wasm: WebAssembly 3.0, part 2 | **Done** (2026-12-03) |
| M14 | Glass Wasm: WebAssembly 3.0, part 3 (GC) | **Done** (2026-12-03) |
| M15 | Glass Wasm: a garbage collector the debugger can show | **Done** (2026-12-04) |
| M16 | Glass Wasm: threads | **Done** (2026-12-04) |
| M17 | Glass Wasm: JIT values in registers | **Done** (2026-12-04) |
| M18 | Glass Wasm: native tail calls in the JIT | **Done** (2026-12-04) |
| M19 | Glass Wasm: on-stack replacement | **Done** (2026-12-04) |
| M20 | Glass Console: every Game Boy test ROM | **Done** (2026-12-04) |
| M21 | Glass Console: more of the Game Boy collection | **Done** (2026-12-04) |
| M22 | Glass Console: a pixel pipeline for the Game Boy | **Done** (2026-12-05) |
| M23 | Glass Console: the MBC3's real-time clock | **Done** (2026-12-06) |
| M24 | Glass Console: Gambatte's hardware tests | **Done** (2026-12-06) |
| M25 | Glass Console: the buses during OAM DMA | **Done** (2026-12-07) |
| M26 | Glass Console: double speed | **Done** (2026-12-07) |
| P1 | Polish: fixes, small UI and UX improvements, dependencies | **Done** (2026-12-10) |

## M1: what changed

- **Workspaces.** npm workspaces: `packages/glass-ui`, `packages/compiler` and
  `packages/hub`. Glass Compiler moved with its git history.
- **glass-ui extracted from Glass Compiler.** It holds:
  - dom helpers, the theme toggle, a typed `Store` and the selection `Highlighter`;
  - the `Stepper` (step controls, timeline, play timer) and the tour engine;
  - the house styles and the draggable sign-off;
  - the credits card and the `glass-pages` Vite plugin for shared static chrome.
- **The restructure is pixel-identical.** Compiler screenshots before and after
  matched pixel for pixel at 1440px and 375px in dark and light, and its e2e +
  axe suite passed unchanged.
- **Deliberate changes to Glass Compiler after that:**
  - The house **credits card** at the bottom of the page.
  - A "part of the Glass series" link in the footer.
- **Hub** at `/glass-compiler/series/`:
  - The pipeline.
  - Six member cards. Planned members are dashed tiles with no link.
  - A Glass Compiler page showing its recorded grade.
  - It is static HTML rendered from `site.config.mjs` at build time.
- **Site assembly** (`scripts/assemble-site.mjs`) puts each package's `dist/`
  where it is served. `scripts/check-site.mjs` checks CSP, credits, links and
  same-origin on every page.
- **CI:** one workflow per package with path filters (`ci-compiler.yml`,
  `ci-glass-ui.yml`, `ci-hub.yml`). `deploy.yml` now uploads `_site/glass-compiler`.
- **Docs:**
  - Series research, plan, decisions, acceptance and owner to-do list.
  - `THIRD_PARTY_NOTICES.md`.
  - A new series README at the root; the compiler's README moved to
    `packages/compiler/`.
  - LICENSE now reads "Copyright (c) 2026 Vin's Atelier (Vincent Wesley)".

## M2: Glass Wasm

- **The VM.** `packages/wasm/crate` is a WebAssembly virtual machine (1.0 at M2, 2.0 since M9) in Rust
  with no dependencies. It has:
  - a text-format parser and a binary decoder;
  - a validator;
  - a steppable interpreter with explicit stack, frames and labels;
  - a `.wast` runner and a debug-session API;
  - C-ABI exports for the browser.
- **The testsuite.** `packages/wasm/spec` is a shallow submodule of
  WebAssembly/spec, at tag `wg-1.0` until M9 (73 files, 19,270 / 19,270) and
  `wg-2.0` since (90 files, 28,018 / 28,018 at M9; with `simd/` since M10, 148 files, **54,006 / 54,006 commands**). That holds natively and when the VM itself runs
  as WebAssembly in Node or the browser (about 0.5 s for the whole suite).
- **The debugger page** at `/glass-compiler/wasm/` has:
  - a module editor and run bar;
  - the code panel (mint selection, peach for what runs next);
  - the machine (stack, frames and locals, open blocks with `br` depths,
    globals, host output);
  - a memory hex view (reads lavender, writes peach);
  - a lineage bar (instruction ← source line → times run);
  - six examples with known answers, `#wat=` share links and a tour;
  - the recorded testsuite table, plus a button that runs the whole suite live.

  Its CSP adds only `'wasm-unsafe-eval'`, and the site check enforces that only
  Wasm pages may.
- **Hub.** Glass Wasm is live: its card, a pipeline link and a member page with
  its grade.
- **glass-ui.** Share-link encoding and share-row styles moved in now that two
  pages use them. The `glass-pages` plugin gained `extraPublic` for a member's
  own public files.
- **CI.** `ci-wasm.yml` runs fmt, clippy, cargo tests, the spec-results check,
  lint, typecheck, unit tests and the build. The hub CI and the deploy check out
  submodules and use the pinned Rust toolchain.

## M3: the pipeline, Pane → WebAssembly → Glass Wasm

- **Back end.** `packages/compiler/src/lang/wasm/` holds:
  - an encoder and a small assembler;
  - the runtime library (NaN-boxed values, Pane's rules and error messages, in
    WebAssembly);
  - the code generator (mirrors the bytecode compiler);
  - the JavaScript `pane` host.

  Design: DECISIONS S15, with the deliberate differences in S16.
- **Glass Compiler.**
  - A fifth stage, WebAssembly, shows the module's Pane functions with decoded
    constants, linked both ways to tree nodes. The runtime library sits behind a
    disclosure.
  - A live check runs the module on the browser's own engine and confirms the
    same output as the VM. It is skipped for programs that hit the step limit.
  - An **Open in Glass Wasm** link carries the module in `#wasm=`.
  - The CSP gains `'wasm-unsafe-eval'` (S8).
- **Glass Wasm.**
  - It reads the `name`, `glass.source`, `glass.map` and `glass.globals`
    sections, and provides the `pane` host (`pane_host.rs`, with JavaScript
    number formatting ported in `jsnum.rs`).
  - In compiled-module mode it shows the Pane source, decodes values as Pane
    values, names globals, links instructions to Pane lines, and links back to
    "Edit it in Glass Compiler".
- **Three-way grade.** Every example and error case is identical on the
  bytecode VM, Node's WebAssembly and Glass Wasm. Number formatting matches
  JavaScript on 100,000 random values.

## M4: Small C

- **The compiler** (`packages/small-c/src/lang/`), in TypeScript, in the shape of
  chibicc:
  - a lexer and a preprocessor with hide sets (`#include` of built-in headers,
    `#`, `##`, `__VA_ARGS__`, `#if`, `#line`, `#pragma push_macro`);
  - a parser that types every node and makes C's implicit conversions explicit;
  - a code generator to WebAssembly: named locals for scalars, a stack frame for
    the rest, structured control flow, and a `br_table` dispatch loop for `goto`
    and Duff's device (DECISIONS S17, S18).
- **The C library is C** (`libc.ts`), compiled with each program: printf with
  exact floating point, malloc, strings, ctype, stdlib, maths (fdlibm kernels),
  and files in memory. Two host imports: `c.write` and `c.exit` (S19).
- **Grade:** c-testsuite (pinned submodule): **220 / 220 on Node's WebAssembly and
  220 / 220 on Glass Wasm**, no skips (S20). `node scripts/record-results.mjs
  small-c` records both, plus the unit tests.
- **Page** at `/glass-compiler/small-c/`: editor, tokens, typed tree (implicit
  conversions marked), WebAssembly (linked both ways), Run (in a worker, stopped
  after 4 s), grade, share links, tour, Open in Glass Wasm.
- **Glass Wasm** gained the `c` host (`c_host.rs`), an **Exited** status with the
  exit code, output that shows lines as they are printed, `gw_run_program` for
  grading, and C-source mode with "Edit it in Small C". Its step limit went from
  200,000 to 1,000,000.
- **Shared:** the Wasm encoder moved to `packages/wasm-encode` (f32 constants,
  `br_table`, owned exported memory and a table base added, with its own tests).
- **Hub:** Small C is live, with a member page, its grade and the C row of the
  pipeline linked. CI: `ci-small-c.yml`.

## M5a: Glass Console, the CHIP-8 machine

- **The machine** (`packages/console/crate`, Rust, no dependencies): a COSMAC VIP
  CHIP-8 with switchable quirks, Fx0A press-and-release, 600 frames of exact
  rewind, and a record of which instruction last flipped each pixel. A CLI runs
  programs headless (`glass-console chip8 …`). C-ABI exports for the page
  (DECISIONS S21).
- **Grade:** Timendus's CHIP-8 test suite (pinned submodule, GPL-3.0, test time
  only). **9 of 9 graded tests pass**, each final screen equal to the suite's
  reference picture pixel for pixel; the beep test is graded from the buzzer;
  scrolling is skipped (needs SUPER-CHIP) (S22).
- **Page** at `/glass-compiler/console/`: the screen with click-a-pixel, keypad
  and keyboard, run/step/frame/back, code around the PC with explanations,
  registers, memory with the last read and write, quirks and speed, sound off
  until switched on, and the grade rendered at build time (works without
  JavaScript).
- **Programs:** seven CC0 programs from the CHIP-8 Archive, each loading with
  the quirks and speed its author wrote it for (S23).
- **Hub:** Glass Console is live with a member page. CI: `ci-console.yml`.
- **Glass Wasm:** after a C program exits, the status no longer shows a "next"
  instruction (found while checking Small C live).

## M5b: Glass Console, the Game Boy

- **The machine** (`crate/src/gb/`): the SM83 CPU with every opcode, a bus where
  each access is a cycle, the timer, OAM DMA with bus conflicts, a line-at-a-time
  picture processor that records each pixel's origin, four-channel sound,
  joypad, serial, and MBC1/2/3/5. No boot ROM (S24).
- **Grade:** 109 of 126 graded tests from the pinned c-sp/gameboy-test-roms v7.0
  (downloaded at test time, never shipped): all Blargg CPU, timing and memory
  tests, halt_bug, 9 / 12 dmg_sound, dmg-acid2, and 80 / 94 Mooneye DMG tests.
  The failures are listed on the page (S25).
- **Page** at `/glass-compiler/console/gameboy/`: screen with click-a-pixel
  (layer, tile, sprite, colour), buttons and keyboard, run/step/frame and exact
  step back, the next instructions, CPU and timer, picture processor settings,
  the tile viewer and sprites, memory, the four sound channels (muted until
  switched on, each mutable), and the grade (rendered at build time).
- **Cartridges:** Conway's Life (NovaSquirrel, zlib, built from source with a
  mechanical syntax update) and dmg-acid2 (Matt Currie, MIT).

## M6a: Glass Kernel, the RISC-V machine

- **The machine** (`packages/kernel/crate/src/rv/`): an RV32IMA hart with Zicsr
  and Zifencei, machine, supervisor and user mode, delegation, Sv32 with
  hardware accessed and dirty bits, a CLINT, a UART, the `virt` power switch and
  riscv-tests' host interface (S26). A session keeps snapshots for exact step
  back, breakpoints, typed input and the trap log.
- **Grade:** riscv-tests 141 / 141 graded (rv32ui, um, ua in the p and v
  environments, mi, si), 1 skipped (PMP). Assembled with clang at test time,
  never shipped (S27).
- **Page** at `/glass-compiler/kernel/`: console, speed, run/step/back, code
  with labels and breakpoints, registers and CSRs, the trap log with jump-back,
  a page-table walker that explains faults, memory (virtual or physical), and the
  grade. Two demo programs in commented assembly (`programs/`), committed as
  reproducible ELF files.
- **Hub:** Glass Kernel is live, with its own page at `/series/kernel/`.

## M6b: Glass OS, the kernel

- **The kernel** (`packages/kernel/os/kernel`, C, built with clang): a machine-mode
  shim for the timer, the kernel in supervisor mode; processes, a round-robin
  scheduler, a page table per process, 20 system calls (xv6's numbers), a file
  system on the new disk device, pipes, a console with line editing and
  Control-C (S28). Programs in `os/user`: init, sh (with `<`, `>`, `|`, `&`),
  ls, cat, echo, wc, rm, ps, kill, sleep, strace, halt and systest.
- **WebAssembly on the kernel** (S29): Glass Wasm's crate has a `std` feature;
  without it the VM core is no_std, and `os/wasm` compiles it for RISC-V as the
  `wasm` program. The disk carries every Pane and C example compiled by Glass
  Compiler and Small C; the shell runs `fizzbuzz` as `wasm fizzbuzz.wasm`.
- **Machine changes:** a disk controller; paged RAM and disk so snapshots share
  pages (16 MiB of RAM for Glass OS); the UART interrupt as SEIP; a fix for
  read-modify-writes of mip (they latched the UART's interrupt for good).
- **Graded** (S30): systest 46 / 46; all 12 examples print exactly their pages'
  output on Glass OS; shell, process and halt tests; all in
  `cargo test -p glass-kernel --test os` and recorded in results.json.
- **Page:** Glass OS is the default program; type straight into the console;
  new panels for the process table and address spaces (decoded from RAM),
  the files (read off the disk) and "Follow a program" from source to process.
  The hub's Glass Kernel page and screenshot are updated.
- **Bugs the work found and fixed:** a scheduler lost-wakeup race (wfi now runs
  with interrupts off), the timer-off path leaving `mtimecmp`'s low word set,
  the trap entry not passing the trapframe, and the mip latch above.

## M7: Glass Language Tools

- **The language service** (`packages/tools/src/service`):
  - a resilient Pane parser on the compiler's lexer that keeps going past
    mistakes;
  - a resolver with the compiler's scope rules and its exact compile-time
    errors, plus run-time warnings in the VM's words;
  - rename checked by re-resolving;
  - a token formatter that keeps every comment;
  - hover with doc comments, definition, references, highlights, outline,
    completion, signature help and folding (S31).
- **The LSP server** (`src/lsp`): LSP 3.17 over JSON-RPC by hand, with a stdio
  transport and an in-memory one. It is bundled to
  `generated/pane-language-server.cjs`.
- **The VS Code extension** (`vscode/`): its own small LSP client, a Pane
  grammar and a language configuration. The `.vsix` is zipped by our own
  writer, built the same every time, served from the page and uploaded by CI.
- **The playground** at `/glass-compiler/tools/`: CodeMirror plus the server
  in the page, with Problems, At the cursor (hover, references, signature
  help, completion, rename), Outline and Messages (every JSON-RPC message, with
  its size on the wire).
- **Graded:** 32 / 32 known-answer LSP sessions over stdio (every message and
  the exit code), and 50 unit tests, including the extension driven against
  the real server. The hub lists all six members as live.

## M8: the Wasm JIT

- **Glass Wasm's command-line build compiles WebAssembly to x86-64** (Linux,
  feature `jit`, `packages/wasm/crate/src/jit/`). It is a one-pass template JIT
  over static value-stack slots, with a hand-written assembler, W^X code memory
  through mmap/mprotect, traps unwinding to the entry, and Rust helpers for
  what is not native. Every function compiles (S32).
- **Graded by the spec testsuite:** `spec --jit`, 19,270 / 19,270 with 2,886
  functions compiled, recorded beside the interpreter's run (the hub and the
  Glass Wasm page show both).
- **Benchmarks** (`glass-wasm bench`, in the README): 18x to 40x faster than
  the interpreter on Fibonacci, an i64 loop, a sieve and Mandelbrot, with
  answers checked against the interpreter (also in CI).
- **Bugs found on the way:** an aliasing bug (a `&mut` held across re-entrant
  calls let the compiler drop a write; found by call_indirect.wast); a label
  bound twice (found by a debug assertion); both fixed and noted in S32.

## M9: WebAssembly 2.0

- **Glass Wasm is a WebAssembly 2.0 machine, all but SIMD** (DECISIONS S33):
  sign extension, saturating truncation, multi-value, reference types and
  several tables, bulk memory, passive and declarative segments, the data count
  section. In the decoder, the text parser, the validator, the interpreter, the
  debugger (reference values show as `ref.func …`, `ref.extern …`, `null`) and
  the JIT.
- **The testsuite submodule moved to `wg-2.0`** (`test/core`, 90 files without
  `simd/`): **28,018 / 28,018** commands, interpreted and with the JIT, which
  compiles all 3,580 functions. The 1.0 suite is gone: the commands of it that
  now fail test rules 2.0 changed (S33 lists them).
- One `runtime::exec_store_op` serves both the interpreter and the JIT's
  helper for the table, segment and bulk-memory instructions.
- Glass OS's disk was rebuilt, since its `wasm` program is this VM.

## P1: a polish pass

A survey of all 14 pages (375 and 1440 px, dark and light, console errors,
overflow, axe) found no errors or violations; these are the fixes it led to.

- **Follow a program:** Glass Compiler's and Small C's WebAssembly panels show
  "Run it on Glass OS" when the source is a built-in example; it opens Glass
  Kernel at `#follow=<id>`, which picks that program and scrolls to it.
- **Glass Compiler:** the syntax tree zooms out to 40% (was 60%), and fits a
  wide tree to the panel down to 60% on its own.
- **Phones:** grade tables no longer cut off their result column on Glass
  Console, Glass Kernel and Glass Language Tools; Glass Wasm's spec table
  keeps its counts visible and breaks long file names.
- **Game Boy grade:** the list of tests that don't pass is folded and
  scrolls, like the list of passes.
- **Glass Wasm:** "Recorded from …" moved out of the summary line.
- **Hub:** a grade line reads "N of M pass · K failing" (passes first).
- **Glass Language Tools:** the message log's count says how many cursor-move
  messages are hidden and that only the last 120 are shown.
- **Dependencies:** Dependabot's minor and patch group (axe, `@types/node`,
  ESLint, typescript-eslint, Vite, Vitest, CodeMirror), except
  `@types/vscode`, which must match `engines.vscode` and is now ignored.
  Small C now declares the CodeMirror packages it imports (it relied on
  hoisting), and `npm audit fix` moved ESLint's `cross-spawn` past a
  Windows-only advisory: `npm audit` reports 0.
- Stale notes in "Known issues" and "Not done" fixed.

## Verification for P1 (local, 2026-12-10)

- After a clean `npm ci --ignore-scripts`: `npm run verify`, `check:site`
  (14 pages) and `check:results` pass; e2e compiler 82, wasm 29, small-c 20,
  console 34, kernel 18, tools 10, hub 32: all pass.

## M26: double speed

- **`gb/mod.rs`:** STOP with a speed switch asked for resets DIV as a write
  would, before its second byte (`Timer::held` keeps it at 0 one more
  M-cycle when IME is off), then halts the CPU (`switch_halt`, M-cycles):
  0x20000 clocks into double speed, 0x20008 out of it, unless an interrupt
  is waiting. Into double speed the picture processor also waits 4 dots
  (`switch_freeze`).
- **`gb/ppu.rs`:** `Ppu::double_speed` (set each M-cycle). In double speed
  mode 3 ends a dot after the last pixel with the fine scroll unrounded,
  and the mode 0 condition rises 2 dots (one M-cycle) before STAT reads it.
- **`scripts/grade-gambatte.mjs`:** `--only <regexp>` grades a subset.
- **Grade:** Gambatte Game Boy Color 2,375 / 3,352 (from 2,188); the DMG
  1,490 and grade-gb unchanged.

## Verification for M26 (local, 2026-12-07)

- `grade-gambatte.mjs` and `grade-gb.mjs` as above; recorded with
  `node scripts/record-results.mjs console`.
- `cargo fmt --check`, clippy `-D warnings`, `cargo test -p glass-console`
  (19): clean.
- `npm run verify`, `check:site` (14 pages), `check:results`, console e2e
  (34, 4 screenshot tests skipped) and hub e2e (32): pass.

## M25: the buses during OAM DMA

- **`gb/mod.rs`:** `dma_step` notes the OAM index it wrote (`dma_last`) and
  that it copied this M-cycle (`dma_copied`). A CPU write on the DMA's bus
  (`same_bus_as_dma`) replaces that byte: ANDed with the copied byte on the
  DMG from work RAM (sources C0 to FF, FE and FF as echo RAM), 0 on the Game
  Boy Color from VRAM, lost on the Game Boy Color's work RAM bus. Writes to
  FE00 to FEFF during DMA are ignored. The Game Boy Color's sources from
  E000 read FF on the cartridge bus; the DMG's read echo RAM.
- **Tried and left out:** SameBoy's square-channel trigger delays and the
  silence until the first duty step (no Gambatte test moves; a fitted
  120-clock delay passes 3 more and was not kept).
- **Grade:** Gambatte DMG 1,490 / 1,873 (oamdma 372 / 393), Game Boy Color
  2,188 / 3,352 (oamdma 301 / 418); grade-gb unchanged.

## Verification for M25 (local, 2026-12-07)

- `grade-gambatte.mjs` and `grade-gb.mjs` as above; recorded with
  `node scripts/record-results.mjs console`.
- `cargo fmt --check`, clippy `-D warnings`, `cargo test -p glass-console`
  (19): clean.
- `npm run verify`, `check:site` (14 pages), `check:results`, console e2e
  (34, 4 screenshot tests skipped) and hub e2e (32): pass.

## M24: Gambatte's hardware tests

- **`scripts/grade-gambatte.mjs`:** Gambatte's 3,524 ROMs (the collection's
  `gambatte/` folder) by its runner's rules (DECISIONS S48), on every core;
  `--fails` lists what does not pass, `--json` gives counts by folder.
  `record-results.mjs` stores them as `gameboy.gambatte`, plus two suite rows;
  `grade.ts` renders the folder table.
- **CLI:** `--clocks N` runs N clocks from power on and prints
  `audio_varied` (the sound changed in the last 70,224 clocks;
  `Apu::watch`/`varied`). `GameBoy::clocks` counts clocks.
- **`gb/ppu.rs`:** `find_mode3_end` runs the pipeline ahead on a copy near
  the line's end (`Line::done_dot`, `window_started`); `mode3_penalty` is
  gone. `late_lyc` (called from `GameBoy::tick` and before the interrupt
  check in `step`) raises the first frame's LY=LYC interrupt for the next
  line.
- **Grade:** DMG 1,363 / 1,873, Game Boy Color 2,073 / 3,352; grade-gb
  unchanged (235 / 259, 218 / 250).

- **Step:** the page's Step now runs one instruction even from inside HALT
  (it used to tick one HALT cycle and count nothing), and Back returns to
  exactly where the step started (`Session::undo`); unit-tested.

## Verification for M24 (local, 2026-12-06)

- `node packages/console/scripts/grade-gambatte.mjs`: DMG 1,363 / 1,873,
  Game Boy Color 2,073 / 3,352. `grade-gb.mjs` unchanged (235 / 259,
  218 / 250). Recorded with `node scripts/record-results.mjs console`.
- `cargo fmt --check`, clippy `-D warnings`, `cargo test -p glass-console`
  (19): clean.
- `npm run verify`, `check:site` (14 pages), `check:results`, console e2e
  (34, 4 screenshot tests skipped) and hub e2e (32): pass. The new folder
  table looked at in dark at 1440px and light at 375px.

## M23: the MBC3's real-time clock

- **`gb/cart.rs`:** `Rtc` (`regs`, `latched`, `run`, `tick`, `write`,
  `latch`) on cartridge types 0x0F and 0x10; `rtc_sel` maps a register at
  A000–BFFF; the MBC30's eighth bank bit. Unit tests for the rollovers, halt
  and the seconds write.
- **`gb/mod.rs`:** `tick` runs the clock (4 clocks an M-cycle, 2 in double
  speed).
- **CLI:** `--press BUTTON@FROM-TO` (right, left, up, down, a, b, select,
  start; frames, repeatable).
- **Page:** `gb_state` has `rtc`; the status line shows "clock day N,
  HH:MM:SS".
- **`scripts/grade-gb.mjs`:** `cartridges` and `cgb-cartridges`: rtc3test's
  three parts and mbc3-tester (DMG only; S47 says why).

## Verification for M23 (local, 2026-12-06)

- `node packages/console/scripts/grade-gb.mjs`: DMG 235 / 259, Game Boy
  Color 218 / 250; every earlier pass still passes. Recorded with
  `node scripts/record-results.mjs console`.
- `cargo fmt --check`, clippy `-D warnings`, `cargo test -p glass-console`
  (18): clean.
- `npm run verify`, `check:site` (14 pages), `check:results`, console e2e
  (34, 4 screenshot tests skipped) and hub e2e (32): pass.

## M22: a pixel pipeline for the Game Boy

- **`gb/ppu.rs`:** the line is drawn dot by dot (`Line`, `draw_dot`,
  `fetch_dot`, `render_pixel`, `obj_dot`, `window_check`), modelled on
  SameBoy (DECISIONS S46; credited in THIRD_PARTY_NOTICES.md). `render_line`
  and `draw_line` are gone. Mode 3's length for STAT is still
  `mode3_penalty` (S44): the pixels run on their own clock from dot 80.
  Register timing: `pal_prev`/`pal_now` (DMG palettes), `lcdc_prev`/`lcdc_now`
  (DMG enables), `pending` (the Game Boy Color's colour a dot later), `late`
  (DMG WX, 3 dots), `wx_changed`, `tile_sel_glitch` and `glitch_read`,
  `insert_px` and the push glitch in `push_row`. Writes go through `apply`.
- **`gb/mod.rs`:** `tick` split into `ppu_dots` and `dma_step`; the boot
  ROM's logo and ® tiles are in VRAM on Game Boy Color hardware too (no map).
- **`scripts/grade-gb.mjs`:** `mealybug` and `cgb-mealybug`
  (`mealybug-tearoom-tests/ppu`, 300 frames, screen at LD B,B, against
  `_dmg_blob` and `_cgb_c`); reasons for each test that does not pass.
  `grade.ts` names the suites.
- **How it was tuned:** each register's write timing was swept a dot at a
  time against Mealybug, keeping only changes that fixed tests and broke
  nothing in the rest of the grader.

## Verification for M22 (local, 2026-12-05)

- `node packages/console/scripts/grade-gb.mjs`: DMG 231 / 255, Game Boy
  Color 215 / 247; every test that passed before still passes. Recorded with
  `node scripts/record-results.mjs console`.
- `cargo fmt --check`, clippy `-D warnings`, `cargo test -p glass-console`
  (16): clean.
- `npm run verify`, `check:site` (14 pages), `check:results`, console e2e
  (34, 4 screenshot tests skipped; the pixel explainer's test included) and
  hub e2e (32): pass.

## M21: more of the Game Boy collection

- **`scripts/grade-gb.mjs`:** four new suites: `wilbertpol` and
  `cgb-wilbertpol` (wilbertpol's Mooneye fork: `acceptance`, `emulator-only`,
  `misc`, by model like Mooneye) and `pictures` and `cgb-pictures` (Bully,
  Strikethrough, TurtleTests, Scribbltests, little-things firstwhite,
  cgb-acid-hell). `colourDiff` compares the DMG's shades too. The run takes
  about 45 s. What is left out, and why, is in DECISIONS S45.
- **`gb/mod.rs`:** work RAM powers on with noise (`power_on_noise`); the DMG
  boot logo and ® in VRAM (`boot_logo`); the CGB's DIV for a CGB cartridge
  (0x1E00); on CGB hardware OAM DMA blocks only its own bus.
- **`gb/ppu.rs`:** `wy_hit` (the window starts where WY equals LY, latched
  for the frame); `blank_frame` (the first frame after LCD on is drawn
  white); `dmg_rgb` and the default colourisation palettes in
  `set_dmg_on_cgb`.
- **CLI:** `--peek ADDR` prints a byte after the run.
- **Page:** `grade.ts` names the new suites; the failures table lists the
  tests that do not pass, with the reason.
- **Not passing (listed):** Strikethrough (7 px), cgb-acid-hell (2 px), and
  wilbertpol 21 on the DMG and 24 on the Game Boy Color. timer_if, for one,
  is one M-cycle late only when the interrupt arrives outside HALT, which
  is tied to the HALT exit timing that Mooneye's own tests pin.

## Verification for M21 (local, 2026-12-04)

- `node packages/console/scripts/grade-gb.mjs`: DMG 209 / 231, Game Boy
  Color 194 / 220; all 245 M20 tests still pass. Recorded with
  `node scripts/record-results.mjs console`; `check:results` current.
- `cargo fmt --check`, clippy `-D warnings`, `cargo test -p glass-console`
  (16): clean. CHIP-8 grade unchanged (9 / 9, 1 skipped).
- `npm run verify`, `check:site` (14 pages), console e2e (34, 4 screenshot
  tests skipped) and hub e2e (32): pass.

## M20: every Game Boy test ROM

- **`gb/timer.rs`:** `inc_by_write` and `hold`: a TIMA overflow from a DIV
  or TAC write reloads at once and raises the interrupt before the next
  instruction (`poke` moves it to IF).
- **`gb/cart.rs`:** the MBC1 multicart (`multicart`, `upper_shift`).
- **`gb/ppu.rs`:**
  - the latched `lyc_eq`, and `update_stat` doing nothing while the LCD is off;
  - `first_line` (no mode 2 after turning the LCD on);
  - `ly_early` (LY, the LY=LYC flag and OAM reads in a line's last M-cycle);
  - the early mode 0 and mode 2 conditions and the line-144 pulse (`cgb_hw`
    picks DMG or Game Boy Color timing);
  - `mode3_end` and `mode3_penalty` (SCX and sprites; since M24 the
    pipeline's own end, `find_mode3_end`);
  - `vram_locked` and `oam_locked` for reads, simpler checks for writes;
  - `set_dmg_on_cgb`; the power-on line is 153.
- **`gb/apu.rs`:** the wave channel counts in 2-clock units (`countdown`),
  plays from `sample`, and `wave_index` decides what the CPU reaches;
  the DMG trigger corruption. Channel 1 is on after boot.
- **`gb/mod.rs`:**
  - timed serial transfers (`serial_bits`, shifted in `tick`);
  - STAT interrupts from register writes go straight to IF;
  - the DMG DIV counter 0xABC8 and the CGB joypad lines.
- **Page:** with no failures, the grade says so instead of an empty table.

## Verification for M20 (local, 2026-12-04)

- `node packages/console/scripts/grade-gb.mjs`: 245 / 245 (DMG 126 / 126,
  Game Boy Color 119 / 119), up from 217. Recorded with
  `node scripts/record-results.mjs console`; `check:results` current.
- `cargo fmt --check`, clippy `-D warnings`, `cargo test -p glass-console`:
  clean. CHIP-8 grade unchanged.
- `npm run verify`, `check:site`, console e2e (34, 4 screenshot tests
  skipped) and hub e2e (32): pass.

## M19: on-stack replacement

- **Interpreter** (`runtime.rs`): the `Loop` arm calls `Thread::osr` (cfg
  jit, x86-64 Linux, not for scheduled threads). It is `#[inline(never)]`,
  so `step_one` stays small (see M16's inlining note).
- **JIT** (`jit/mod.rs`): `Jit.loops` counts loop entries; `Jit.osr` maps
  each compiled function's loops to entry addresses. `osr_entry` compiles at
  `OSR_AFTER`; `run_osr` runs from an entry (`run` now takes the code
  address). `Stats.osr_entries`.
- **Codegen:** `Compiled.osr` lists `(loop instruction index, offset)`. The
  prologue is `enter`, shared by the start and each OSR entry; every frame
  size disp32 is patched.
- **Bench:** `bench::Engine` (Interpreter, Jit, Osr); `glass-wasm bench`
  prints an "OSR only" column, and `--json` adds `osr_s`.
- **Tests:** `jit::tests::long_loops_move_into_compiled_code`; the benchmark
  test checks all three engines agree.

## Verification for M19 (local, 2026-12-04)

- `cargo fmt --check`; clippy `-D warnings` (std and `no_std` riscv32im):
  clean. `cargo test -p glass-wasm`: 44 pass; `-p glass-kernel` passes.
- WebAssembly 3.0 suite 65,199 / 65,199 and threads suite 551 / 551, each
  interpreted and with `--jit`. Recorded results unchanged.
- Bench (interpreted / JIT / OSR only, s): fib 0.22 / 0.005 / 0.22 (no
  loop), loop 1.10 / 0.004 / 0.005, sieve 0.46 / 0.006 / 0.006, mandel
  0.16 / 0.006 / 0.007, simd 0.90 / 0.012 / 0.012. The interpreter's times
  are unchanged.
- Glass OS rebuilt: `runtime.rs` moved, so panic locations in the VM
  changed. `cargo test -p glass-kernel --test os` and the kernel e2e (16)
  pass.
- `npm run verify`, `check:site`, `check:results`, wasm e2e (29): pass.

## M18: native tail calls in the JIT

- **`jit/codegen.rs`** (DECISIONS S42): the `ReturnCall` and
  `ReturnCallIndirect` arms. `leave` is the epilogue without `ret`, shared
  with the real epilogue. RDX carries the target's code across `leave`,
  which touches only RAX, RSP and the popped registers.
- **`jit/mod.rs`:** `helper_tail_indirect` (`Helpers::tail_indirect`).
- **Tests:** `jit::tests::tail_calls_run_in_constant_stack`.

## Verification for M18 (local, 2026-12-04)

- `cargo fmt --check`; clippy `-D warnings` (std and `no_std` riscv32im):
  clean. `cargo test -p glass-wasm`: 43 pass.
- `--jit`: WebAssembly 3.0 suite 65,199 / 65,199, now with 5,677 functions
  compiled (was 5,635); threads suite 551 / 551. `return_call.wast` and
  `return_call_indirect.wast` compile every function.
- Bench unchanged from M17 (fib 0.005, loop 0.005, sieve 0.006, mandel
  0.007, simd 0.011 s with the JIT).
- `npm run verify`, `check:results` (re-recorded: only the JIT counts
  changed), wasm and hub e2e (29 and 32): pass.

## M17: JIT values in registers

- **`jit/codegen.rs`** (DECISIONS S41): `G` holds the assembler and `vs`, the
  operand stack as the compiler sees it (`V::Slot`, `Const`, `Local`, `Reg`,
  `Flags`). `flush` writes every value to its slot. It runs before
  branches, loops, block ends, calls and every instruction still done on
  slots (the old code, unchanged, below the flush). `G::num` does integer
  and float arithmetic and comparisons on registers, and `Load`/`Store` take
  their address and value from anywhere.
- **Pinned locals:** `choose_pins` weights uses by loop depth. The prologue
  pushes r12 and rbp if used and loads pinned parameters from their slots.
  `save_pins` and `restore_pins` keep r10 and r11 across calls.
- **Calls:** a call to the function itself is a `call` to its first byte.
  The helper path's trap check is now `checked` straight after the call.
- **Watch for:** a pinned local's slot is stale while the function runs. No
  helper reads local slots today, so a new helper that does must call
  `save_pins` first (or flush them all). Only the top value may be
  `Flags`, and code between a comparison and its use must not change the
  flags: `flush` emits only moves.
- **Tests:** `jit::tests::registers_hold_values_correctly` (also run
  through the interpreter alone).

## Verification for M17 (local, 2026-12-04)

- `cargo fmt --check`; clippy `-D warnings` (std and `no_std` riscv32im):
  clean. `cargo test -p glass-wasm`: 42 pass; `-p glass-kernel` passes.
- `--jit`: WebAssembly 3.0 suite 65,199 / 65,199 (258 files), threads suite
  551 / 551. Interpreted runs are unchanged (the interpreter was not
  touched).
- Bench (interpreted / JIT, s): fib 0.22 / 0.005, loop 1.05 / 0.004, sieve
  0.47 / 0.006, mandel 0.16 / 0.007, simd 0.89 / 0.011.
- `npm run verify`, `check:site`, `check:results`: pass; recorded results
  unchanged. Glass OS rebuilt: its disk is byte-identical (the JIT is not in
  it). Wasm e2e: 29 pass. The other pages were not touched.

## M16: threads

- **Testsuite** (DECISIONS S40): WebAssembly/threads is a second shallow
  submodule at `packages/wasm/threads`; only `test/core/threads` is graded.
  The CLI names files by their path below `test/core`, so these are
  `threads/….wast`, as on the page. `npm run spec -w @glass/wasm` and
  `record-results wasm` run both testsuites; `results.json` has four suites
  (3.0 and threads, each interpreted and with the JIT) and one file list.
- **Types:** `Limits.shared` (binary flag bit 1, memories only; a trailing
  `shared` in the text format). The validator wants a maximum on a shared
  memory and no shared tables; an import must match `shared` exactly.
- **Instructions:** `Instr::Atomic(sub-opcode, MemArg)` and `AtomicFence`
  (prefix 0xFE). `atomic.rs` is the table (name, kind, type, width) and the
  semantics of loads, stores, read-modify-writes and compare-exchange; the
  interpreter's `Thread::atomic` runs them, and `wait` and `notify`.
- **Blocking:** `Store.waiters` is the wait queue (tickets, oldest first);
  `Thread.waiting` holds a blocked thread's ticket and timeout, and
  `Thread::step` makes no progress until `notify` marks the ticket woken.
  Only a `Thread::scheduled()` thread blocks; any other ends its wait at once
  (2 with a timeout, a "deadlock" trap without), since nothing could notify it.
- **Spec runner:** each script thread has a `Ctx` (registry, named modules,
  current module, definitions, children). Once a script has started a thread,
  every invoke runs in a `Slot`, and `Runner::tick` steps every slot
  (`QUANTUM` 16 instructions) and then runs one command of each idle script
  thread. When nothing can move, the oldest wait with a timeout times out;
  otherwise every wait ends in a deadlock trap. Commands other threads run are
  counted with the main command that was running.
- **Debugger:** the `thread` host (`thread_host.rs`) queues `spawn(f, arg)`
  in `Store.spawned`; `Session::drive` starts them after the step, and
  `next_turn` gives each thread `TURN` (3) steps, skipping finished and
  waiting threads. `state_json` gains `threads` (null for one thread):
  `focus` and each thread's state, function, steps and the address it waits
  on. The machine panel's Threads box lists them; the other boxes show the
  focused thread. The session's threads run at `Store.depth` 1, so a host
  callback's nested thread never collects garbage (a gap M15 left).
- **Example:** "Threads and a data race": two workers count to 50 on an
  atomic counter and a plain one; the call waits with `memory.atomic.wait32`
  until both notify it, and returns 100 and 50.
- **The JIT** refuses functions with atomic instructions.

## Verification for M16 (local, 2026-12-04)

- `cargo fmt --check`, clippy `-D warnings` (std, `no_std` riscv32im,
  glass-os-wasm): clean. `cargo test -p glass-wasm -p glass-kernel`: 41 + 7 +
  11 + 2 pass.
- WebAssembly 3.0 suite 65,199 / 65,199 (258 files) and threads suite 551 /
  551 (13 files), each interpreted and with `--jit`.
- Bench (interpreted / JIT, s): fib 0.26 / 0.009, loop 1.05 / 0.028, sieve
  0.46 / 0.015, mandel 0.16 / 0.009, simd 0.89 / 0.010: the same as M15.
  Adding the atomics arm first cost the interpreter ~30% on `loop` because
  `step_one` stopped being inlined into `Store::invoke`; `step` is now a
  wrapper around an `#[inline(always)]` `step_inline` that the invoke loop
  calls directly, and `atomic` is kept out of line.
- `npm run verify`, `check:site` (14 pages), `check:results`: pass. The
  threads submodule is ignored by ESLint like `spec/`.
- e2e: wasm 29, hub 32, kernel 16, small-c 18, compiler 80, console 34,
  tools 10, all pass. Glass OS disk rebuilt.

## M15: a garbage collector the debugger can show

- **Mark and sweep** (DECISIONS S39), in `Store::collect`. Freed objects keep
  their slot with type `FREED`, and the slot goes on `Store.heap_free`, which
  `alloc` reuses lowest address first. An object's address never changes, so
  `anyref` payloads stay valid.
- **Who collects:** `Store::invoke` counts its depth (`Store.depth`), and a
  thread started at depth one or less (or by the debugger) is `outer`. Only an
  outer thread collects, after the instruction that asked for it
  (`GcStats.wanted`), so a thread nested in a host call or a JIT frame never
  frees what an outer frame still holds.
- **Roots** (`Thread::collect`): the thread's value stack, frame locals and
  pending results; then the store's globals, tables whose top is `any`,
  element segments of `any` references, exception fields and `externref`
  boxes. Marking uses a work list, not recursion.
- **Trigger:** once live objects reach `max(GcStats.next, GC_MIN)`, with
  `GC_MIN` 1,024 and `next` twice what survived the last collection.
- **Debugger:** `state_json` gains `heap` (null until something is allocated):
  live objects, collections, freed, and the first 24 objects with up to 16
  field values each. The Heap box in the machine panel shows it; the new
  "Garbage collection" example sums 1,500 squares through throwaway arrays and
  keeps every 100th number in a list.
- **Test:** `the_collector_frees_garbage_and_keeps_what_is_live` keeps a
  100-node list in a global through 100,000 turns of garbage and checks the
  list's sum, that it collected more than ten times, and that the heap stayed
  under 4,096 slots.

## Verification for M15 (local, 2026-12-04)

- The wg-3.0 testsuite: 65,199 / 65,199, interpreted and with the JIT
  (5,635 functions compiled, 986 left to the interpreter).
- `cargo test -p glass-wasm` (38) and `-p glass-kernel` pass; fmt and clippy
  are clean (std, no_std RISC-V, `glass-os-wasm`).
- `glass-wasm bench`: the answers agree. fib 27x, loop 41x, sieve 26x,
  mandel 20x, simd 89x.
- `npm run verify`, `check:site`, `check:results` and the e2e suites of
  wasm (new: the heap test), hub, kernel and Small C pass.
- Glass OS's disk was rebuilt.

## M14: WebAssembly 3.0, part 3 (garbage collection)

- **Types** (DECISIONS S38): `Module.defs` runs parallel to `Module.types`
  and holds each type's structure (`CompType`: func, struct, array), its
  declared supertype, whether it is final, and its recursion group. The
  binary (`rec`, `sub`, `sub final`, `struct`, `array`, packed `i8`/`i16`)
  and text formats (`(rec …)`, `(sub final? $t …)`, `(field $f …)`) both
  fill it.
- **Equivalence and subtyping:** a recursion group's key is its structure,
  with references inside the group written as positions in it. The store
  gives each new group consecutive canonical ids (`Store.type_defs`). The
  validator (`Types`) and the store both implement `TypeCtx`, which is what
  `heap_sub` needs: a defined type's kind, and the supertype chain. Function
  types are compared by canonical id, not by signature, in imports,
  `call_indirect` (interpreter and JIT) and casts.
- **Values:** `Value::AnyRef(Option<u32>)`, whose 32 bits say an `i31`, a host
  reference converted from `externref`, or an object's address in
  `Store.heap`. An `externref` made from an `anyref` holds an index into
  `Store.boxes`.
- **Instructions:** all of them (struct, array, `ref.test`, `ref.cast`,
  `br_on_cast(_fail)`, conversions, `ref.i31`, `i31.get_*`, `ref.eq`), run
  by `Store::gc_op`, which constant expressions share.
- **The JIT** leaves to the interpreter any function using GC instructions,
  and every function of a module whose types, globals or tables mention the
  `any` hierarchy (a value crossing into compiled code would lose its
  hierarchy).
- **No collector yet:** objects live as long as the store (M15 adds one).
- **Grade: 65,199 / 65,199**, all 258 files, interpreted and with the JIT.

## Verification for M14 (local, 2026-12-03)

- The wg-3.0 testsuite: 65,199 / 65,199, interpreted and with the JIT
  (5,635 functions compiled, 986 left to the interpreter).
- `cargo test -p glass-wasm` (37) and `-p glass-kernel` pass; fmt and clippy
  are clean (std, no_std RISC-V, `glass-os-wasm`).
- `glass-wasm bench`: the answers agree. fib 27x, loop 29x, sieve 28x,
  mandel 18x, simd 86x.
- `npm run verify`, `check:site`, `check:results` and the e2e suites pass.
- Glass OS's disk was rebuilt.

## M13: WebAssembly 3.0, part 2

- **Typed function references** (DECISIONS S37):
  - `ValType::Ref(RefType { nullable, heap })` replaces funcref/externref;
    `HeapType` has the abstract types of 3.0 (GC's included) and `Type(i)`;
  - `call_ref`, `return_call_ref`, `ref.as_non_null`, `br_on_null`,
    `br_on_non_null`; `ref.func` is `(ref $t)`;
  - non-nullable locals must be set before `local.get` (tracked per block);
  - a table may have an initial value, in both formats;
  - the validator checks by subtyping (`heap_sub`, `val_sub`).
- **Canonical types.** Each module type gets a key; the store gives equal keys
  one index, and an instance's types point at those indices. So two modules'
  `(ref $t)` are the same exactly when their types are equivalent, and import
  checks, `call_indirect` and `call_ref` compare canonical types.
- **Exceptions:** tags (section 13, import and export kind 4), `throw`,
  `throw_ref`, `try_table` with its four catch clauses, `exnref`.
  - A thrown exception is stored on the `Store` (`exns`, `pending_exn`) and
    travels as the trap "uncaught exception". `Thread::step` catches it and
    unwinds labels and frames to the nearest `try_table` with a matching
    clause, then branches to its label.
  - It crosses host functions, nested `Store::invoke` and JIT frames as a
    trap, so nothing between needs to know about it.
  - The spec runner understands `assert_exception`.
- **The JIT** also leaves to the interpreter functions with typed function
  references or exceptions (773 of 6,390 in the suite).
- **Grade: 64,417 / 65,199**, 238 of 258 files, interpreted and with the JIT.
  Every file of part 2 passes, except 3 commands of `exceptions/tag.wast`
  that use `rec`. The 782 failures are GC's.
- Glass OS's disk was rebuilt (its `wasm` program is this VM).

## Verification for M13 (local, 2026-12-03)

- The wg-3.0 testsuite: 64,417 / 65,199 in 258 files, interpreted, and with
  the JIT in release and debug builds (5,617 functions compiled, 773 left to
  the interpreter).
- `cargo test -p glass-wasm` (36) and `-p glass-kernel` pass. fmt and clippy
  are clean: std, no_std RISC-V and `glass-os-wasm`.
- `glass-wasm bench`: the answers agree. fib 28x, loop 45x, sieve 16x,
  mandel 23x, simd 100x.
- `npm run verify`, `check:site`, `check:results` and the e2e suites pass.

## M12: WebAssembly 3.0, part 1

- **New in Glass Wasm** (DECISIONS S36):
  - tail calls;
  - extended constant expressions;
  - multiple memories (a memarg's 0x40 flag, a memory index on every memory
    instruction);
  - 64-bit memories and tables (`i64` addresses, u64 offsets and sizes
    throughout, checked additions);
  - relaxed SIMD, with one fixed answer for each instruction (the SIMD
    sub-opcode is now a `u16`);
  - the text format's annotations and `$"quoted"` identifiers.

  The validator follows each memory's and table's address type.
- **The grade moved to the `wg-3.0` testsuite**, all of `test/core` (258
  files): **63,685 / 65,199**, the same interpreted and with the JIT.
  - Every directory of part 1 passes in full: `simd` 25,990,
    `relaxed-simd` 77, `multi-memory` 912, `memory64` 8,686.
  - The 1,514 failures are in the files for typed references, exceptions and
    GC (`gc/`, `exceptions/`, `call_ref`, `br_on_null`, `type-rec` and so on),
    plus `bulk-memory/table-sub.wast` (subtyping). Each will turn green with
    parts 2 and 3.
  - 35 commands of the old 2.0 suite now fail on purpose, because 3.0 changed
    their answer.
- **`glass-wasm spec <dir>` recurses into subdirectories** and names files by
  their path (`memory64/load64.wast`). The page's in-browser run uses the
  same names. The runner learned `(module definition …)`,
  `(module instance …)` and `(either …)`.
- **The JIT** leaves three kinds of function to the interpreter (681 of 6,086
  in the suite): those with tail calls, those in a module with several
  memories, and those using a 64-bit memory or table.
- Glass OS's disk was rebuilt (its `wasm` program is this VM).

## Verification for M12 (local, 2026-12-03)

- The wg-3.0 testsuite: 63,685 / 65,199 in 258 files, interpreted, and with
  the JIT in release and debug builds (5,405 functions compiled, 681 left to
  the interpreter).
- `cargo test -p glass-wasm` (35) and `-p glass-kernel` (20) pass. fmt and
  clippy are clean: std, no_std RISC-V and `glass-os-wasm`.
- `glass-wasm bench`: the answers agree. fib 27x, loop 25x, sieve 32x,
  mandel 24x, simd 88x.
- `npm run verify` passes; `check:site` covers 14 pages; `check:results`
  finds all six members current.
- e2e: Glass Wasm 25 (all 258 files run in the browser match the recorded
  counts), hub 32, kernel 16, Small C 18.

## M11: Game Boy Color

- **Glass Console's Game Boy becomes a Game Boy Color** for cartridges that
  ask for one (DECISIONS S35). It adds double speed, VRAM and WRAM banks,
  palette memory, the background attribute map, CGB sprite priority, VRAM DMA,
  the CGB's power-on state and its sound differences, and FF72–FF77.
  `GameBoy::with_model` and the CLI's `--dmg`/`--cgb` force a model.
- **Graded in a second battery:** 108 / 119 on the Game Boy Color, with
  cgb-acid2 pixel for pixel, Blargg 30 / 32 and Mooneye 77 / 86. The DMG
  stays at 109 / 126. `results.json` has one suite per machine.
- **The page:**
  - it draws the CGB's 15-bit colours;
  - it shows the 16 palettes (on a canvas, because of the CSP) and both tile
    banks;
  - the OAM table shows CGB palettes and banks;
  - the pixel explainer names the palette, bank and colour.

  cgb-acid2 is bundled (MIT).

## M10: SIMD

- **Glass Wasm is all of WebAssembly 2.0** (DECISIONS S34): `v128` and the
  236 fixed-width SIMD instructions, from one table in `crate/src/simd.rs`
  (name, sub-opcode, kind) that the decoder, parser, validator, interpreter,
  disassembler and JIT all read. Float lanes reuse the scalar float code, so
  NaN and rounding behave exactly as the scalar instructions do.
- **The testsuite now includes `test/core/simd/`**: 148 files, **54,006 /
  54,006** commands, interpreted and with the JIT (5,106 functions compiled,
  none left to the interpreter). The page runs all 148 in the browser.
- **The JIT's slots are 16 bytes.** Native SSE2 for v128.const, loads and
  stores, splats, lanes, and integer and bitwise lane arithmetic; a helper for
  the rest. Moves are sized by type: mixing widths stalled store forwarding
  and cost 4x to 8x until fixed. `glass-wasm bench` has a `simd` benchmark
  (about 100x).
- The debugger shows v128 values as `i32x4 0x… ×4` and takes them as arguments
  in hex. Glass OS's disk was rebuilt (its `wasm` program is this VM).

## Verification for M10 (local, 2026-12-03)

- The spec testsuite with SIMD: 54,006 / 54,006 in 148 files interpreted, and
  with the JIT in release and debug builds (5,106 functions compiled, none
  refused).
- `cargo test -p glass-wasm` (35) and `-p glass-kernel` (20) pass; fmt and
  clippy clean, std and no_std RISC-V (and `glass-os-wasm`).
- `glass-wasm bench`: answers agree; fib 15x, loop 29x, sieve 27x, mandel 21x,
  simd 109x (a noisy shared machine; scalar results match M9 in an A/B run).
- `npm run verify`: pass; `check:site`: 14 pages; `check:results`: all six
  members current.
- e2e: Glass Wasm 25 (all 148 files run in the browser match the recorded
  counts), hub 32, kernel 16, Small C 18.

## Verification for M9 (local, 2026-12-02)

- The 2.0 spec testsuite: 28,018 / 28,018 interpreted, and with the JIT in
  release and debug builds (3,580 functions compiled, none refused).
- `cargo test -p glass-wasm` (32) and `-p glass-kernel` (20, Glass OS's 7
  included) pass; fmt and clippy clean, std and no_std RISC-V.
- `glass-wasm bench`: answers agree; 17x to 38x.
- `npm run verify`: pass; `check:site`: 14 pages; `check:results`: all six
  members current.
- e2e: Glass Wasm 25 (the whole 2.0 suite run in the browser matches the
  recorded one; axe clean in dark and light), hub 32, kernel 16, Small C 18.

## Verification for M8 (local, 2026-12-02)

- `cargo test -p glass-wasm`: 32 pass. Formatting and clippy are clean, and
  so are the no_std RISC-V build and the browser build.
- The spec testsuite passes 19,270 / 19,270 interpreted, and with the JIT in
  both release and debug builds. `record-results wasm --check` is current.
- `glass-wasm bench`: every answer agrees with the interpreter.
- `npm run verify`: pass; `npm run check:site`: 14 pages; e2e: Glass Wasm 25
  and hub 32 pass.
- Glass OS's disk was rebuilt (its `wasm` program is Glass Wasm's VM, which
  changed); its 7 known-answer tests pass and the kernel's results are current.

## Verification for M7 (local, 2026-12-01)

- `npm run verify`: pass (every package); `npm run check:site`: 14 pages.
- Glass Language Tools results check: current; the grade gives 32 / 32.
- The `.vsix` built twice is byte-identical, and `unzip -t` is clean.
- e2e: tools 10 and hub 32 pass, axe clean in dark and light at 1440 and 375.
- visual-check (tools, its hub page, the hub): 0 violations, 0 off-origin
  requests, 0 animations with reduced motion.
- Not verified here: installing the `.vsix` in VS Code itself, which cannot
  run in this environment. Its client is tested against the real server
  through a stand-in for the VS Code API (NEEDS-VIN has the one-minute check).

## Verification for M6b (local, 2026-12-01)

- `npm run verify`: pass (every package).
- `cargo test -p glass-kernel`: 20 pass, including Glass OS's 7; `cargo test -p glass-wasm` 27 pass;
  `npm run spec -w @glass/wasm`: 19,270 / 19,270 commands after the no_std change.
- clippy and fmt clean: glass-wasm (std and no_std for riscv32im), glass-kernel, `os/wasm`.
- `node packages/kernel/scripts/build-os.mjs` twice: identical `public/os/` (reproducible).
- `npm run check:site` (12 pages) and `npm run check:results` (all five members): pass.
- e2e: kernel 16, hub 32, wasm 25 pass; axe clean in dark and light at 1440 and 375.
- visual-check: 0 axe violations, 0 off-origin requests, 0 animations with reduced motion.

## Verification for M6a (local, 2026-12-01)

- `cargo fmt`, `cargo clippy -D warnings` (native and wasm32) and 10 crate tests
  pass; riscv-tests 141 / 141 with 1 skip; `results.json` recorded.
- Unit tests: Glass Kernel 4; hub's render tests updated (Glass Kernel is live,
  Language Tools is the planned example).
- e2e: Glass Kernel 10 pass across 1440px and 375px (2 skipped: the screenshot
  generator).

## Verification for M5b (local, 2026-12-01)

- 14 crate tests, 38 console unit tests, the CHIP-8 grade 9 / 9 and the Game Boy
  grade 109 / 126 recorded in `results.json`.
- e2e: Glass Console 32 pass across both pages (3 skipped: the screenshot
  generators).

## Verification for M5a (local, 2026-12-01)

- `cargo fmt`, `cargo clippy -D warnings` (native and wasm32) and 8 crate tests
  pass; the grade is 9 / 9 with 1 skip; `results.json` recorded.
- Unit tests: Glass Console 19 (and every other package's, unchanged).
- e2e: Glass Console 16 pass (2 skipped: the screenshot generator), hub and
  pipeline 32, Glass Wasm 25.
- `npm run verify`, `check:site` (9 pages) and `check:results` (all four
  members) pass.

## Verification for M4 (local, 2026-11-26)

- `npm run verify` passes. Unit tests: glass-ui 11, wasm-encode 6, Glass
  Compiler 251, Glass Wasm 30 (crate 26), Small C 29, hub 8.
- c-testsuite 220 / 220 on both engines; `results.json` recorded.
- `npm run check:site` passes on 7 pages.
- e2e: Small C 18 pass (2 skipped: the screenshot generator), hub and pipeline
  32, Glass Wasm 25, Glass Compiler 80 (4 skipped).
- `visual-check` on the Small C page and its hub page: 0 axe violations, 0
  off-origin requests, 0 reduced-motion failures in both themes.
- `design-review`, 2 rounds: fixed touch targets for tree and instruction rows
  (48px on touch screens) and moved the new spacing onto the kit tokens. Left:
  the Run panel's output box is mostly empty for short programs (nit).

## Verification for M1 (local, 2026-11-26)

- `npm run verify` passes: typecheck, lint, 11 + 167 + 8 unit tests, build.
- `npm run check:site` passes (3 pages), and `npm run check:results` passes.
- Glass Compiler e2e: 72 pass, 4 skipped (the screenshot generator).
- Hub e2e: 20 pass, covering axe, both themes, both widths, no-JS and navigation.
- `visual-check` skill on all three pages at 375, 768 and 1280, dark and light:
  see the qa report in the PR description.

## Verification for M2 (local, 2026-11-26)

- `cargo fmt --check`, `cargo clippy -D warnings` (native and wasm32) and 22
  Rust unit tests pass.
- Spec testsuite: 19,270 / 19,270, and `results.json` is current.
- `npm run verify` passes: lint, typecheck, unit tests (glass-ui 11,
  compiler 167, wasm 11, hub 8), and the build of every package.
- `npm run check:site` passes on 5 pages.
- e2e:
  - Glass Wasm 25 pass, including the full testsuite run in the browser.
  - Hub 24 pass.
  - Glass Compiler 72 pass, 4 skipped (the screenshot generator).
- `visual-check` on the Glass Wasm page and the hub pages: 0 axe violations, 0
  off-origin requests, 0 reduced-motion failures. `design-review` found no
  blockers or highs after fixing the edge-to-edge spec card and the open-blocks
  box.

## Verification for M3 (local, 2026-11-26)

- Unit tests:
  - Glass Compiler: 251 (84 new for the back end).
  - Glass Wasm: 27 (crate: 25).
  - Hub: 8.
  - glass-ui: 11.
- e2e:
  - Glass Compiler: 80 pass (new `wasm-stage.spec.ts`), 4 skipped.
  - Hub and pipeline: 28 pass.
  - Glass Wasm: 25 pass.
- `check:site` passes on 5 pages.
- `visual-check` on Glass Compiler and Glass Wasm: 0 axe violations, 0
  off-origin requests, 0 reduced-motion failures.
- `design-review`: fixed constant comments being cut off on phones and
  unreadable raw `i64` values in Glass Wasm (now decoded as Pane values).

## Known issues

- Very wide syntax trees (long programs) still need horizontal scrolling below
  40% zoom.
- CSP `frame-ancestors` can't be set from a meta tag, and GitHub Pages can't send
  headers, so pages could be framed by another site.
- The vendored `visual-check` script launches Playwright's expected Chromium
  build. In this sandbox, run it with `PLAYWRIGHT_BROWSERS_PATH` pointing at a
  folder that symlinks `chromium_headless_shell-<expected>` to the installed
  build (see next-session.md).

## Done and verified

- Glass Compiler live at https://vincentwesley.github.io/glass-compiler/, with all
  old links and `#code=` share links unchanged.
- Glass Wasm live at `/glass-compiler/wasm/`: the WebAssembly 2.0 testsuite,
  SIMD included, passes (54,006 / 54,006), and it debugs compiled Pane and C
  programs.
- Pane → WebAssembly in Glass Compiler (M3).
- Small C at `/glass-compiler/small-c/`: c-testsuite 220 / 220 on two engines.
  Verified live after the deploy: it runs, shows its grade, and opens in Glass
  Wasm with exit status 0.
- Glass Console at `/glass-compiler/console/`: the CHIP-8 (9 / 9 graded test
  ROMs) and the Game Boy at `/console/gameboy/` (235 / 259 since M23; the
  Game Boy Color 218 / 250; every Blargg, Mooneye and acid2 test passes;
  Gambatte's tests 1,490 / 1,873 and 2,375 / 3,352 since M26).
- Glass Kernel's machine at `/glass-compiler/kernel/`: riscv-tests 141 / 141
  graded, 1 skipped.
- Glass Language Tools at `/glass-compiler/tools/` (M7): 32 / 32
  known-answer LSP sessions; the `.vsix` is on the page.
- Glass Wasm's JIT (M8, command line, x86-64 Linux): the 2.0 spec testsuite
  28,018 / 28,018 with every function compiled; 18x to 40x faster than the
  interpreter.
- Glass OS on Glass Kernel's machine (M6b): systest
  46 / 46, every Pane and C example prints its page's output inside it, and
  "Follow a program" goes from source to a running process.
- Series monorepo with glass-ui, the hub, per-package CI and the deploy of the
  assembled site.
- Research, plan, decisions, acceptance checks, notices and owner steps written.

## Not done, and why

- The JIT runs only on Linux x86-64 in the command-line build (it has values in
  registers since M17, tail calls since M18 and on-stack replacement since
  M19). Floating-point min/max, rounding and conversions go
  through helpers.
- The VS Code extension has not been installed in a real VS Code (impossible
  here), and is not on the Marketplace or Open VSX (that needs Vin's accounts).
  The language server has no workspace-wide features (Pane programs are one
  file) and no semantic tokens; the grammar colours the code.
- The RISC-V machine has no physical memory protection (PMP), no compressed
  instructions or floating point, and no PLIC (the UART interrupt is wired
  straight to SEIP) (S26, S28).
- Glass OS is deliberately small: one directory, no log, no copy-on-write fork,
  no demand paging (the stack is a fixed 64 KiB), no multiple harts, no
  networking. WebAssembly programs get stdout and exit only: the `c` and `pane`
  hosts have no stdin or files yet.
- The Game Boy passes every graded test ROM (S44) but has no link cable
  partner, keeps the MBC3 clock only while it runs (emulated time), and runs DMG cartridges on the Game Boy Color
  without the boot ROM's colourisation.
- Glass Console runs CHIP-8 only: SUPER-CHIP and XO-CHIP (and so the scrolling
  test) are out of scope.
- Small C leaves out threads and atomics, `_Complex`, `setjmp`, wide-character
  library functions, computed goto and `sizeof` of a variable-length array, and
  `long double` is a `double` (DECISIONS S17). Its programs have no files: the
  `c` host gives them stdout and exit only, on Glass OS too.
- Pane string ordering in WebAssembly is by code point. It differs from the VM's
  UTF-16 order only for characters above U+FFFF against U+E000 to U+FFFF
  (DECISIONS S16).
- Wasm proposals beyond 3.0 and threads (memory64 is in; stack switching,
  shared-everything threads and so on): not attempted.
- e2e tests run locally, not in CI. That's a deliberate saving of Actions
  minutes (house rule); CI runs typecheck, lint, unit tests, builds and the site
  check.

## What needs Vin

- Nothing is required. If `main` has branch protection, update the required
  check names, now including **Glass Wasm**, **Small C**, **Glass Console**,
  **Glass Kernel** and **Glass Language Tools** (NEEDS-VIN.md, Recommended 1).
- Optional: try the `.vsix` in VS Code once, and publish it to the Marketplace
  and Open VSX with your own accounts (NEEDS-VIN.md, M7).
