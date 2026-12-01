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

- **M1 to M5 and M6a are done.**
  - Glass Compiler (`/glass-compiler/`) compiles Pane to bytecode and WebAssembly.
  - Glass Wasm (`/glass-compiler/wasm/`) passes the WebAssembly 1.0 testsuite and
    debugs compiled Pane and C.
  - Small C (`/glass-compiler/small-c/`) compiles C to WebAssembly; c-testsuite
    220 / 220 on Node and on Glass Wasm.
  - Glass Console's CHIP-8 (`/console/`, 9 / 9) and Game Boy
    (`/console/gameboy/`, 109 / 126 graded test ROMs).
  - Glass Kernel's RISC-V machine (`/kernel/`): riscv-tests 141 / 141, 1 skip.
  - The hub is at `/glass-compiler/series/`.
- Next is **M6b, the kernel** (PLAN.md) on the M6a machine:
  1. Write it in C, built with clang for rv32ima (like the demo programs, and
     committed as a reproducible ELF): boot in M, a small M-mode shim for the
     timer, the kernel in S with Sv32 address spaces per process.
  2. Processes and a round-robin scheduler on the timer; system calls (fork or
     spawn, exit, wait, read, write, open, close, sbrk, getpid); a small
     file system (in RAM first, a virtio-style or simple block device later).
  3. A shell on the UART (the page's input box already sends keys; the machine
     has `uart_in`). RAM will need to grow beyond 1 MiB: keep snapshot memory in
     mind (S26: 32 full snapshots).
  4. Small C programs as user programs: Small C targets WebAssembly, so either
     run them under a tiny Wasm interpreter in user space, or add a RISC-V
     backend to Small C. Decide and record it.
  5. Known-answer tests for every system call (Rust tests that boot the kernel
     and type at the shell), the "follow this program" view, and the page's
     process, page-table and file panels.
- Building riscv-tests needs clang and lld (`ld.lld`), and the submodule with
  its nested `env` (`git submodule update --init --recursive --depth 1
  packages/kernel/riscv-tests`).
- Possible Game Boy follow-ups (not blocking): mode 3 length from scroll and
  sprites (8 Mooneye PPU tests), the power-on state of DIV and I/O, wave RAM
  access while channel 3 plays.

## Known gaps

- e2e runs locally, not in CI (deliberate, to save Actions minutes).
- Wide syntax trees need horizontal scroll.
- `frame-ancestors` can't be set on GitHub Pages.
- Small C: grading on Glass Wasm takes about 20 s (8 queens alone is 1.1 billion
  steps); the code generator does no optimisation.
