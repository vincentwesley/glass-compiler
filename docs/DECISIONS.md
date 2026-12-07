# Decisions: the Glass series

Series-wide decisions, numbered S1, S2 and so on. Glass Compiler's own decisions
(D1–D21) now live in
[`packages/compiler/docs/DECISIONS.md`](../packages/compiler/docs/DECISIONS.md).
Each entry says what we chose, why, and what would change our mind.

## S1. npm workspaces plus a Cargo workspace, no task runner

The root `package.json` declares `"workspaces": ["packages/*"]`. Rust crates join one
root `Cargo.toml` workspace. We use no Turborepo, Nx or pnpm.

- npm is already the house tool. It keeps one committed lockfile and
  `npm ci --ignore-scripts` keeps working unchanged.
- With about eight packages and a shallow graph, a task runner's cache saves
  seconds, but it would add a binary dependency with its own install and update
  story.
- Per-package isolation comes from CI path filters (S7) and from each package
  owning its scripts (`typecheck`, `lint`, `test`, `build`). The root runs them all
  with `npm run <script> --workspaces --if-present`.
- **Revisit if** a full local `npm run verify` takes over about two minutes, or the
  graph gets deep.

## S2. Keep the repo name and the Pages URL; the series lives under it

| Path | What |
| --- | --- |
| `/glass-compiler/` | Glass Compiler, exactly where it has always been |
| `/glass-compiler/series/` | The hub: the series, the pipeline, and a page per member |
| `/glass-compiler/wasm/` | Glass Wasm (from milestone 2) |
| `/glass-compiler/small-c/`, `/kernel/`, `/console/`, `/tools/` | Later members, each once it exists |

- Pages project-site URLs do not redirect after a repo rename (RESEARCH §2).
  Renaming to `glass` would break every existing link, including the portfolio,
  DevPulse, the GitHub profile and shared `#code=` links. A meta-refresh workaround
  loses the fragment.
- Keeping the compiler at the root path means nothing that works today can break.
- **What would change it:** a custom domain (for example `glass.vwesley.dev`). Then
  the hub could move to `/` and the compiler to `/compiler/`. This is optional and
  written up in `NEEDS-VIN.md`. Nothing in the code hard-codes the
  `/glass-compiler/` prefix outside `site.config.mjs` (see S5).

## S3. Layout: one folder per member under `packages/`

```
packages/
  glass-ui/     shared debugger kit (TypeScript + CSS, no framework)
  compiler/     Glass Compiler (Pane → tokens → tree → bytecode → VM)
  hub/          the series site
  wasm/         Glass Wasm: crate/ (Rust VM, CLI) + web/ (debugger page)
  ...           small-c, kernel, console, tools as they arrive
site.config.mjs every page's base path and status, read by the builds and the hub
scripts/        site assembly and checks shared by all packages
```

Each member keeps its own `package.json`, README, LICENSE, tests, docs and page.
Rust lives inside its member (`packages/wasm/crate`) rather than in a separate
`crates/` tree, so a member is one folder you can read top to bottom.

## S4. glass-ui is framework-free source, consumed directly

`@glass/ui` ships TypeScript and CSS. Each app's Vite build bundles it, so there is
no separate build step and no published artefact. It holds only what at least two
pages use, extracted from Glass Compiler and kept behaviour-identical:

- **dom:** `h()`, roving tabindex, `revealInPanel`.
- **Store:** a typed state container.
- **Highlighter:** the mint, lavender and peach selection classes.
- **Stepper:** step back/forward, play, speed, the timeline scrubber with tick marks.
- **Panels:** stack slots and labelled value lists.
- **Theme toggle and tour engine.**
- **Styles:** tokens, base, components, the debugger panel CSS.
- **Brand:** the draggable logo and the credits card.

A new panel type joins glass-ui when its second user arrives: the memory hex view
and register file come with Glass Wasm. No React, so the kit carries no runtime
dependency and works under the strict CSP.

## S5. Shared page chrome is static HTML, injected at build time

`glass-ui/vite` exports a small Vite plugin. It replaces marker comments such as
`<!-- glass:credits -->` in each page's `index.html` with the shared credits card,
sign-off and series nav. Every page then has the same footer and credits with no
JavaScript (they work in `<noscript>`), and there is no inline script or style.
Base paths and member status come from `site.config.mjs`, so the hub's cards and
each page's "part of the Glass series" link can't drift apart.

## S6. Every page ends with the house credits card

The credits card (`vendor/house/credits/`) goes at the bottom of every page,
Glass Compiler included. Glass Compiler already has the draggable sign-off, so per
UPGRADING step 6 the card's static logo and "Logo by" block are left out and the
sign-off sits in the card's brand slot. The card's kit token names (`--fg`,
`--bg-elev`, `--firefly`, …) are mapped onto the project's tokens in
`glass-ui/styles/tokens.css`. Nothing is copied twice and nothing is recoloured.

## S7. CI: one workflow per package, one deploy

- `ci-<package>.yml` runs on PRs and pushes to `main`, filtered by `paths:` to
  the package, `glass-ui` (for its dependents), the root lockfile and its own
  workflow file. A change to Glass Wasm doesn't run Glass Compiler's checks.
- `ci-glass-ui.yml` runs glass-ui's own tests.
- `deploy.yml` builds the whole site, because a Pages artefact is the whole site.
  It runs only on `main` and when site sources change.
- Actions stay SHA-pinned with `permissions: contents: read`. No
  `pull_request_target`. Minutes are limited, so CI confirms rather than tests:
  everything is verified locally before a push (house rule).

## S8. Rust to Wasm with cargo alone, and a narrow CSP change

- Crates build with `cargo build --target wasm32-unknown-unknown --release`. They
  export a small C-style API over linear memory, and a hand-written TypeScript
  loader (about 100 lines, unit-tested) wraps it. No wasm-pack or wasm-bindgen
  (RESEARCH §1).
- Pages that run Wasm add `'wasm-unsafe-eval'` to `script-src`. It allows
  compiling WebAssembly and nothing else; JavaScript `eval` stays blocked.
- Since M3 that includes Glass Compiler, which runs its WebAssembly back end
  on the browser's own engine to check it matches the VM, and (since M4) Small
  C, which runs the programs it compiles. The hub keeps the exact original
  policy, and `check-site` enforces which pages may add it.
- Small C is also the only page allowed `worker-src 'self'`: its Run panel runs
  the program in a Web Worker so a program that never ends can be stopped
  (S19). `check-site` enforces that too.

## S9. Glass Wasm reads the official testsuite itself

- `packages/wasm/spec` is a shallow git submodule of
  [WebAssembly/spec](https://github.com/WebAssembly/spec) pinned at tag `wg-1.0`
  (moved to `wg-2.0` by S33)
  (977f970), and the tests are its `test/core`. (The WebAssembly/testsuite mirror
  has no tags, and its `main` mixes in 2.0 and 3.0 features; the spec repo's
  `wg-1.0` tag is the exact 1.0 snapshot the mirror copies.)
- The VM includes its own `.wast` parser (RESEARCH §5). The same Rust code runs
  the suite in `cargo test`, in the CLI and in the browser.
- The page shows passes per `.wast` file, computed live. A committed
  `results.json` from the CLI is the fallback and lets the hub show the count
  without loading the VM.
- Results are never edited by hand. A test that is skipped is listed with its
  reason.

## S10. Build order

The order follows the brief, with one refinement: **the Pane-to-Wasm backend comes
right after the Wasm interpreter reaches its first milestone**, before the
interpreter is complete. Two reasons:

1. The backend only needs the integer, control-flow, locals, globals and call
   subset that milestone 2 grades.
2. The backend, the interpreter and Node's own WebAssembly give three independent
   implementations that cross-check each other early.

## S11. Names, licences and credit

- npm packages are `@glass/<member>`, all `private: true` (nothing is published
  to npm).
- Every package and the root carry the MIT LICENSE: `Copyright (c) 2026 Vin's
  Atelier (Vincent Wesley)`.
  - The brief asks for the studio name.
  - The house rules keep the legal name where it's legally needed, which a
    copyright line is.
  - Writing both satisfies both.
- Every `author` field is `Vin, Vin's Atelier (https://vwesley.dev)`, and Cargo
  `authors` uses the same string.
- Every third-party item (npm dependency families, fonts, testsuites, ROMs) is
  listed in the root `THIRD_PARTY_NOTICES.md`.

## S12. Docs: series docs at the root, member docs in the member

- `docs/`: series research, plan, decisions, acceptance, handover, the next-session
  note and the owner's to-do list.
- `packages/<member>/docs/`: that member's own design notes.
- `docs/screenshots/` stays where it is, because the README and possibly
  external pages link to it.

## S13. The debugger replays instead of recording

Stepping backwards and scrubbing ask the VM for "the machine after step n". The
session re-runs the call from a fresh instance and stops at n. A run is
deterministic, so this is exact, and it costs nothing in memory. Glass Compiler
stores a snapshot per step, which is fine for its small VM; WebAssembly programs
touch up to 64 KiB pages of memory, so snapshots would cost too much. Measured on 2026-11-26 with the VM itself
running as WebAssembly in Node, it does about 34 million steps a second. A
replay to step 199,000 of a loop took 11.6 ms (a full run for the total plus the
partial run), so scrubbing anywhere under the step limit is instant. The limit
was 200,000 steps; M4 raised it to 1,000,000 because a C program's printf runs
thousands of instructions (the trace costs 8 bytes a step, so 8 MB at most).
A compact per-step
trace (function, pc) of the full run drives the timeline ticks and "follow
selection".

## S14. How the testsuite is graded

- `assert_return*` results are compared bit for bit, with NaN patterns as the
  spec defines them.
- `assert_trap` and `assert_exhaustion` need the trap message to start with the
  expected text, as the reference interpreter checks.
- `assert_malformed`, `assert_invalid` and `assert_unlinkable` pass when the
  module is rejected at the right stage: text or binary decoding, validation, or
  linking and instantiation. Wording isn't compared. Independent implementations
  word their errors differently, and the reference runner doesn't require it
  either.
- Nothing is skipped. If a test is ever skipped, it is listed on the page with
  its reason.

## S15. Pane to WebAssembly: values in the module, five host services

Glass Compiler compiles Pane to a WebAssembly 1.0 module
(`packages/compiler/src/lang/wasm/`).

- **Values are NaN-boxed `i64`s.**
  - A number is its own `f64` bits. NaN results are made canonical, so they
    never collide with a box.
  - nil, false, true, strings (a pointer to `[len][UTF-8]`), functions (arity
    and table index) and "not declared yet" are tags in the unused NaN space.
  - One value type means every Pane function is `(i64…) → i64`, so dynamic
    calls are a `call_indirect`.
- **The runtime library lives inside the module.** About 40 small functions
  (`$rt.add`, `$rt.lt`, `$rt.quote`, …) implement Pane's rules in WebAssembly:
  types, `+` on text, equality, comparisons, and the VM's exact error messages,
  JSON-style quoting included. They are visible and steppable in Glass Wasm.
- **The host provides only:**
  - the shared memory;
  - printing a line;
  - stopping with an error;
  - formatting a number;
  - the exact float remainder (WebAssembly 1.0 has no `f64.rem`).

  Number formatting must match JavaScript's `String(n)` and `toPrecision(12)`
  digit for digit. That is a bignum-sized algorithm, so it belongs in a host
  library, like libc's printf. Two implementations exist: JavaScript
  (`host.ts`) and Rust (`pane_host.rs`, `jsnum.rs`). The Rust one is tested
  against JavaScript on 100,000 random values, ties included.
- **Debug info** goes in custom sections that any engine ignores:
  - the standard `name` section;
  - `glass.source` (the Pane text);
  - `glass.map` (a UTF-8 source offset for every instruction);
  - `glass.globals` (Pane's variable names).
- **Graded three ways.** Every example and every runtime-error case gives
  identical output and error text on the bytecode VM, on the browser's or
  Node's own WebAssembly, and on Glass Wasm.

## S16. Where the WebAssembly build may differ from the VM (on purpose)

- **Step limits.** The VM stops at 10,000 steps and Glass Wasm at 1,000,000, but a
  browser's own engine has no limit. So Glass Compiler only runs the module on
  the browser's engine when the VM finished, and a runaway loop can never freeze
  the tab.
- **String ordering.** The VM compares strings by UTF-16 code units (JavaScript);
  the module compares UTF-8 bytes, which is code-point order. They differ only
  when comparing a character above U+FFFF with one between U+E000 and U+FFFF.
  Matching JavaScript exactly would need UTF-16 conversion in every comparison,
  so the difference is documented here instead.


## S17. Small C: what it is, and the target it compiles for

- **Scope.** Most of C11 as real programs use it, in the shape of chibicc
  (RESEARCH §4): a lexer, a preprocessor with Prosser's hide-set algorithm, a
  recursive-descent parser that types every node as it builds it, and a code
  generator straight to WebAssembly. Written in TypeScript so it runs in the
  page. GNU extensions that c-testsuite uses are supported (statement
  expressions, `, ## __VA_ARGS__`, range designators, `__attribute__` is
  skipped). Left out: threads and atomics, `_Complex`, `setjmp`, wide-character
  library functions, computed goto, `sizeof` of a variable-length array.
- **Target: wasm32, ILP32**, as clang's wasm32: `char` 1 (signed), `short` 2,
  `int` and `long` 4, `long long` 8, pointers 4. `long double` is a plain
  `double` (clang uses 128 bits; nothing here needs it, and a software 128-bit
  float would dwarf the rest of the library).
- **The C library is C**, compiled by Small C with each program, and only the
  functions a program reaches are kept (a hello world is about 9 KB). This keeps
  the "see through" promise: printf is there to read in Glass Wasm. Its `%f`,
  `%e` and `%g` print a double's exact value, expanded with big-number
  arithmetic, rounded half to even as glibc does; the maths functions use
  fdlibm's polynomial kernels.
- **Shared encoder.** The WebAssembly encoder moved from Glass Compiler to
  `packages/wasm-encode` now that two compilers use it.

## S18. Small C's code shape

- **Locals.** A scalar whose address is never taken lives in a WebAssembly local
  with its C name. Arrays, structs, unions and address-taken variables live in a
  stack frame in linear memory, addressed from `$__fp`; the global `$sp` is the
  stack pointer (1 MiB of stack, checked on entry: overflowing prints "stack
  overflow" and exits with 139). Constant offsets fold into loads and stores.
- **Control flow.** Structured wherever C is: `if`, loops and `switch` become
  `block`/`loop`/`if`, and a dense `switch` one `br_table`. A function with
  `goto`, or with case labels below the top of its `switch` (Duff's device),
  becomes numbered blocks under one loop: `$__pc` names the block to run next
  and `br_table` jumps to it. A statement expression with labels gets its own
  such loop. Readable where possible, correct everywhere.
- **Calls.** Arguments after `...` go into an area in the caller's frame, passed
  as a last parameter; `va_list` is a pointer into it. Structs are passed as the
  address of a copy, and returned through a hidden first parameter. A function
  pointer is an index into the table, which starts at 1 so a null function
  pointer traps.
- **Memory.** Static data from 1024 (so small null-pointer offsets read zeros
  rather than live data), then the stack, then the heap, which malloc grows with
  `memory.grow` up to 128 MiB.

## S19. The `c` host: two imports, files in memory

- A compiled program imports exactly two functions from module `c`:
  `write(fd, ptr, len)` for stdout and stderr, and `exit(code)`. Its memory is
  its own export. The page's JavaScript host and Glass Wasm's `c_host.rs`
  implement the same two, and the tests run every example on both.
- `exit` ends the run with a status. Glass Wasm shows it as **Exited** with the
  status, not as a trap.
- There is no input, and `fopen` opens files in memory that last until the
  program ends. Glass Kernel (M6) will give C programs a real file system.
- The page runs programs in a Web Worker and stops one still running after four
  seconds, so an endless loop never freezes the tab.

## S20. How Small C is graded

- c-testsuite's `single-exec` suite (220 programs from tcc and scc), pinned as a
  submodule. A test passes when its combined stdout and stderr equal the
  `.expected` file byte for byte and it exits with status 0, the suite's own
  rule.
- Every test runs twice: on Node's WebAssembly engine and on Glass Wasm (with a
  5-billion-step cap; the 8-queens test takes 1.1 billion). The two must agree,
  and `results.json` records any test where they don't.
- Skips are only for tests that can never pass on this target, each with its
  reason. None were needed: all 220 pass. Anything not passing is listed on the
  page with the compiler's message.
- The test programs are never shipped in the site (some are LGPL, from tcc);
  only their names, counts and results are.

## S21. Glass Console: Rust, one crate, CHIP-8 before the Game Boy

- The machines are Rust compiled to WebAssembly, in one crate
  (`packages/console/crate`, no dependencies), with the same C-ABI-over-memory
  pattern as Glass Wasm (S8). CHIP-8 alone would be fine in TypeScript, but the
  Game Boy needs Rust's speed, and one crate keeps one build and one API style.
- M5 ships in two pull requests: M5a, the CHIP-8 machine and its page; M5b, the
  Game Boy in the same page and crate.
- **CHIP-8 behaves like the COSMAC VIP** (the original interpreter) by default:
  the six quirks Timendus's suite checks (VF reset, memory increment, display
  wait, clipping, shifting VY, jumping with V0). Every quirk can be switched on
  the page. Bundled programs load with the settings their authors wrote them for,
  taken from the CHIP-8 Archive's own metadata (Octo's options).
- Fx0A waits for a key to be pressed **and released**, as the VIP does.
- The machine keeps 600 frames (10 s) of whole-machine snapshots, so stepping
  back is exact; a CHIP-8 machine is about 6 KiB. Each pixel remembers the
  instruction that last flipped it, which is what the page's pixel explainer shows.
- The page starts running unless the reader prefers reduced motion; sound is off
  until switched on.

## S22. How Glass Console is graded

- Timendus's CHIP-8 test suite, pinned as a submodule
  (`packages/console/chip8-test-suite`). Its README shows a reference picture of
  the correct final screen for each test; those pictures are 64×32 screens
  scaled 12×. `scripts/grade-chip8.mjs` runs each ROM headless in the release
  CLI and compares the final screen with the picture **pixel for pixel**.
- Tests that need input are driven the way the README says a person would:
  0x1FF picks the menu item, keys 1 and 6 are held for the keypad tests, a key
  is pressed and released for Fx0A.
- The beep test can't be graded by picture: it is graded from the buzzer, frame
  by frame. On its own it must beep SOS (three short, three long, three short),
  and with B held it must sound the whole time and stop when B is released.
- The scrolling test is skipped, with that reason: it needs SUPER-CHIP or
  XO-CHIP, and Glass Console is a COSMAC VIP CHIP-8.

## S23. ROMs: what is bundled and what is only used for testing

- **Bundled:** only freely licensed programs. M5a ships seven from the CHIP-8
  Archive, which places everything in it under CC0, credited on the page, in
  `public/roms/CREDITS.txt` and in THIRD_PARTY_NOTICES. M5b adds two Game Boy
  cartridges with their licence texts in `public/gb/LICENSES.txt`:
  NovaSquirrel's Conway's Life (zlib; built from its source with RGBDS after a
  mechanical syntax update, marked as altered as the zlib licence asks) and Matt
  Currie's dmg-acid2 (MIT).
- **Used at test time only:** test suites under licences that would need more
  than a credit to redistribute (Timendus's suite is GPL-3.0), or with no
  licence at all (Blargg's Game Boy tests). They stay git submodules, or for the
  Game Boy a pinned download (c-sp/gameboy-test-roms v7.0, checked against its
  SHA-256, unpacked into a git-ignored folder), and are never copied into the
  repository or the site; only results are.
- Commercial ROMs are never hosted, linked or downloaded. Visitors can open their
  own files; they never leave the browser.

## S24. The Game Boy

- **Every memory access is a cycle.** Each read or write the CPU makes first
  advances the timer, the picture processor, the sound unit and OAM DMA by one
  M-cycle (4 clocks); internal delays (a taken jump, a push) tick explicitly. So
  timing tests see each access on the cycle it happens, without a cycle table.
- **No boot ROM.** Nintendo's boot ROM is not ours to ship, so the machine
  starts in the state the DMG boot ROM leaves (registers, I/O, DIV).
- **OAM DMA** has its setup cycle and then holds a bus for 160 cycles: the CPU
  reads the byte being copied from the bus DMA is using (external or video),
  0xFF from OAM, and anything else normally. Mooneye's timing tests rely on it.
- **The picture processor draws a line at a time** (until M22: S46 replaced it
  with a pixel pipeline), at the end of mode 3, with a
  fixed 172-dot mode 3. That is right for every game-visible effect dmg-acid2
  checks, but not for tests that time mode 3 to the dot (it varies with scroll
  and sprites on hardware). Each pixel remembers its layer, tile, row, column,
  sprite and colour for the page's pixel explainer.
- **Sound:** four channels, the frame sequencer, sweep, envelopes, lengths,
  DMG power-off rules; mixed to 48 kHz stereo, played only when switched on.
- **Cartridges:** no MBC, MBC1, MBC2, MBC3 (its clock since M23, S47) and MBC5. The ROM
  is shared between snapshots.
- **Rewind:** a snapshot at the start of each frame (about 50 KiB; five seconds
  kept). One instruction back restores the frame's snapshot and replays the
  instructions before it: exact, because the machine is deterministic.
- **One page each:** `/console/` is the CHIP-8, `/console/gameboy/` the Game
  Boy, from the same crate and WebAssembly module. They link to each other.

## S25. How the Game Boy is graded

- From the pinned collection c-sp/gameboy-test-roms v7.0
  (`packages/console/scripts/fetch-gb-tests.mjs`), run headless by
  `scripts/grade-gb.mjs` through the release CLI:
  - **Blargg's tests** report "Passed" or "Failed" over the serial port or in
    cartridge RAM (A000, after the DE B0 61 signature); `halt_bug` and
    `mem_timing-2` report only on screen and are compared with their reference
    pictures. Graded: cpu_instrs, instr_timing, mem_timing, mem_timing-2,
    halt_bug and dmg_sound (CGB-only tests are left out).
  - **Mooneye's tests** end with LD B,B and pass with 3 5 8 13 21 34 in
    B C D E H L. Only tests written for the original Game Boy are graded: the
    suite names the models a test is for after its last dash (G is the DMG), so
    tests for the Super Game Boy, Game Boy Color and the rest are counted as
    "not for the DMG" and left out, not failed.
  - **dmg-acid2**'s screen must equal its reference picture pixel for pixel.
- Every test that does not pass is listed on the page with what happened. Nothing
  is skipped by hand.

## S26. Glass Kernel's machine

- **RV32, not RV64.** Sv32's two-level page table fits on screen and in a
  reader's head; every address is eight hex digits. xv6's ideas carry over
  unchanged. Extensions: I, M, A, Zicsr, Zifencei; no compressed instructions
  (C) and no floating point, so every instruction is one aligned word.
- **One crate, no dependencies** (`packages/kernel/crate`), like the other Rust
  members: `rv/` the hart and board, `elf.rs` the loader, `web.rs` the browser
  API, `main.rs` a CLI that runs a program and prints the result as JSON.
- **The board is QEMU `virt`-shaped** so a kernel written for it reads like the
  real thing: RAM at 0x8000_0000, CLINT (msip, mtimecmp, mtime) at 0x0200_0000,
  a 16550-style UART at 0x1000_0000, and the `virt` test device at 0x0010_0000
  as the power switch (0x5555 off, 0x3333 failure). No PLIC or disk yet: they
  come with the kernel (M6b) when something needs them.
- **Privilege:** M, S and U; medeleg and mideleg; mstatus with MPRV, SUM, MXR,
  TVM, TW and TSR; vectored or direct trap vectors; interrupts taken in the
  spec's priority order. Accessed and dirty bits are set by the hardware
  (Svadu behaviour). Misaligned loads and stores are done a byte at a time
  (allowed by the spec); atomics must be aligned.
- **One tick, one instruction.** mtime advances once per step; WFI skips ahead
  to the timer. Deterministic, so stepping back restores a snapshot (every
  20 000 ticks, 32 kept) and replays, re-feeding typed keys at the ticks they
  arrived.
- **Demo programs are ours, in assembly,** assembled with clang and committed
  as ELF files so the page builds without clang. The build is reproducible
  (no build IDs, no absolute paths).

## S27. How Glass Kernel is graded

- **riscv-tests**, the suite RISC-V hardware and simulators are checked
  against, pinned as a submodule (BSD-3-Clause). `scripts/grade.mjs` reads each
  suite's own test list from its Makefrag, assembles every test with clang for
  rv32ima and links it with the suite's own environment:
  - `p`: physical memory, machine mode; tests switch to S and U themselves;
  - `v`: the user tests again, in user mode under the suite's small C kernel,
    which pages them in through Sv32 page faults.
- A test passes when it writes 1 to `tohost` (riscv-tests' host interface,
  served by the machine: exit codes, characters and the write system call).
- Graded: rv32ui, rv32um, rv32ua (p and v), rv32mi (p) and rv32si (p).
  Skipped, with the reason: rv32mi-p-pmpaddr (no physical memory protection).
- The `v` environment needs two small adjustments that change no test: the
  freestanding declarations its C includes (`scripts/libc-headers/`), and no
  small-data section, so its kernel's variables do not land in the test's own
  data page (lld places `.sbss` there; GNU ld does not).

## S28. Glass OS, the kernel on Glass Kernel's machine

- **An xv6-shaped kernel in C** (`packages/kernel/os/`), built with clang for
  rv32ima like the demo programs. xv6 (MIT) is the reference for its shape,
  names and system call numbers, so xv6's book still explains it, and some
  parts follow xv6's code closely; xv6's licence notice ships beside the
  source (`os/LICENSE-xv6`) and in THIRD_PARTY_NOTICES. It is smaller: one
  CPU, no locks, one directory, no log (about 3,000 lines with comments, the
  shell and the programs).
- **A small machine-mode shim, the kernel in supervisor mode.** `entry.S`
  delegates every exception and interrupt it can, keeps the timer (only M can
  set `mtimecmp`) and passes timer interrupts on as STIP, as RISC-V's SBI does.
- **No locks: one hart, and the kernel runs with interrupts off.** A process
  leaves the CPU only at sleep, exit or yield after a timer interrupt from user
  mode. The scheduler waits with `wfi` with interrupts still off (the hart
  wakes on a pending interrupt anyway) and only then lets it be taken, so no
  wakeup can slip in between: an earlier version lost one this way.
- **The kernel is mapped in every address space** (RAM and devices as 4 MiB
  superpages without the U bit), so a trap from user mode needs no page-table
  switch and no trampoline. Each process has its own page table below
  0x1000_0000: its ELF segments from 0x1000 with their permissions, a guard
  page, 64 KiB of stack, then the heap. Page 0 is never mapped.
- **The file system** is xv6's idea cut down: 4 KiB blocks (the page size and
  the disk's unit), one root directory, 64 inodes, 12 direct blocks and one
  indirect, write-through buffer cache, no log (this machine never loses
  power mid-write). `mkfs` is in the machine's crate, and a test checks it
  agrees with `fs.h`.
- **The machine grew what a kernel needs:** a disk controller that moves a
  whole block at once; RAM and disk kept in 4 KiB pages so snapshots share
  unchanged pages (16 MiB of RAM, still 32 snapshots); the UART's receive
  interrupt delivered straight as SEIP, with no PLIC. Both shortcuts are
  stated in the crate's docs. Writing the kernel also found a machine bug: a
  `csrs mip` while a key waited copied the UART's line into the software SEIP
  bit for good. The privileged spec says read-modify-writes of mip see only
  the software bit; the machine now does, with a regression test.
- **The page reads the kernel as a debugger would**: the process table is
  decoded from RAM through the kernel's symbols (`proc`, `current`, `ticks`,
  `cons`), each process's address space from its page table, and the files
  straight off the disk. A unit test boots the kernel in the browser build and
  checks the decoding.

## S29. Small C and Pane programs on Glass OS: Glass Wasm, compiled for RISC-V

- **The question was how Small C programs run on the kernel** (PLAN M6b):
  give Small C a RISC-V backend, or run its WebAssembly. Chosen: run the
  WebAssembly with **Glass Wasm's own interpreter, compiled for the RISC-V
  machine** as a user program (`os/wasm`, installed as `wasm`). It is the
  series' pipeline made literal (Pane or C → WebAssembly → Glass Wasm →
  Glass Kernel), it runs Pane programs too, and it reuses a VM already graded
  by the WebAssembly spec testsuite instead of adding a second compiler
  backend to grade.
- **Glass Wasm's crate gained a `std` feature (on by default).** Without it
  the VM core (decoder, validator, interpreter, the `c` and `pane` hosts) is
  `no_std` + `alloc`; the text format, the spec runner, the debugger and the
  CLI stay std-only. Exports maps became `BTreeMap` everywhere. Hosts can be
  built without a `Runner` (`c_host::exports`, `pane_host::exports`), and a
  `Store::echo` hook streams output instead of buffering it.
- **Float maths without libm.** `core` lacks sqrt, trunc, floor, ceil and
  nearest, so `fmath.rs` does them in integer arithmetic, correctly rounded;
  with `std` the std versions are used. A test checks the two give identical
  bits on 300,000 random inputs and the edge cases, and the full spec
  testsuite still passes.
- **The target is `riscv32im-unknown-none-elf`** (Rust ships it; there is no
  prebuilt `rv32ima` std for this toolchain), which runs on the machine's
  RV32IMA. The program is a non-default member of the root workspace (so its
  build does not depend on where the checkout is), linked with the C programs'
  `user.ld`, and has a small size-class allocator over `sbrk`. 246 KB.
- **The shell runs `name.wasm` when there is no program called `name`**, so
  typing `fizzbuzz` runs `wasm fizzbuzz.wasm`. The disk carries every example
  from Glass Compiler's and Small C's pages, compiled by those compilers at
  build time, each beside its source.

## S30. How Glass OS is graded, and built

- **Known answers, booted headless.** `glass_kernel::os::Os` boots the
  committed kernel and disk and types at the shell over the UART, exactly as
  the page does. `cargo test -p glass-kernel --test os`:
  - `systest` (a user program) checks every system call, including bad
    pointers, bad descriptors, pipes larger than their buffer, files spanning
    blocks, exec with arguments, kill and page faults: 46 checks;
  - every Pane and C example prints exactly its page's expected output;
  - files, pipes and redirection; ps, background jobs, kill, Control-C, init
    restarting the shell; strace; halt powers the machine off.
- `scripts/record-results.mjs kernel` records the systest checks and the
  examples beside riscv-tests, and the hub shows them.
- **Reproducible and committed.** `scripts/build-os.mjs` builds the kernel and
  programs (clang 18), the `wasm` program (the pinned Rust), the examples (the
  workspace's compilers) and the disk image (`glass-kernel mkfs`), with no
  build IDs or absolute paths. `public/os/kernel.elf` and `disk.img` are
  committed so the page builds without clang; CI rebuilds them and fails if
  they differ. That needs the same compiler: the kernel's CI job is pinned to
  `ubuntu-24.04` (clang 18.1.3), because `ubuntu-latest` moved to 26.04 and
  clang 21, which generates different code. Moving to a newer clang means
  rebuilding `public/os/` with it and moving the runner in the same change.

## S31. Glass Language Tools

- **Its own parser, not Glass Compiler's.** The compiler's parser drops a
  statement at the first mistake, which is right for a compiler and wrong for
  an editor (a broken `let` would hide its name from hover and rename). The new
  parser (`packages/tools/src/service/syntax.ts`) reads the compiler's tokens
  (the same lexer) and keeps going in matklad's resilient-LL style: missing
  pieces become `Missing` nodes, unusable tokens a `Bad` statement, each
  mistake reported once. Tests check it accepts every example with no errors.
- **The compiler's rules, checked against the compiler.** The resolver mirrors
  `compiler.ts` (late-bound globals, block-scoped locals, parameters sharing the
  body's scope) and gives its compile-time errors in its exact words; a test
  compares the two. Warnings for what fails at run time (undeclared names, a
  global used before its `let` has run, wrong argument counts) quote the VM's
  own messages, so the editor and the run say the same thing.
- **Rename is checked by re-resolving.** The renamed program is parsed and
  resolved again, and the rename is refused unless every reference still
  points where it did (no capture either way).
- **The formatter works on tokens,** so it never loses a comment, and every
  example is already formatted (a test). It refuses programs with syntax errors
  rather than guess.
- **LSP and JSON-RPC by hand, no libraries.** The server is about 270 lines
  over the language service, with one transport for stdio and one in memory.
  The VS Code extension has its own small client (no `vscode-languageclient`),
  and the `.vsix` is zipped by a 60-line writer (no `vsce`): the build has no
  new runtime dependencies, only `@types/vscode` for type checking. Both are
  reproducible (fixed zip dates).
- **Graded by known-answer sessions.** `tests/lsp/cases.mjs` scripts 32 real
  sessions; `scripts/grade.mjs` runs each against the bundled server over stdio
  and compares every message and the exit code with `tests/lsp/expected.json`.
  The answers were recorded from the server and then read and checked by hand
  (that review fixed reference order and completion details). The same cases
  run in memory in the unit tests.
- **VS Code itself cannot run here,** so the extension is tested against the
  real server through a stand-in for the VS Code API that records what it
  registers. Installing the `.vsix` in VS Code once is listed for the owner
  (NEEDS-VIN), as is publishing, which needs their accounts.
- **The playground runs the server in the page,** joined by an in-memory
  channel, and logs every message with its size on the wire. No worker, so the
  page's CSP stays as strict as the others'.

## S32. Glass Wasm's JIT

- **In the command-line build, on Linux x86-64 only.** The page stays an
  interpreter: being stepped through is its point, and a browser cannot run
  machine code we write. The feature is `jit` (on by default; elsewhere it
  builds to nothing).
- **One pass, static slots, a template JIT.** WebAssembly validation fixes the
  operand-stack height at every instruction, so every operand lives in a slot of
  a separate value stack whose offset is known while compiling. No register
  allocation, no intermediate form: each instruction is a few moves and one
  operation. A call's arguments already sit where the callee's locals begin, so
  calls between compiled functions copy nothing.
- **Native where it is simple, the interpreter's code where it is subtle.**
  Integer arithmetic (with explicit checks where x86 would fault and WebAssembly
  traps: division by zero, MIN / -1), comparisons, locals, memory with bounds
  checks, branches, `br_table`, direct calls, and f32/f64 add, sub, mul, div and
  comparisons (SSE2 rounds as IEEE 754 does; NaN comparisons through the parity
  flag) are native. Everything else (min/max, rounding, float conversions,
  globals, host and indirect calls, `memory.grow`) calls a Rust helper that runs
  the interpreter's own code, so every function compiles and nothing is
  reimplemented twice.
- **W^X without dependencies.** Code memory is mapped with `mmap` and switched
  between writable and executable with `mprotect` (declared from libc, which
  `std` links already); it is never both.
- **Traps unwind to the entry.** The entry stub saves the stack pointer; a trap
  jumps to an exit stub that restores it and returns a code, which becomes the
  interpreter's own `Trap` with its message. Helpers keep their trap aside.
  Call depth is limited as the interpreter's is ("call stack exhausted").
- **Hot functions.** The interpreter counts calls and compiles a function at
  the threshold given to `Jit::new`. The grading run and the benchmarks use 1
  (compile before the first call) so every function is exercised; tests also
  run with thresholds of 2, 3 and 5, mixing compiled and interpreted calls both
  ways. There is no on-stack replacement: a long loop in a function called once
  runs compiled only if that function was compiled before it was entered.
- **Re-entrancy and Rust's aliasing rules.** Compiled code calls helpers, which
  run the interpreter, which runs compiled code. The JIT's state is therefore
  reached through raw pointers, one statement at a time, never through a `&mut`
  held across such a call. An early version held one; the compiler then
  assumed a value it could not see change did not change and dropped a write,
  and the spec testsuite caught it (call_indirect.wast).
- **Graded by the same testsuite:** `spec --jit` passes 19,270 / 19,270 with
  2,886 functions compiled and none refused, in release and debug builds, and
  is recorded beside the interpreter's run. `bench` compares four programs,
  checks the answers agree, and prints the times (18x to 40x here); times are
  in the README, not in results.json, since they depend on the machine.

## S33. WebAssembly 2.0, and the 2.0 testsuite replaces the 1.0 one

- **Scope.** Everything in WebAssembly 2.0 except SIMD: sign-extension
  operators, non-trapping float-to-int conversion, multi-value (block types
  that name a function type, blocks with parameters, several results),
  reference types (`funcref`/`externref` values, several tables, `select t`,
  `ref.*` and `table.*`), bulk memory (`memory.copy/fill/init`, `data.drop`,
  `table.copy/init`, `elem.drop`), passive and declarative segments and the
  data count section. In the binary and text formats, the validator, the
  interpreter, the debugger and the JIT. Several memories stay invalid (that
  is 3.0). SIMD is a later milestone: 128-bit values touch every layer.
- **The testsuite submodule moves to `wg-2.0`** (fffc6e1), `test/core` without
  its `simd/` directory: 90 files, 28,018 commands, all passing. The 1.0
  suite is not kept beside it: 47 of its commands now fail *because* 2.0
  changed the rules they test (multi-value results are valid; `call_indirect`'s
  reserved byte is a table index; `(data $m …)` names a segment, not a memory;
  out-of-bounds active segments trap after earlier segments are written
  instead of making the module unlinkable; several tables are valid). Grading
  against both would mean shipping two machines.
- **Result patterns.** The spec runner's expected results are a value, a NaN
  class, or "any non-null function reference" (`(ref.func)`).
- **One implementation of the store instructions.** Table, segment and
  bulk-memory instructions and saturating truncation live in
  `runtime::exec_store_op`, used by the interpreter's `step` and by the JIT's
  `helper_store_op`. References are native in the JIT: a slot holds the store
  address plus one, so `ref.null` is 0 and `ref.is_null` a compare. Block
  parameters needed no copying: they already sit in the block's first slots,
  and an `if`'s else branch finds them untouched because the then branch did
  not run. With the JIT, all 3,580 functions compile; none is left to the
  interpreter.
- **Bounds are checked before anything is written** (2.0 semantics: a
  `memory.copy` or `table.init` that would run off the end traps and changes
  nothing; at instantiation, segments are applied in order, so earlier ones
  stay written when a later one traps).
- `GLASS_JIT_WHY=1` prints why the JIT refused a function, if one ever is.

## S34. SIMD

- **Scope.** All of 2.0's fixed-width SIMD: the `v128` type and its 236
  instructions (loads with extension, splat and zero; lane loads and stores;
  shuffles and swizzles; lane extract and replace; integer, saturating,
  bitwise, float, comparison, conversion and dot-product arithmetic). Relaxed
  SIMD is a later proposal and not attempted.
- **One table.** `simd::SIMD_OPS` lists every instruction once (sub-opcode,
  name, kind), sorted by sub-opcode for binary search. The decoder, the text
  parser, the validator, the interpreter, the disassembler and the JIT read
  it; nothing else has a list of SIMD opcodes.
- **A v128 is `[u8; 16]`, little-endian**, as in linear memory, so a load is
  a copy and lanes are slices. **Float lanes go through the scalar float
  instructions** (`exec_num` with the scalar opcode), so NaN propagation,
  rounding and `min`/`max` signed-zero rules are the ones the scalar suite
  already grades.
- **The interpreter pays for it:** `Value` grew from 16 to 24 bytes, about
  15% slower on the scalar benchmarks. Accepted: boxing v128 or splitting the
  stack would cost more code than it saves, and the JIT is the fast path.
- **The JIT's slots grew from 8 to 16 bytes**, and every move is sized by its
  type. The first version moved whole 16-byte slots everywhere and was 4x to
  8x slower on the scalar benchmarks: a 16-byte load from a slot just written
  by an 8-byte store cannot be forwarded and waits for the store to retire.
  With typed moves the scalar benchmarks match M9 within noise.
- **Native SSE2 where it is plain:** `v128.const`, `v128.load`/`store`,
  splats, lane extract and replace, `not`, `bitselect`, and the integer and
  bitwise lane operations SSE2 has one instruction for. Unaligned `movups`
  loads into registers first, so slots need no 16-byte alignment. Everything
  else calls `helper_simd`, which runs the interpreter's `simd::exec_instr`:
  one implementation, graded twice.
- **The site carries the SIMD testsuite too:** 58 more `.wast` files, about
  7 MB, fetched only when the visitor presses "Run the testsuite".

## S35. The Game Boy Color

- **Which machine.** A cartridge whose header byte 0x143 has bit 7 set gets a
  Game Boy Color; any other gets a DMG. Real CGBs run DMG cartridges in a
  compatibility mode that colours them from a table in Nintendo's boot ROM.
  We don't ship that ROM or copy its table, so DMG cartridges run as a DMG.
  The command line can force either model (`--dmg`, `--cgb`). The DMG grade
  uses `--dmg`, because Blargg's ROMs say they also suit a Game Boy Color.
- **What is modelled:**
  - double speed (KEY1 and STOP, with DIV reset; the CPU and timer run twice
    as fast, the PPU and sound do not);
  - two VRAM banks and eight WRAM banks;
  - palette memory with auto-increment (blocked in mode 3);
  - the background attribute map (palette, tile bank, X and Y flip, priority);
    sprites' own palette and bank;
  - the CGB's priority rules: LCDC bit 0 makes sprites always win, and sprite
    order follows OAM unless OPRI says otherwise;
  - general and H-blank VRAM DMA, which stall the CPU 8 M-cycles per block;
  - the CGB's power-on registers and DIV (Mooneye's boot tests fix both);
  - the sound unit's CGB differences: power-off clears the length counters,
    and nothing is writable while off;
  - FF72–FF77.
- **Not modelled:**
  - the time a speed switch takes;
  - the DMG-compatibility palettes;
  - the infrared port;
  - the exact power-on state of every I/O register (boot_hwio-C).
- **Colour on screen.** The PPU keeps each pixel's 15-bit colour beside its
  shade (DMG shades map to four greys there). The page draws the 15-bit colour
  on a Game Boy Color, widened as `(x << 3) | (x >> 2)` (cgb-acid2's rule).
  The DMG keeps the house greens.
- **Graded with the same collection** (c-sp/gameboy-test-roms v7.0), in a
  second battery run with `--cgb`:
  - Blargg's CPU, timing and cgb_sound tests;
  - halt_bug, mem_timing-2 and interrupt_time against their CGB pictures,
    colour for colour;
  - cgb-acid2 pixel for pixel;
  - Mooneye's tests whose names include C, `cgb` or `cgbABCDE`, plus those
    for every model.

  The DMG's grade is unchanged. **cgb-acid2 is bundled** (MIT, by the same
  author as dmg-acid2) as the page's colour example.

## S36. WebAssembly 3.0, part 1

WebAssembly 3.0 was finished in September 2025. Glass Wasm takes it in three
parts. **Part 1 (M12)** covers the features that need no new kind of value:
- tail calls (`return_call`, `return_call_indirect`);
- extended constant expressions (`i32`/`i64` `add`, `sub` and `mul`, and any
  earlier global);
- multiple memories;
- 64-bit memories and tables;
- relaxed SIMD;
- the text format's annotations `(@…)` and quoted identifiers `$"…"`;
- the testsuite's `(module definition …)`, `(module instance …)` and
  `(either …)`.

**Part 2** is typed function references and exception handling. **Part 3** is
garbage collection.
- **Following 3.0, not 2.0.** Where 3.0 changed an answer, Glass Wasm gives
  3.0's. Some modules 2.0 rejected are now valid: a second memory, `i32.add`
  in a global initialiser, the 0x40 memarg flag. Some limits are now caught by
  the validator instead of the parser: a 32-bit memory's size, and its offset.
  No switch keeps the old answers. 35 commands of the 2.0 suite expect them.
- **Graded by the whole 3.0 testsuite.** The submodule moves from tag `wg-2.0`
  to `wg-3.0`. `glass-wasm spec <dir>` now reads the directory and its
  subdirectories, and names each file by its path below it
  (`memory64/load64.wast`). The grade is all of `test/core`: 258 files,
  including those for parts 2 and 3. Their failures stay in the count until
  those parts land, with each file's reason in the page's table. A grade
  limited to what passes would hide how much of 3.0 is missing.
- **Relaxed SIMD is deterministic.** The standard lets each relaxed
  instruction pick among a few results. Glass Wasm always picks the same one,
  the first choice the spec lists:
  - the plain SIMD instruction where there is one (swizzle, truncation, min,
    max, q15mulr);
  - multiply then add, not fused, for madd and nmadd;
  - a bit select for laneselect;
  - signed bytes, with 16-bit wrapping, for the dot products.

  The same machine therefore gives the same answer in the browser, on the
  command line, with the JIT and in Glass OS. The SIMD opcode field widens to
  16 bits for these (sub-opcodes from 0x100).
- **Tail calls in the interpreter.** A tail call replaces the caller's frame,
  so a loop of tail calls runs in constant stack (`return_call.wast` runs
  1,000,000 deep). The JIT leaves three kinds of function to the interpreter,
  which runs them as before (S32's mixing):
  - functions with tail calls;
  - functions in a module with more than one memory;
  - functions using a 64-bit memory or table.

  Native tail calls need a frame layout that can be overwritten in place.
  They are left for later, with JIT registers.
- **64-bit addresses.** Addresses, offsets and sizes are u64 everywhere in the
  interpreter, with checked additions, so an offset of 2^64 − 1 traps instead
  of wrapping. A 64-bit memory may declare up to 2^48 pages. A memory is still
  one `Vec<u8>`, so growing past what the host can allocate fails (returns −1)
  as the standard allows.

## S37. WebAssembly 3.0, part 2: typed function references and exceptions

- **One reference type.** `ValType::Ref(RefType { nullable, heap })` replaces
  `funcref` and `externref`, which are now shorthands. `HeapType` already
  names GC's abstract types (`any`, `eq`, `i31`, `struct`, `array`, `none`)
  so part 3 adds behaviour, not another type change. Until then a defined
  type is always a function type.
- **Type equivalence by canonical index.** Each module type gets a key (its
  structure, with references to its own module's types written as their
  canonical indices). The store keeps one index per key, and an instance's
  types are rewritten to those indices. Equality of types is then equality
  of values, which is what import matching, `call_indirect` and `call_ref`
  need. Today every type is its own recursion group; GC's `rec` groups will
  make the key the group's, plus the index within it.
- **Exceptions travel as a trap.** A thrown exception is stored on the store
  and the interpreter returns the trap "uncaught exception". The step that
  sees it unwinds that thread's labels and frames to the nearest `try_table`
  with a matching catch. A thread with no handler passes the trap on, so it
  goes through host functions, nested invocations and JIT code unchanged;
  the next interpreted thread out picks it up. Alternatives were a separate
  result type through every call path, or teaching the JIT to unwind; both
  cost more than the feature is worth here.
- **The JIT refuses `try_table`, `throw`, `throw_ref` and the typed reference
  instructions.** Those functions run interpreted. A thrown exception can
  still cross JIT frames, as a trap.
- **Grading.** `assert_exception` passes when an exception escapes the
  invocation. Exceptions keep the tag's identity by store address, so two
  instances of one module have different tags, as the spec says.

## S38. WebAssembly 3.0, part 3: garbage collection

- **Structure beside signatures.** `Module.types` keeps every type's
  signature (empty for structs and arrays), so the code that only cares about
  function types is unchanged. `Module.defs` adds each type's structure and
  place in the hierarchy; a missing entry is a plain function type, which is
  what the text parser's implicit types are.
- **Recursion groups canonicalised as wholes.** A group's key is its types'
  structure, with references inside the group written as positions and
  references outside it as canonical ids. Equal keys are the same group
  (iso-recursive equivalence). Function types are compared by canonical id
  everywhere, since two groups can hold the same signature and still differ.
- **Subtyping needs context.** `heap_sub` and `val_sub` take a `TypeCtx`: the
  validator's (module indices) or the store's (canonical ids). Only the
  validator, casts, tables and default values need to know whether a defined
  type is a function, struct or array. Elsewhere a reference is its payload,
  and a null is any null.
- **One 32-bit payload for `anyref`.** An `i31` sets the top bit; a host
  reference converted from `externref` sets the next one; anything else is an
  object's index in the store's heap. So `ref.eq` is equality of payloads,
  and tables, globals and the JIT's slots keep holding one number.
- **No collector yet.** Objects are never freed; a store lives for one page
  run or one spec file. A collector needs the roots of every thread,
  including threads nested in host calls and JIT frames, so it waits for a
  milestone of its own that the debugger can also show. (Done in M15: S39.)
- **The JIT stays out of GC.** It refuses GC instructions, and every function
  of a module whose types, globals or tables mention the `any` hierarchy.
- **Grading.** The runner accepts the GC result patterns (`ref.struct`,
  `ref.array`, `ref.i31`, `ref.eq`, `ref.any`, `ref.extern`) and
  `ref.host n`. Any null satisfies an expected null, since validation fixes
  which hierarchy it is in.

## S39. A garbage collector the debugger can show

- **Mark and sweep, not copying.** An object's address is its index in the
  store's heap, and that index is the `anyref` payload held in stacks,
  locals, globals, tables and the JIT's slots. Moving objects would mean
  rewriting all of them, so freed slots are kept on a free list instead and
  reused lowest first, which keeps addresses small and the heap view stable.
- **Only the outermost thread collects.** `Store::invoke` counts how deep it
  is. A thread started from a host call (the `c` host, `call_ref` from host
  code) or from a JIT frame sees a depth above one and never collects, so no
  frame can hold a reference the collector can't see. The outer thread
  collects between instructions, when no nested call is running.
- **Roots.** That thread's value stack, every frame's locals and its pending
  results; every global; every table whose top type is `any`; the element
  segments not yet dropped; the fields of thrown exceptions; and the boxes
  that wrap `any` values converted to `externref`. Marking follows struct and
  array fields and is iterative, so a long list can't overflow the Rust stack.
- **When.** Allocation asks for a collection once the live objects reach a
  threshold: at least 1,024, then twice what survived the last collection.
  The request is served after the current instruction. Amortised cost stays
  linear and small programs never collect.
- **Deterministic.** Collections happen at the same steps on every run, so the
  debugger's replay to any step (S5) sees the same heap.
- **Shown.** The debugger's Heap box appears once a program allocates: live
  objects, collections so far and objects freed, then the first 24 objects by
  address with their fields. The garbage-collection example makes 1,500
  throwaway pairs and keeps every 100th number in a list.
- **Graded by** the whole testsuite (still 65,199 of 65,199, interpreted and
  with the JIT) and a stress test that keeps a 100-node list live through
  100,000 iterations of garbage and checks the heap stays small.

## S40. Threads: shared memory, atomics, wait and notify

- **Graded by the proposal's own testsuite.** Threads are not in 3.0, so
  `wg-3.0` has no tests for them. WebAssembly/threads does, in
  `test/core/threads` (13 files: every atomic instruction, `wait` and
  `notify`, and litmus tests whose scripts start threads). It is a second
  shallow submodule, `packages/wasm/threads`, pinned to a commit. Only that
  directory counts: the rest of that repository is an older copy of the core
  testsuite (it still rejects multiple memories, for one), which `wg-3.0`
  replaces.
- **Turns on one host thread, not host threads.** The interpreter is a
  stepper already, so each WebAssembly thread is a `Thread` and a scheduler
  steps them in turn, a few instructions each, in a fixed order. Every
  instruction is therefore atomic, which is a legal execution (sequential
  consistency is the strongest the memory model allows), the store needs no
  locks, the same code runs in the browser, in Glass OS on RISC-V and on the
  command line, and a run is the same every time, so the debugger can replay
  it to any step (S5). The cost: no speed-up from more cores, and only some
  of the interleavings a real machine could produce are ever seen.
- **Waiting.** `memory.atomic.wait` on a shared memory, with the expected
  value there, parks the thread with a ticket in the store's wait queue and
  gives up its turn. `notify` wakes up to `count` tickets on that address,
  oldest first, and the woken thread resumes with 0. Time is not modelled:
  when no thread can run, the oldest wait with a timeout times out (2); if
  none has one, the waiting threads end in a "deadlock" trap instead of
  hanging the page. A thread that runs alone (a plain `invoke`, a host
  callback, a program graded with `run_to_end`) can't be notified, so its
  waits end at once the same way.
- **Script threads.** `(thread $T (shared (module $M))* command*)` gets its
  own registry (with `spectest`) and sees only the modules it names;
  `(wait $T)` runs the scheduler until `$T`'s commands are done. A command
  that invokes a function runs it in a slot that every scheduler turn steps,
  so threads nest the way the scripts do. Garbage is collected by the
  scheduler with every slot's roots (S39).
- **In the debugger,** a program starts threads through a `thread` host
  module: `spawn(funcref, i32) -> i32`. WebAssembly has no instruction that
  starts a thread; its embedder does that (Web Workers, `wasi-threads`), and
  this host is the debugger's embedder. Each thread gets three steps a turn,
  few enough that a race shows in a short program. The Threads box lists
  every thread; the other panels show the one whose turn it is.
- **The JIT leaves atomic instructions to the interpreter,** which is where a
  wait can block. Plain loads and stores on a shared memory still compile.
- **Alignment and errors** follow the reference interpreter: an atomic's
  alignment must be exactly natural ("atomic alignment must be natural"); an
  access out of bounds traps first, then one not aligned ("unaligned
  atomic"); `wait` on an unshared memory traps ("expected shared memory");
  a shared memory needs a maximum, and tables can't be shared.

## S41. The JIT keeps values in registers

- **What:** a register cache in the one-pass compiler, in the style of V8's
  Liftoff. While compiling, each operand-stack value is a `V`: in its slot,
  a constant, a local not yet read, in one of four pool registers (rsi, rdi,
  r8, r9), or a comparison still in the flags. Instructions take their
  operands from wherever they are (`add eax, [slot]`, `cmp r12d, 10`), so
  most values never touch memory.
- **Flushed at joins.** Every value goes to its slot before a branch, at a
  loop head, at a block's end and around a call or a helper. Both sides of
  every join agree on where values are without merging register states.
  Liftoff merges them, but the slots already make a join cheap.
- **Pinned locals.** The four integer locals with the most uses (a use inside
  a loop counts 8 times one outside) live in r12, rbp, r10 and r11 for the
  whole function, so loops need no merge either. r12 and rbp are
  callee-saved (the function pushes them; the entry trampoline already
  saves them for traps). r10 and r11 go to their slots around each call. A
  local read still on the stack is made before its local changes
  (`unalias`).
- **Fusion.** A comparison leaves `Flags`. `br_if`, `if` and `i32.eqz` use
  them directly (eqz inverts the condition), and anything else turns them
  into 0 or 1 with setcc. Float `lt`, `gt`, `le` and `ge` fuse too. `eq` and
  `ne` need two flags (ZF and PF), so they go through setcc. `x = x op y` on
  a pinned local is one instruction. A recursive call jumps straight to the
  function's start, skipping the code table.
- **Results** (`glass-wasm bench`): loop 0.028 s → 0.004 s, sieve 0.015 s →
  0.006 s, fib 0.008 s → 0.005 s, mandel 0.009 s → 0.007 s; simd unchanged
  (v128 values stay in slots). The 3.0 and threads testsuites pass with
  `--jit` as before, and `jit::tests::registers_hold_values_correctly` aims
  at aliasing, register pressure, pinned locals across calls and fused
  branches.
- **Not done:** float locals in xmm registers, v128 values in registers, and
  a real register allocator (live ranges). The remaining stretch items are
  native tail calls and on-stack replacement.

## S42. Native tail calls in the JIT

- **What:** `return_call` and `return_call_indirect` are compiled (M18).
  Until now, a function with either was left to the interpreter (S36).
  `return_call_ref` stays with `call_ref` in the interpreter.
- **How:** a frame's arguments sit at the start of its slots, and its
  results go back in the same place. So a tail call moves its arguments down
  to slot 0, undoes the prologue (`leave`: the depth, the alignment, the
  saved r12 and rbp) and jumps. The callee returns straight to this
  function's caller, with its results where this function's would be. Native
  stack and the depth count stay constant.
- **Which targets jump:** the function itself (to its first byte), and a
  function of the same instance that is compiled already (through the code
  table at run time). Compiled code assumes its own instance's memory in
  r14 and r13, so another instance's function, a host function or one not
  compiled yet is called through `helper_call`, and its results are
  returned. That path grows the stack by one helper call. Nothing loops
  through it for ever: a hot callee gets compiled, after which the jump is
  native.
- **`return_call_indirect`:** `helper_tail_indirect` checks the table entry
  as `call_indirect` does (bounds, null, type), then writes its code (or 0)
  and its address into two slots above the arguments. The code then jumps
  or calls.
- **Tests:** `jit::tests::tail_calls_run_in_constant_stack` makes a million
  tail calls (to itself, back and forth between two functions, and through a
  table) and also covers another instance, a host function and a trap.
  `return_call.wast` and `return_call_indirect.wast` now run with every
  function compiled.

## S43. On-stack replacement

- **Why:** the JIT compiled a function only when called, after a set number
  of calls. A program whose work is one long loop in one call (a `main`) ran
  interpreted to the end.
- **When:** the interpreter's `Loop` arm, with the JIT on, asks
  `jit::osr_entry` each time a loop is entered (first entry or back-edge).
  It counts loop entries per function, and at `OSR_AFTER` (1,000) compiles
  the function. Scheduled threads (S40) are left alone, so they keep taking
  turns.
- **Entries:** the compiler records each reachable loop's head. At a loop
  head, every operand is already in its slot (S41 flushes there) and only
  the pinned locals are in registers. So an entry is the prologue, loads of
  the pinned locals from their slots, and a jump to the head, emitted after
  the function's body.
- **The move:** `Thread::osr` pops the frame. Its locals, then its operands,
  go into the value stack as the compiled frame's slots (validation fixes
  the operand height, so the interpreter and the compiler agree on it), and
  the code runs from the entry. Its results are pushed as if the frame had
  returned. The interpreter's labels for the frame are dropped; the compiled
  code knows the nesting statically.
- **Cost to the interpreter:** one predictable branch per loop entry, and
  only in the command-line build with the JIT. The interpreter bench is
  unchanged.
- **Measured:** `glass-wasm bench`'s "OSR only" column (a JIT that never
  compiles at a call) matches the eager JIT on every program with a loop.
  `jit::tests::long_loops_move_into_compiled_code` moves four calls over:
  locals of every type, operands and loop parameters under the loop, an
  interpreted caller, and a trap after the move.

## S44. The Game Boy, to every graded test ROM

- **Why:** 217 of 245 graded ROMs passed (DMG 109 / 126, Game Boy Color
  108 / 119). The misses were timing details the pinned collection measures
  to the M-cycle. Every one is now fixed, each from the test's source and
  Pan Docs, without special cases for a test's name.
- **Timer:** a TIMA overflow caused by a write to DIV or TAC (the falling-edge
  glitch) reloads TMA and raises the interrupt at once, before the next
  instruction (rapid_toggle).
- **MBC1 multicart:** a 1 MiB MBC1 cartridge whose logo repeats at 0x40104 is
  four 256 KiB games: the upper bank bits shift by 4 and the low bank by
  four bits.
- **STAT and LY:** the LY=LYC flag is latched and keeps its value while the
  LCD is off. The first line after turning the LCD on has no mode 2: it reads
  as mode 0 until mode 3, and its VRAM lock starts with mode 3. In a line's
  last M-cycle LY already reads the next line, the LY=LYC flag reads 0, and
  OAM reads are refused. The mode 2 and mode 0 interrupt conditions rise one
  M-cycle before STAT shows the mode. At line 144 the mode 2 condition also
  rises: with the V-blank interrupt on a DMG, one M-cycle before it on Game
  Boy Color hardware. A STAT line raised by a register write interrupts
  before the next instruction.
- **Mode 3's length:** 172 dots, plus SCX mod 8, plus each sprite's fetch: 6
  dots, and 5 - min(5, offset into its background tile) more for the first
  sprite in each tile (11 at X = 0). As measured, the scroll's part rounds up
  to whole M-cycles and the sprites' part rounds down.
- **Access:** writes are refused only in mode 3 (VRAM) or modes 2 and 3 less
  the M-cycle before mode 3 (OAM). Reads lock one M-cycle earlier (VRAM) or
  from the early-LY cycle (OAM).
- **Wave RAM:** the wave channel counts in 2-clock units. A trigger delays the
  first fetch by 3 units. While it plays, the CPU reaches the byte the channel
  is on: always on a Game Boy Color, but on a DMG only in the unit the channel
  fetched it, and otherwise reads 0xFF and loses writes. A DMG trigger in the
  unit before a fetch copies the fetched bytes over the first ones.
- **Serial:** a transfer on the internal clock shifts a bit each time bit 8 of
  the system counter falls (bit 3 in the Game Boy Color's fast mode), so its
  end keeps the counter's phase, not the write's.
- **Power-on:** DMG DIV counter 0xABC8; the PPU hands over on line 153;
  channel 1 is left on but silent (NR52 = F1); on Game Boy Color hardware the
  joypad lines are both deselected, and with a DMG cartridge VBK and the
  palette indices still read back (C8 and D0, past the colourisation
  palettes).
- **Grade:** 245 of 245 (`node packages/console/scripts/grade-gb.mjs`), in
  `results.json`.

## S45. More of the Game Boy collection graded

- **Why:** M20 graded Blargg, Mooneye and the two acid2 tests. The pinned
  collection (c-sp/gameboy-test-roms v7.0) has more that a headless run can
  judge without a person: wilbertpol's fork of Mooneye (extra picture
  processor timing tests) and suites that end on a reference picture.
- **Added suites:** wilbertpol's `acceptance`, `emulator-only` and `misc`,
  graded like Mooneye (by the models in the file name, pass on 3 5 8 13 21
  34); and the picture tests Bully, Strikethrough, TurtleTests (both window
  tests), Scribbltests (lycscx, lycscy, palettely, scxly on the DMG,
  statcount-auto), little-things firstwhite, and cgb-acid-hell on the Game Boy
  Color. Every picture is compared pixel for pixel, the DMG's shades as
  #FFFFFF, #AAAAAA, #555555 and #000000.
- **Left out, with the reason:** GBMicrotest and SameSuite (dot-level and
  CGB-E sound detail beyond this model), Mealybug Tearoom (registers changed
  mid-line need a pixel FIFO; the picture processor draws a line at a time),
  tellinglys (needs buttons pressed at random times in the frame), scxly's
  CGB picture (its green shades are not what any Game Boy Color boot ROM
  gives a cartridge with no title), wilbertpol's logic-analysis,
  manual-only, madness and utils (not self-checking), and the other
  little-things and age tests (not self-checking, or another model).
- **Fixes they needed (all general):**
  - Work RAM powers on with noise, not zeros (Bully).
  - On the DMG the boot ROM leaves the logo and ® tiles in VRAM and the map
    pointing at them (Bully).
  - The Game Boy Color hands a CGB cartridge over sooner: DIV reads 1F
    (Bully). On it, OAM DMA blocks only the bus it reads from: the cartridge
    and work RAM are separate buses (Bully's POP during DMA).
  - The window starts on the line where WY equals LY, latched for the frame,
    not on any line at or past WY (TurtleTests window_y_trigger).
  - The first frame after the LCD is turned on is not shown (firstwhite).
  - A DMG cartridge on Game Boy Color hardware gets the boot ROM's default
    colours: background white, green, blue, black; sprites white, pink, red,
    black (palettely's CGB picture). Title-specific palettes are not modelled.
- **What does not pass, and why:** Strikethrough (7 pixels: the sprite search
  reads OAM while OAM DMA writes it mid-line), cgb-acid-hell (2 pixels:
  registers changed mid-line), and 21 wilbertpol tests on the DMG and 24 on
  the Game Boy Color, all picture processor and timer timing to the M-cycle.
  Where they overlap with Mooneye's own tests the newer Mooneye tests pass;
  changing the shared timing to suit the older fork would break those.
  They stay listed on the page with the reason.
- **Grade:** DMG 209 / 231, Game Boy Color 194 / 220 (403 / 451); all 245 of
  M20's still pass.

## S46. A pixel pipeline for the Game Boy's picture processor

- **Why:** the picture processor drew each line at once when mode 3 ended,
  so a register written in the middle of a line (a palette, the scroll,
  LCDC, WX) changed the whole line or none of it. Mealybug Tearoom's PPU
  tests do exactly that, and S45 left them out for it.
- **The model:** SameBoy's (Lior Halphon, Expat/MIT; credited in
  THIRD_PARTY_NOTICES.md), rewritten in Rust. Each visible line keeps a
  background queue that starts with 8 junk pixels, a sprite queue, and the
  next pixel's place, starting at -16. Pixels before place 0 are thrown away
  (the junk, then the fine scroll: the place jumps to -8 once its low bits
  equal SCX's). The fetcher takes six dots (map address, tile number, low
  byte, high byte, each an address dot and a read dot) and refills the queue
  only when it is empty. A sprite is fetched when the next place reaches its
  X - 8, once the fetcher has its tile: six more dots, merged under pixels
  already there. The window restarts the fetcher when the place reaches
  WX - 7 (the DMG also at WX - 6, with its LCD a pixel behind).
- **Its own clock:** the pixels leave one per dot from dot 80 (after 6 dots
  on Game Boy Color hardware, 8 on the DMG). Mode 3's length for STAT and
  the interrupts is still S44's formula (until M24, S48, which ends it with
  the pipeline), so every Mooneye timing test still passes; the last pixels can leave a little after STAT reads mode 0.
- **When a write is seen:**
  - DMG palettes: a pixel uses the palette of the dot before OR'd with the
    current one (the value written is seen OR'd with the old for a dot).
  - DMG LCDC: the background and sprite enables reach the pixels a dot late;
    turning sprites off at place 0 or during a sprite fetch is seen at once.
  - DMG WX reaches the window check 3 dots after the write, and blocks the
    WX - 6 start for the dot after.
  - Game Boy Color hardware looks a pixel's colour up a dot after it leaves.
  - Clearing TILE_SEL on Game Boy Color hardware mixes the tile data for a
    dot (Matt Currie's description, as SameBoy models the CGB-C).
- **Glitches modelled:** the DMG inserts an empty pixel when WX matches while
  the window's queue is full and the fetcher is idle, and pushes a lone empty
  pixel where WX matches with the window off but WY reached; WX = 0 with a
  fine scroll stalls the fetcher a dot; nothing leaves while a sprite at
  X = 0 waits.
- **Also found:** the Game Boy Color's boot ROM leaves the logo and ® tiles in
  VRAM as the DMG's does (Mealybug's sprites are the ®); only the DMG's
  leaves the map pointing at them.
- **The WY latch** now needs the window enabled on the line WY equals LY.
- **Grade:** Mealybug Tearoom's PPU tests (`mealybug`, `cgb-mealybug`,
  against the DMG-B and CGB-C pictures): 22 / 24 on the DMG, 21 / 27 on the
  Game Boy Color. DMG 231 / 255, Game Boy Color 215 / 247 (446 / 502); every
  earlier test that passed still passes. Not passing, each a dot or a mix of
  colours out: bg_en_change and win_en_change_multiple_wx on the DMG;
  obj_size_change_scx, the four tile_sel tests and wx_4_change_sprites on the
  Game Boy Color. Strikethrough and cgb-acid-hell still fail by 7 and 2
  pixels.
- **The pixel explainer** still works: each pixel carries its origin through
  the queues.

## S47. The MBC3's real-time clock

- **Why:** the last cartridge feature left out (S45 listed it), and the
  collection grades it: rtc3test checks the clock's every rule against a
  real MBC3, and mbc3-tester its banks.
- **Emulated time, not the host's clock.** The crystal runs at 32768 Hz; the
  clock counts 4194304 clocks a second, fed 4 clocks per M-cycle (2 in double
  speed, since the cartridge's crystal does not speed up). A run is then the
  same every time, which is what grading and the page's step-back replay
  need. A real cartridge keeps time while the console is off; this one only
  while it runs. Nothing is saved between visits (no battery RAM is saved
  either).
- **The rules, as rtc3test measures them:** seconds and minutes hold 6 bits,
  hours 5, the day 9 (the control register's bit 0), and invalid bits read 0.
  Only 59, 59 and 23 carry; a register past its range counts up to the top of
  its bits and wraps to 0 without carrying. Day 511 rolls to 0 and sets the
  sticky overflow bit 7. Bit 6 halts the clock and its sub-second counter.
  Writing the seconds restarts the second; writing anything else does not.
  Reads see the latched copy, taken when 0 then 1 is written to 6000–7FFF.
- **The MBC30:** on a ROM over 2 MiB the bank register has 8 bits
  (mbc3-tester's 4 MiB ROM).
- **Driving rtc3test:** its parts are picked from a menu, so the CLI gained
  `--press BUTTON@FROM-TO` (frames); the grader presses A, or down then A.
- **Left out, with the reason:** mbc3-tester's Game Boy Color picture (its
  green, #7BFF4A, is not the boot ROM's #7BFF31 that the collection itself
  documents; the DMG picture passes), and Mealybug's `mbc3_rtc` and
  `dma` tests (the collection has no reference pictures for them).
- **Grade:** DMG 235 / 259, Game Boy Color 218 / 250 (453 / 509); every
  earlier pass still passes.

## S48. Gambatte's hardware tests

- **Why:** the largest suite left in the collection (S47's list of ideas):
  3,524 ROMs from Gambatte's author and contributors, each timing one
  register access to the clock cycle on a DMG-08 and a CGB-04C. They grade
  the timing model in far finer steps than Mooneye's.
- **How they are graded** (`packages/console/scripts/grade-gambatte.mjs`),
  by the rules of Gambatte's own test runner, read but not copied: each ROM
  runs 15 frames' time from power on (1,053,360 clocks; the CLI gained
  `--clocks N`); the file name says which machines it is for and what it
  must show: hex digits printed at the top left (compared as 8×8 tiles
  against the tests' own font, kept as row bytes in the script), sound
  silent or changing over the last frame (`audio0`/`audio1`; the CLI reports
  `audio_varied`), or a reference picture equal pixel for pixel, Game Boy
  Color colours mapped through the runner's colour correction.
- **Recorded by folder,** not test by test: 5,225 results would bury the
  page, so `results.json` keeps each folder's passes and total on each
  machine, and the page shows that table.
- **What changed to pass more:**
  - **Mode 3 ends where the pixel pipeline does.** Near the end of the line
    the pipeline is run ahead on a copy to find the dot its last pixel
    leaves. STAT reads mode 0 from a fixed lead before it (6 dots on the
    DMG, 4 on Game Boy Color hardware), with the fine scroll rounded up to
    whole M-cycles. A line the window started on ends 3 dots later. S44's
    formula (`mode3_penalty`) is gone: the length now follows whatever the
    pipeline does, mid-line writes included. Every earlier grade holds.
  - **The first frame's LY=LYC interrupt** sees the next line a dot after
    LY changes, after the CPU's access in that M-cycle (a write to LYC then
    still counts) and before it looks for interrupts, while the flag still
    reads false (`Ppu::late_lyc`). The sprite-line tests all start the LCD
    and take LY=LYC in that frame. Wilbert Pol's ly_lyc and ly_lyc_write pin
    the rest. On later frames the same rule breaks Gambatte's own m1 and
    miscmstatirq tests, so it stays on the first.
- **Grade:** DMG 1,363 / 1,873, Game Boy Color 2,073 / 3,352 (from 1,267
  and 2,012 before these changes). Grade-gb's 235 / 259 and 218 / 250 are
  unchanged.
- **What is left, largest first:** writes and reads during OAM DMA (the
  `oamdma` folder), double speed and speed changes, H-blank and general VRAM
  DMA timing, sprites in double speed, the window, LYC and STAT enable edge
  cases, the sound registers' finer behaviour, and the LCD's offset after it
  is turned on.

## S49. The buses during OAM DMA

- **Why:** the `oamdma` folder was the largest group of Gambatte's tests
  left after S48 (S48's list).
- **What the tests pin:** OAM DMA reads one byte per M-cycle over one of the
  machine's buses, and the CPU shares that bus.
  - On the DMG a CPU write to an address on the same bus (cartridge and
    VRAM, or work RAM) does not reach its address. The byte DMA copies
    that M-cycle is replaced: by the written value, ANDed with the copied
    byte when the source is work RAM (pages C0 to FF, FE and FF read as
    echo RAM).
  - The Game Boy Color has three buses: VRAM (8000 to 9FFF), work RAM
    (C000 to FDFF) and the cartridge (the rest below FE00). Sources from
    E000 read FF and count as the cartridge bus. A conflicting write
    replaces the copied byte with its value, or with 0 from VRAM; on the
    work RAM bus it is simply lost.
  - FE00 to FFFF is no one's bus: high RAM and I/O stay reachable, and
    writes to FE00 to FEFF are ignored while DMA runs.
- **Kept out:** SameBoy's square-channel trigger delays (12 clocks from off,
  8 when on) and its silence until the first duty step were tried against
  the `sound` folder and moved no test. A delay fitted to the tests (about
  120 clocks) passed 3 more, but nothing explains it, so it was not kept.
- **Grade:** DMG 1,490 / 1,873, Game Boy Color 2,188 / 3,352 (from 1,363 and
  2,073). Grade-gb is unchanged.
- **What is left, largest first:** double speed and speed changes, H-blank
  and general VRAM DMA, the CPU's pushes and pops during OAM DMA on the Game
  Boy Color, the window, LYC and STAT enable edge cases, and sound.

## S50. Double speed

- **Why:** after S49, 597 of the Game Boy Color's 1,164 failing Gambatte
  tests ran in double speed or switched speed.
- **The speed switch.** STOP with KEY1's bit 0 set resets DIV as a write to
  it would (TIMA can count on the falling edge) before STOP's second byte,
  and with IME off the reset holds one more M-cycle (SameBoy). The CPU then
  halts unless an interrupt is waiting: SameBoy's 0x20008 clocks at the new
  speed out of double speed; 0x20000 into it, where the picture processor
  also waits 4 dots. The last two were found by grading neighbouring values
  against the `speedchange` folder (the DIV tests pin the halt to the
  M-cycle: 60 NOPs after it DIV still reads 0, 61 it reads 1).
- **Mode 3's end in double speed.** STAT reads mode 0 a dot after the last
  pixel leaves, the fine scroll not rounded to M-cycles; the mode 0
  condition rises one M-cycle (2 dots) before. Single speed is unchanged.
  Scanned against every `_ds` test: other leads pass from 506 to 600 of
  972; this passes 663.
- **Tried and kept as they were:** LY's change, the LY=LYC comparison and
  OAM's lock at the end of a line moved no test, or lost some, when shifted
  by a double-speed M-cycle.
- **Grade:** Game Boy Color 2,375 / 3,352 (from 2,188); the DMG's 1,490 and
  grade-gb's results unchanged.
- **What is left, largest first:** H-blank and general VRAM DMA (most of the
  `dma` folder), the speed switch's effect on sound and on the LCD's phase,
  the window, LYC and STAT enable edge cases, and sound.
