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

- **M1 to M4, and M5a, are done.**
  - Glass Compiler (`/glass-compiler/`) compiles Pane to bytecode and WebAssembly.
  - Glass Wasm (`/glass-compiler/wasm/`) passes the WebAssembly 1.0 testsuite and
    debugs compiled Pane and C.
  - Small C (`/glass-compiler/small-c/`) compiles C to WebAssembly; c-testsuite
    220 / 220 on Node and on Glass Wasm.
  - The hub is at `/glass-compiler/series/`.
- **M5a is done:** Glass Console's CHIP-8 machine at `/glass-compiler/console/`,
  9 / 9 graded tests of Timendus's suite.
- Next is **M5b, the Game Boy** (PLAN.md), in the same crate and page:
  1. Test ROMs: Blargg's (`retrio/gb-test-roms`, no licence: test time only, as
     a submodule) and Mooneye (`Gekkio/mooneye-test-suite`, MIT, but it ships
     sources only: built binaries come from `c-sp/gameboy-test-roms` releases;
     check that collection's terms). Blargg's ROMs report over the serial port
     and on screen; Mooneye's pass by putting Fibonacci numbers in B, C, D, E, H, L.
  2. CPU (SM83) first, graded by Blargg's `cpu_instrs` (11 sub-tests) and
     `instr_timing`; then timers and interrupts; then the PPU (tiles, sprites,
     a tile viewer and click-a-pixel); then the APU's four channels (muted by
     default).
  3. Bundle only freely licensed homebrew (check each licence; for example games
     with an explicit open licence), credited like the CHIP-8 programs.
- Reusable pieces: `@glass/ui` (stepper, highlighter, tour, panels), the
  `record-results.mjs` pattern, `check-site` rules, and the c-testsuite runner as a
  model for a ROM runner.

## Known gaps

- e2e runs locally, not in CI (deliberate, to save Actions minutes).
- Wide syntax trees need horizontal scroll.
- `frame-ancestors` can't be set on GitHub Pages.
- Small C: grading on Glass Wasm takes about 20 s (8 queens alone is 1.1 billion
  steps); the code generator does no optimisation.
