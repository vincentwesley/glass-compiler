# Plan: the Glass series

**Computers you can see through.** Six projects, each its own package with its own
tests, page and identity. They share one debugger UI kit (`glass-ui`), one hub
site, and a real pipeline: a Pane program compiles to WebAssembly, runs in the
Glass Wasm debugger, and later boots on Glass Kernel.

Why each choice was made is in [DECISIONS.md](DECISIONS.md), and the checks a
script runs for each package are in [ACCEPTANCE.md](ACCEPTANCE.md).

## Repo layout

```
package.json            npm workspaces root (scripts fan out to every package)
Cargo.toml              Rust workspace (from milestone 2)
site.config.mjs         every page: slug, base path, title, status, pass counts source
scripts/assemble-site.mjs  merges each package's dist/ into one Pages artefact
packages/
  glass-ui/             @glass/ui: shared debugger kit
    src/  dom.ts store.ts highlight.ts stepper.ts theme.ts tour.ts
    styles/  tokens.css base.css components.css debugger.css credits.css
    brand/   logo-resize.ts logo.css   (the draggable Vin's Atelier sign-off)
    vite/    glass-pages plugin (injects credits, sign-off and series nav)
    assets/  creator.webp (owner's art, all rights reserved)
  compiler/             @glass/compiler: Glass Compiler (unchanged behaviour)
  hub/                  @glass/hub: /glass-compiler/series/
  wasm/                 @glass/wasm: crate/ (Rust VM), spec/ (testsuite submodule), src/ (debugger page)
  small-c/  console/  kernel/  tools/                                       [later]
docs/                   series docs (this file, research, decisions, handover…)
docs/screenshots/       README screenshots (kept in place: linked from outside)
```

## The shared debugger kit (glass-ui)

Everything here is extracted from Glass Compiler and stays behaviour-identical
there. The compiler's e2e suite is the regression test.

| Module | What it gives a member | First users |
| --- | --- | --- |
| `dom` | `h()` element builder (HTML + SVG), roving tabindex, `revealInPanel` | all |
| `Store<S>` | typed state with `set` / `subscribe` | compiler, wasm |
| `Highlighter` | mint `is-selected`, lavender `is-related`, peach `is-exec` across panels | compiler, wasm, small-c |
| `Stepper` | ⏮ ◀ ▶ Play ⏭, speed, timeline scrubber with tick marks for "when did the selection run" | compiler, wasm, console, kernel |
| `stack view` | value-stack slots with index, value and label | compiler, wasm |
| `memory view` | hex + ASCII rows, highlighted reads/writes | wasm (in `packages/wasm/src/ui/memory-panel.ts` until its second user, kernel or console) |
| `register view` | named registers with changed-this-step flags | console, kernel [M5] |
| `tour` | guided tour engine (steps supplied by the member) | all apps |
| `theme` | dark default, light toggle, `glass-theme` key | all |
| styles | tokens (house palette + kit aliases), base, components, debugger panels, credits card | all |
| brand | draggable logo sign-off, credits card markup | all |
| `vite` plugin | injects the static credits card, sign-off and "Glass series" nav into each page | all |

## The hub

`/glass-compiler/series/`, built from `packages/hub`, has two parts.

- **Index:**
  - The pitch.
  - The pipeline ladder: Pane → Glass Compiler → Wasm → Glass Wasm → Glass Kernel,
    with Small C feeding in.
  - One card per member, showing status, live grade (spec tests, c-testsuite, test
    ROMs), "Open" and "Source" links.
  - Unbuilt members are dashed pending tiles with no link (house rule).
- **A page per member** (`/series/<slug>/`), once the member exists:
  - What it is.
  - What you can do on it.
  - Its acceptance numbers, read from the member's committed `results.json`.
  - Links to the app, the source and the README.

## Pipeline ("follow this program")

1. **M3.** Glass Compiler gains a Wasm backend. A fifth stage panel shows the
   generated module. Every Wasm instruction carries the Pane node id, so the
   existing linking spine extends to it.
2. **M3.** "Open in Glass Wasm" passes the module in the URL fragment. The Glass Wasm
   page keeps the node-id map, so selecting a Wasm instruction names the Pane source
   it came from.
3. **M6.** Glass Kernel loads the same `.wasm` (or Small C output) as a user
   program.
4. **Follow view.** A shared glass-ui panel shows one source span's lineage across
   members: Pane node, then bytecode, then Wasm instructions, then VM steps, then
   kernel syscalls.

## Per-package CI

See DECISIONS S7: `ci-<package>.yml` files with `paths:` filters, and one
`deploy.yml`. Locally, `npm run verify` checks everything and
`npm run verify -w @glass/<pkg>` checks one package.

## Build order and milestones

Each milestone gets its own PR, merged when its checks pass.

| # | Milestone | Exit criteria |
| --- | --- | --- |
| M1 ✓ | **Restructure, glass-ui, hub** (done 2026-11-26) | Compiler at `/glass-compiler/` behaves exactly as before: same e2e suite green, same CSP, share links work. glass-ui extracted with unit tests. Hub live at `/series/` with a compiler page. Credits card on every page. Docs, ACCEPTANCE and NEEDS-VIN written. |
| M2 ✓ | **Glass Wasm interpreter, first grade** (done 2026-11-26, together with M2b) | Rust decoder, validator, interpreter and `.wast` runner. Testsuite submodule at `wg-1.0`. `i32`, `i64`, control flow (`block`, `loop`, `if`, `br`, `br_if`, `br_table`, `call`, `return`), locals and globals `.wast` files passing. Pass count per file on the page. Debugger: value stack, locals, frames, memory. |
| M2b ✓ | Glass Wasm 1.0 complete (19,270 / 19,270) | Every `wg-1.0` `.wast` file graded (floats, memory, tables, imports, traps, `assert_invalid`, `assert_malformed`). Skips listed with reasons. |
| M3 ✓ | **Pane → Wasm backend** (done 2026-11-26) | Fifth stage panel. Every example compiles to Wasm and runs identically in Glass Wasm and Node's WebAssembly (known-answer tests). "Open in Glass Wasm" link. |
| M4 ✓ | **Small C** (done 2026-11-26) | chibicc-scoped C → Wasm, libc in C. c-testsuite pinned: 220 / 220 on Node's WebAssembly and on Glass Wasm, no skips. Page at `/small-c/` with tokens, typed tree, WebAssembly, run and grade. Runs and debugs in Glass Wasm. |
| M5 ✓ | **Glass Console** (CHIP-8 and Game Boy, done 2026-12-01) | CHIP-8 mode first (test ROMs graded), then Game Boy (CPU, PPU, timers, APU). Blargg and Mooneye pass list on the page. Debugger: registers, memory, tiles, sprites, click-a-pixel, explain-this-frame, four audio channels (muteable, opt-in sound). Only freely licensed homebrew bundled. |
| M6a ✓ | **Glass Kernel: the machine** (done 2026-12-01) | RV32IMA hart with Zicsr and Zifencei, M/S/U modes, traps and delegation, Sv32, CLINT, UART, power switch. riscv-tests: 141 / 141 graded (rv32ui, um, ua in the p and v environments; mi; si), 1 skipped (PMP). Page at `/kernel/`: console, code with breakpoints, hart and CSRs, trap log with jump-back, page-table walker, memory, step back. Two demo programs in assembly. |
| M6b ✓ | **Glass Kernel: the kernel** (done 2026-12-01) | Glass OS: an xv6-shaped kernel in C (processes, round-robin scheduler on the timer, a page table per process, 20 system calls, a file system on the disk, pipes, a shell with redirection, pipes and background jobs, Control-C). Small C and Pane programs run as WebAssembly on Glass Wasm compiled for RISC-V (DECISIONS S29). systest 46 / 46; all 12 examples print their pages' output. Page: process table and address spaces read from RAM, files read from the disk, "Follow a program" from source to process. |
| M7 ✓ | **Language Tools** (done 2026-12-01) | A resilient Pane parser and resolver (the compiler's scope rules and errors), an LSP 3.17 server written by hand (stdio and in-memory), a VS Code extension with its own small client and grammar (.vsix built in CI and served from the page), and a playground at `/tools/` that shows every message. 32 / 32 known-answer LSP sessions. Publishing the extension is an owner step. |
| M8 ✓ | **Wasm JIT** (done 2026-12-02) | A one-pass x86-64 JIT in Glass Wasm's command-line build (Linux), W^X, no dependencies: native integer, memory, control flow, calls and f32/f64 arithmetic, helpers for the rest, so every function compiles. The spec testsuite with the JIT: 19,270 / 19,270, 2,886 functions compiled. 18x to 40x faster than the interpreter on four benchmarks. |
| M9 ✓ | **Glass Wasm: WebAssembly 2.0** (done 2026-12-02) | Sign extension, non-trapping float-to-int, multi-value, reference types (multiple tables, funcref/externref, table instructions), bulk memory and the new segment forms, in the text and binary formats, the validator, the interpreter and the debugger. Graded by the `wg-2.0` core testsuite (without SIMD), which replaces the 1.0 one (DECISIONS S33): 28,018 / 28,018, interpreted and with the JIT. SIMD after. |
| M10 ✓ | **Glass Wasm: SIMD** (done 2026-12-03) | `v128` and all 236 fixed-width SIMD instructions in the binary and text formats, the validator, the interpreter, the debugger and the JIT (native SSE2 for loads, stores, lanes and integer/bitwise arithmetic; helpers for the rest). Graded by `test/core/simd/` added to the run: 54,006 / 54,006 in 148 files, interpreted and with the JIT (5,106 functions compiled). |
| M11 ✓ | **Glass Console: Game Boy Color** (done 2026-12-03) | Double speed, VRAM and WRAM banks, colour palettes, the background attribute map, CGB sprite priority, VRAM DMA, the CGB's power-on state and sound differences. Cartridges that ask for a Game Boy Color get one. Graded on it: 108 / 119 (cgb-acid2 pixel for pixel); the DMG's 109 / 126 unchanged. The page draws in colour and shows the palettes and both tile banks. |
| M12 ✓ | **Glass Wasm: WebAssembly 3.0, part 1** (done 2026-12-03) | Tail calls, extended constant expressions, multiple memories, 64-bit memories and tables, relaxed SIMD (deterministic), annotations and quoted identifiers. The grade moves to the whole `wg-3.0` testsuite (DECISIONS S36): 63,685 / 65,199 in 258 files, interpreted and with the JIT; the rest is parts 2 and 3. |
| M13 ✓ | **Glass Wasm: WebAssembly 3.0, part 2** (done 2026-12-03) | Typed function references (`ref null? $t`, `call_ref`, `return_call_ref`, `br_on_null`, `br_on_non_null`, `ref.as_non_null`, non-nullable locals, table initialisers, subtyping) and exception handling (`tag`, `throw`, `throw_ref`, `try_table`, `exnref`) (DECISIONS S37): 64,417 / 65,199 in 258 files, interpreted and with the JIT; the rest is GC. |
| M14 ✓ | **Glass Wasm: WebAssembly 3.0, part 3** (done 2026-12-03) | Garbage collection: recursive type groups and declared subtyping, structs, arrays (packed `i8`/`i16` too), `i31`, `ref.test`/`ref.cast`/`br_on_cast`, `any`/`extern` conversions, `ref.eq` (DECISIONS S38). The whole `wg-3.0` testsuite passes: 65,199 / 65,199 in 258 files, interpreted and with the JIT. No collector yet: objects live as long as the store (stretch). |
| M15 ✓ | **Glass Wasm: a garbage collector the debugger can show** (done 2026-12-04) | Mark and sweep with a free list, run by the outermost thread between instructions, roots from the stack, frames, globals, `any` tables, element segments, exceptions and boxes (DECISIONS S39). The debugger's Heap box shows live objects, collections and what they freed; a new example makes garbage to watch. |
| M16 ✓ | **Glass Wasm: threads** (done 2026-12-04) | Shared memories, every atomic instruction, `memory.atomic.wait` and `notify`, run by taking turns on one host thread (DECISIONS S40). Graded by the threads proposal's testsuite: 551 / 551 in 13 files, interpreted and with the JIT. The debugger starts threads through a `thread` host and lists them; a new example shows a data race next to an atomic counter. |

| M17 ✓ | **Glass Wasm: JIT values in registers** (done 2026-12-04) | A Liftoff-style register cache: operand values stay in registers, constants and local reads are deferred, comparisons branch straight from the flags, and the four most used integer locals live in registers (DECISIONS S41). The loop benchmark runs 7 times faster than with M8's JIT, the sieve 2.5 times. The testsuites still pass with `--jit`. |
| M18 ✓ | **Glass Wasm: native tail calls in the JIT** (done 2026-12-04) | `return_call` and `return_call_indirect` are compiled: the arguments move to the frame's start, the frame is left and the callee jumped to, so tail calls run in constant native stack (DECISIONS S42). 42 more spec functions compile. |
| M19 ✓ | **Glass Wasm: on-stack replacement** (done 2026-12-04) | A call stuck in a long loop moves from the interpreter into compiled code at the loop's head, with its locals and operands (DECISIONS S43). `glass-wasm bench` shows it: with only on-stack replacement compiling, every loop program runs at the JIT's speed. |
| M20 ✓ | **Glass Console: every Game Boy test ROM** (done 2026-12-04) | The last 28 graded ROMs: timer write glitches, the MBC1 multicart, STAT and LY timing to the M-cycle, mode 3's length with scrolling and sprites, the first line after the LCD is turned on, wave RAM while it plays, the serial clock's phase, and the power-on state (DECISIONS S44). 126 / 126 on the DMG and 119 / 119 on the Game Boy Color. |
| M21 ✓ | **Glass Console: more of the Game Boy collection** (done 2026-12-04) | wilbertpol's Mooneye fork and the picture suites (Bully, Strikethrough, TurtleTests, Scribbltests, little-things firstwhite, cgb-acid-hell) graded too; work RAM noise, the boot logo in VRAM, the window's WY latch, the hidden first frame, the Game Boy Color's default colours for DMG cartridges (DECISIONS S45). DMG 209 / 231, Game Boy Color 194 / 220; every M20 test still passes. |
| M22 ✓ | **Glass Console: a pixel pipeline for the Game Boy** (done 2026-12-05) | The picture processor draws pixel by pixel with a background and sprite queue and a six-step fetcher, modelled on SameBoy, so registers written mid-line show mid-line; Mealybug Tearoom graded (22 / 24 DMG, 21 / 27 Game Boy Color) (DECISIONS S46). DMG 231 / 255, Game Boy Color 215 / 247; every earlier pass still passes. |
| M23 ✓ | **Glass Console: the MBC3's real-time clock** (done 2026-12-06) | The MBC3 clock on emulated time (latch, halt, 6/5/9-bit counters that wrap without carrying past their range, sub-second restart on a seconds write) and the MBC30's eighth bank bit; the CLI presses buttons on given frames; rtc3test (all 3 parts, both machines) and mbc3-tester graded; the page shows the clock (DECISIONS S47). DMG 235 / 259, Game Boy Color 218 / 250. |
| M24 ✓ | **Glass Console: Gambatte's hardware tests** (done 2026-12-06) | Gambatte's 3,524 timing ROMs graded by its runner's rules (`grade-gambatte.mjs`, counts by folder on the page): mode 3 now ends where the pixel pipeline does, and the first frame's LY=LYC interrupt sees the next line a dot early (DECISIONS S48). DMG 1,363 / 1,873, Game Boy Color 2,073 / 3,352; grade-gb unchanged. |
| M25 ✓ | **Glass Console: the buses during OAM DMA** (done 2026-12-07) | A CPU write on the bus OAM DMA is reading from lands in OAM in place of the byte DMA copies (ANDed with it on the DMG from work RAM, zero on the Game Boy Color from VRAM); the Game Boy Color's three buses and its sources above E000 (DECISIONS S49). Gambatte's tests DMG 1,490 / 1,873, Game Boy Color 2,188 / 3,352; grade-gb unchanged. |
| M26 ✓ | **Glass Console: double speed** (done 2026-12-07) | A speed switch halts the CPU (0x20000 clocks into double speed, 0x20008 out) and resets DIV as a write at STOP; in double speed mode 3 ends a dot after the last pixel and the mode 0 interrupt rises 2 dots early (DECISIONS S50). Gambatte's tests Game Boy Color 2,375 / 3,352; the DMG and grade-gb unchanged. |
| P1 ✓ | **Polish pass** (done 2026-12-10) | A survey of every page, then fixes: "Run it on Glass OS" links from both compilers to Glass Kernel's `#follow=`, deeper tree zoom, phone-width grade tables, a folded Game Boy failure list, clearer hub grade lines and tools log counts, dependency updates. |

The stretch list is done.

## Definition of done for every member

1. ACCEPTANCE checks pass from a script.
2. The `visual-check` and `design-review` skills run, then a stranger's review at
   375px and desktop, dark and light, with fixes made.
3. Axe finds 0 violations, there are no CSP violations, and no request leaves the
   origin.
4. The README has a Credits section and a "provided as is, no warranty" note. The
   LICENSE, author fields, footer, metadata and credits card are all in place.
5. HANDOVER and next-session are updated.
