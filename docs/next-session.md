# Next session

## Before anything

1. Read `CLAUDE.md`, then `docs/HANDOVER.md`, `docs/PLAN.md`,
   `docs/DECISIONS.md` and `docs/ACCEPTANCE.md`.
2. `git fetch origin main` and branch from it. Work on a `claude/` branch, with
   one PR per milestone. Merge it yourself once every check passes.
3. Run `npm ci --ignore-scripts && npm run verify` to confirm a green start.

## How to work here

- **Verify locally before every push.** Run `npm run verify`,
  `npm run check:site` and the e2e suites of the packages you touched. Push once
  per milestone. Docs-only pushes carry `[skip ci]`.
- **Chromium in the cloud sandbox.** Playwright expects a newer build than the
  pre-installed one.
  - For e2e: `PW_CHROMIUM_PATH=/opt/pw-browsers/chromium-<build>/chrome-linux64/chrome`.
  - For the `visual-check` skill: make a folder with
    `chromium_headless_shell-<expected>` symlinked to
    `/opt/pw-browsers/chromium_headless_shell-<installed>`, then set
    `PLAYWRIGHT_BROWSERS_PATH` to that folder.
  - Never run `playwright install`.
- **Pixel-identity check for refactors.** Build `origin/main` in a git worktree,
  serve both, screenshot at 1440px and 375px in dark and light, and diff. This
  is how M1 proved nothing changed.
- **Rust.** The toolchain is pinned in `rust-toolchain.toml` (rustup installs it,
  with the wasm32 target, on first use). Build with cargo only, without
  wasm-pack (DECISIONS S8). Run `git submodule update --init --depth 1` before
  anything touching Glass Wasm.

## Current state

- **M1 to M5 are done.**
  - Glass Compiler (`/glass-compiler/`) compiles Pane to bytecode and WebAssembly.
  - Glass Wasm (`/glass-compiler/wasm/`) passes the WebAssembly 1.0 testsuite and
    debugs compiled Pane and C.
  - Small C (`/glass-compiler/small-c/`) compiles C to WebAssembly; c-testsuite
    220 / 220 on Node and on Glass Wasm.
  - The hub is at `/glass-compiler/series/`.
- **M5 is done:** Glass Console's CHIP-8 (`/console/`, 9 / 9) and Game Boy
  (`/console/gameboy/`, 109 / 126 graded test ROMs).
- Next is **M6, Glass Kernel** (PLAN.md): a tiny teaching OS on a simulated
  RISC-V machine, in Rust compiled to WebAssembly.
  1. Research first (RESEARCH.md §4: xv6-riscv, the RISC-V specs, riscv-tests).
     Decide RV32 or RV64 (PLAN says RV32 with Sv32) and record it.
  2. The machine: an RV32IMA hart with M/S/U modes, CSRs, traps, a CLINT timer,
     a UART and a simple block device. Grade the CPU with riscv-tests (check
     their licence: BSD-style) as a pinned submodule.
  3. The kernel: boot, a scheduler, Sv32 page tables and faults, system calls,
     a small file system. Known-answer tests for each system call.
  4. Run Small C programs on it (Small C's `c` host becomes system calls), and
     add the "follow this program" view.
  5. A page with the harts, page tables, processes and the file system on show.
- Possible Game Boy follow-ups (not blocking): mode 3 length from scroll and
  sprites (8 Mooneye PPU tests), the power-on state of DIV and I/O, wave RAM
  access while channel 3 plays.
- Reusable pieces: `@glass/ui` (stepper, highlighter, tour, panels), the
  `record-results.mjs` pattern, `check-site` rules, and the c-testsuite runner as a
  model for a ROM runner.

## Known gaps

- e2e runs locally, not in CI (deliberate, to save Actions minutes).
- Wide syntax trees need horizontal scroll.
- `frame-ancestors` can't be set on GitHub Pages.
- Small C: grading on Glass Wasm takes about 20 s (8 queens alone is 1.1 billion
  steps); the code generator does no optimisation.
