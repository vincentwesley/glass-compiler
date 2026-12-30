# Next session

## Status
- Status: Shipped
- Updated: 2026-12-30
- 30 Dec (builder, Inbox 622): odd and broken inputs, the way visitors give them. Glass Kernel's 'Open program' had two real faults, both fixed with tests: a program file claiming about 4 GiB of zeros crashed the page's machine (in the browser the size sum wrapped round past 32 bits; `load_elf` now sums in u64), and a program header entry size of 0 copied one segment up to 65,535 times (could fill the tab's memory; `Elf::parse` now refuses entries smaller than ELF32's). Found clean: 400,000 broken programs through Pane and Small C (no internal error, no throw, every Small C module that compiles validates), 24,500 odd ROMs through the CHIP-8 and Game Boy machines, 20,000 damaged copies of the kernel's own programs.
- 29 Dec (builder, Inbox 559): docs/HOUSE-RULES.md named src/styles/, public/theme-init.js and src/brand/; they live in packages/glass-ui/ since the move to packages, so the paths now say so.
- 29 Dec (builder, Inbox 551): two real faults, both fixed in this draft with a test. (1) On a short window (640x400) the first-visit tour card floats over the page, and Tab or Shift+Tab past it landed on controls hidden under it (pipeline links, kernel examples, the credits); packages/glass-ui/src/tour.ts now keeps that area out of the scroll region while the card is open and adds a spacer so the page end can scroll above it (test in packages/compiler/tests/e2e/app.spec.ts). (2) With a phone's text at 150% or more the Small C test-suite table ran off a 360px screen (packages/small-c/src/styles/panels.css; test packages/small-c/tests/e2e/text-size.spec.ts). Reading-help spacing at 320px: fine. verify, check:site and all 235 e2e pass (submodules needed for the unit tests: git submodule update --init --depth 1).
- This session (24 Dec, builder): the open PRs (#36 X handle, #38 share links keep your own program) and Dependabot #34, #35 are now one draft, so Vin merges once. Also (25 Dec): the README opens with the live link, the stage and a picture. Dependabot now follows house's preset (monthly, one group, a week's wait after a release). Every count in the READMEs matches what CI measured, and a hub test (readme.test.ts) now keeps it that way.
- Earlier: bug fix (manager bug hunt, Manager Queue 57). Opening a share link in Glass Wasm saved the shared module over your own with no way back, and picking an example did the same; in Glass Compiler and Small C your own program could be restored after a share link only until the page reloaded. Now each app keeps your own program aside (`<draft key>.before-share`) until you press Restore, and Glass Wasm's examples leave your module saved. New e2e checks in all three.
- Next step: nothing planned; the project is at its Done when. Fix only real bugs.
- Waiting on Vin: merging the share-link fix PR (fix/glass-wasm-keep-own-module), #36 (X link @Vinnql_), #37 (tracker rule and this block, docs only) and Dependabot #34 and #35.

## Before anything

1. Read `CLAUDE.md`, then `docs/HANDOVER.md`, `docs/PLAN.md`,
   `docs/DECISIONS.md` and `docs/ACCEPTANCE.md`.
2. `git fetch origin main` and branch from it. Work on a `claude/` branch, with
   one PR per milestone. Merge it yourself once every check passes.
3. Run `npm ci --ignore-scripts && npm run verify` to confirm a green start.

## How to work here

- **Test in one big round per milestone, not after every change** (the owner's
  standing instruction). While developing, compile and run only what you are
  working on; run the full suites (verify, testsuites, e2e, visual-check) once,
  before the milestone's PR.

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

- **M1 to M26 are done**, and a polish pass (P1, HANDOVER).
  - Glass Compiler (`/glass-compiler/`) compiles Pane to bytecode and WebAssembly.
  - Glass Wasm (`/wasm/`) is graded by the WebAssembly 3.0 testsuite
    (DECISIONS S36) and debugs
    compiled Pane and C. Its crate builds without std too (feature `std`).
  - Small C (`/small-c/`): c-testsuite 220 / 220 on Node and on Glass Wasm.
  - Glass Console's CHIP-8 (`/console/`, 9 / 9) and Game Boy
    (`/console/gameboy/`: every Blargg, Mooneye and acid2 test, S44; with
    wilbertpol's fork, the picture suites, Mealybug and rtc3test 235 / 259,
    S45 to S47; Gambatte's hardware tests 1,490 / 1,873 and 2,375 / 3,352,
    S48 to S50, `grade-gambatte.mjs`;
    the picture processor is a pixel pipeline since M22).
  - Glass Kernel (`/kernel/`): the RISC-V machine (riscv-tests 141 / 141, 1
    skip) and Glass OS on it (systest 46 / 46; every Pane and C example runs
    inside it as WebAssembly).
  - Glass Language Tools (`/tools/`): a Pane language server over LSP, a VS
    Code extension (`.vsix` on the page) and a playground showing every
    message; 32 / 32 known-answer sessions. The hub is at `/series/`.
  - Glass Wasm's command-line build has an x86-64 JIT (S32): the spec
    testsuite passes with every function compiled; `glass-wasm bench`.
    It keeps values in registers (S41), its tail calls are native (S42), and
    a long loop moves from the interpreter into compiled code (S43).
- Glass Wasm is all of WebAssembly 3.0: 2.0 (S34), tail calls, extended
  const, multiple memories, 64-bit memories and tables, relaxed SIMD (S36),
  typed function references and exceptions (S37), and garbage collection
  (S38). The whole `wg-3.0` testsuite passes: 65,199 / 65,199 in 258 files,
  interpreted and with the JIT. Objects are collected by mark and sweep
  (S39), and the debugger's Heap box shows them. Threads (S40): shared
  memories, atomics, wait and notify, graded by the threads proposal's own
  testsuite (551 / 551, submodule `packages/wasm/threads`); the debugger
  starts threads through a `thread` host and lists them. No roadmap
  milestone or stretch item is left.
- Glass Console's Game Boy is also a Game Boy Color (S35): 218 / 250,
  cgb-acid2 included; `node packages/console/scripts/grade-gb.mjs` grades
  both machines (S44 has the timing model; S45 the wider collection and what
  is left out; S46 the pixel pipeline). Ideas, not commitments: the last 8
  Mealybug tests (the CGB's TILE_SEL glitch, DMG window toggling), a
  dot-by-dot OAM scan (Strikethrough), the remaining wilbertpol timing
  tests, the CGB boot ROM's per-title palettes, a link cable,
  the rest of Gambatte's tests (S50 lists what is left: VRAM DMA,
  the speed switch's sound and LCD edge cases, the window, LYC, sound), GBMicrotest and SameSuite.
- The stretch list is done. Owner-only steps are in NEEDS-VIN.md (publishing
  the VS Code extension; branch protection names).
- Glass OS: rebuild with `node packages/kernel/scripts/build-os.mjs` (clang
  18, lld, `rustup target add riscv32im-unknown-none-elf`); commit
  `public/os/`, which CI checks is reproducible. Its known answers are
  `cargo test -p glass-kernel --test os`. Ideas, not commitments: stdin and
  files for the `c` host, copy-on-write fork, demand-paged stack.
- Glass Language Tools: `npm run grade -w @glass/tools` (32 sessions);
  `node packages/tools/scripts/grade.mjs --record` re-records the answers, and
  every changed answer must be read and checked before committing.

## Known gaps

- e2e runs locally, not in CI (deliberate, to save Actions minutes).
- Wide syntax trees need horizontal scroll.
- `frame-ancestors` can't be set on GitHub Pages.
- Small C: grading on Glass Wasm takes about 20 s (8 queens alone is 1.1 billion
  steps); the code generator does no optimisation.
