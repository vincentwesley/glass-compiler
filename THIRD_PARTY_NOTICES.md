# Third-party notices

The Glass series code is MIT licensed (see `LICENSE`). This file lists everything
else the repository uses or ships, and under what terms. Items marked *planned*
arrive with a later milestone and are listed so their terms are settled before
they are added. Their licences are checked again when they land.

## Shipped in the website

| Item | Version | Licence | Where |
| --- | --- | --- | --- |
| CodeMirror (`@codemirror/state`, `view`, `commands`, `language`, `streamparser`) | 6.x | MIT | Glass Compiler's and Glass Language Tools' editors |
| `@types/vscode` 1.75.1 | 1.75.1 | MIT | Glass Language Tools: type definitions for the VS Code extension, at build time only (nothing from it ships) |
| Lezer (`@lezer/common`, `highlight`, `lr`) | 1.x | MIT | CodeMirror dependencies |
| `style-mod`, `w3c-keyname`, `crelt`, `@marijn/find-cluster-break` | see lockfile | MIT | CodeMirror dependencies |
| Space Grotesk, Inter, Silkscreen, JetBrains Mono (via Fontsource `@fontsource/*`) | 5.x | SIL Open Font License 1.1 | Every page; licence text in `packages/glass-ui/public/licenses/FONTS-OFL.txt`, served at `/glass-compiler/licenses/FONTS-OFL.txt` |
| Credits card markup and CSS from the house kit (`vendor/house/credits/`) | 2026-11 | MIT (owner's kit) | Every page |

## Owner's own artwork (not MIT)

| Item | Terms |
| --- | --- |
| Vin's Atelier logo (draggable sign-off, `vendor/house/brand/svg/`) | All rights reserved. Designed by Portus Workstation (@portus_workstation / @wason25_pz), see `NOTICE.md` |
| Credits-card character art (`creator.webp`) | All rights reserved, by the owner, see `NOTICE.md` |

## Code derived from other work

| Item | Licence | Where |
| --- | --- | --- |
| Polynomial coefficients and argument reduction constants for `sin`, `cos`, `exp` and `log`, from fdlibm | Copyright (C) 1993 by Sun Microsystems, Inc. "Developed at SunSoft, a Sun Microsystems, Inc. business. Permission to use, copy, modify, and distribute this software is freely granted, provided that this notice is preserved." | Small C's C library (`packages/small-c/src/lang/libc.ts`), compiled into the Small C page |
| The Game Boy picture processor's pixel pipeline (the fetcher's steps, where pixels are dropped for the fine scroll, when the window and sprites start, and the dot each register write reaches it) follows [SameBoy](https://github.com/LIJI32/SameBoy)'s `display.c` and `sm83_cpu.c` by Lior Halphon | Expat (MIT), Copyright (c) Lior Halphon. The model is rewritten in Rust; no code is copied | `packages/console/crate/src/gb/ppu.rs` |
| `packages/console/scripts/grade-gambatte.mjs` grades Gambatte's hardware tests by the rules of [Gambatte](https://github.com/pokemon-speedrunning/gambatte-core)'s test runner (`test/testrunner.cpp`: run time, file-name conventions, colour correction); the digit shapes are the tests' own font | GPL-2.0, Copyright (C) Sindre Aamås and contributors. The rules are restated in JavaScript; no code is copied. The tests are in the collection below, used at test time only | `packages/console/scripts/grade-gambatte.mjs` |
| The shape of Small C (its stages and much of its parser's structure) follows [chibicc](https://github.com/rui314/chibicc) by Rui Ueyama | MIT. No code is copied; Small C is written from scratch in TypeScript | `packages/small-c/` |

## Rust crates

`glass-wasm` has no dependencies: everything is written from scratch.

## Development only (not shipped)

| Item | Licence |
| --- | --- |
| TypeScript, Vite, Vitest, ESLint, typescript-eslint, `globals`, `@types/node` | Apache-2.0 (TypeScript) and MIT (the rest) |
| Rust toolchain (rustc, cargo, clippy, rustfmt) | MIT or Apache-2.0 |
| Playwright (`@playwright/test`), `@axe-core/playwright`, axe-core | Apache-2.0 (Playwright), MPL-2.0 (axe-core) |
| Vendored skills in `.claude/skills/` (design-review references, ship-batch references) | MIT, licence files alongside each |
| [RGBDS](https://rgbds.gbdev.io) 0.9.1, used once to assemble the bundled Conway's Life | MIT | not shipped and not needed to build the site |
| [LLVM](https://llvm.org) clang and lld, to assemble riscv-tests and build Glass Kernel's demo programs and Glass OS | Apache-2.0 with LLVM exceptions | not shipped and not needed to build the site (the built kernel and disk image are committed) |
| [xv6-riscv](https://github.com/mit-pdos/xv6-riscv) by Frans Kaashoek, Robert Morris and Russ Cox (MIT) | MIT, (c) 2006-2024 Frans Kaashoek, Robert Morris, Russ Cox, Massachusetts Institute of Technology (notice in `packages/kernel/os/LICENSE-xv6`) | Glass OS follows xv6's design, structure, function names and system call numbers, and parts of it (the console's line editing, the user-memory copy helpers, the pipe, the user library's `malloc`, which is Kernighan and Ritchie's) closely follow xv6's code. Its notice ships with the source, and the built kernel's disk carries nothing else of xv6 |

## Test suites and test data

| Item | Licence | Status |
| --- | --- | --- |
| [WebAssembly spec testsuite](https://github.com/WebAssembly/spec/tree/wg-3.0/test/core) (`test/core` of WebAssembly/spec, tag `wg-3.0`, shallow submodule at `packages/wasm/spec`) | Apache-2.0 (licence in `packages/wasm/spec/test/LICENSE`, served at `/glass-compiler/wasm/licenses/WEBASSEMBLY-TESTSUITE-LICENSE.txt`) | Glass Wasm: the 258 `.wast` files of `test/core` and its subdirectories are bundled into the Glass Wasm page so it can run them in the browser |
| [WebAssembly threads testsuite](https://github.com/WebAssembly/threads/tree/main/test/core/threads) (`test/core/threads` of WebAssembly/threads, commit `cc535ad`, shallow submodule at `packages/wasm/threads`) | Apache-2.0 (licence in `packages/wasm/threads/test/LICENSE`, the same text as the spec testsuite's, served at the same address) | Glass Wasm: its 13 `.wast` files are bundled into the Glass Wasm page with the others |
| [c-testsuite](https://github.com/c-testsuite/c-testsuite) (commit `5c72756`, shallow submodule at `packages/small-c/testsuite`) | Runner and scripts MIT (c) 2018 Andrew Chambers. The test programs keep their origin's licence, named in each `.otags` file: 150 come from [scc](https://git.simple-cc.org/scc) (a permissive MIT/X- and later ISC-style licence) and 69 from [tcc](https://repo.or.cz/tinycc.git) (LGPL-2.1) | Small C: used at test time only. The programs are never copied into the repository or the site; only their names and results are recorded |
| [Timendus chip8-test-suite](https://github.com/Timendus/chip8-test-suite) (commit `29996e2`, shallow submodule at `packages/console/chip8-test-suite`) | GPL-3.0 (its `LICENSE`) | Glass Console: used at test time only. Its ROMs and pictures are never copied into the repository or the site; only results are recorded (DECISIONS S23) |
| [c-sp/gameboy-test-roms](https://github.com/c-sp/gameboy-test-roms) v7.0 (SHA-256 `b9a9d7a1…3832c`, downloaded by `packages/console/scripts/fetch-gb-tests.mjs` into a git-ignored folder): Blargg's tests (no licence stated), the [Mooneye test suite](https://github.com/Gekkio/mooneye-test-suite) (MIT, Joonas Javanainen) and others, each under its own terms | Glass Console: used at test time only, never copied into the repository or the site (DECISIONS S23) |
| CHIP-8 programs from the [CHIP-8 Archive](https://github.com/JohnEarnest/chip8Archive) (commit `761e3ff`): Br8kout (SharpenedSpoon), Snek, Cave Explorer and the Octojam 1 title card (John Earnest), Super Pong (offstatic), Chipquarium (mattmik), Mini Lights Out (tobiasvl) | CC0 1.0 (the archive's `Readme.md`) | Glass Console: **bundled** in `packages/console/public/roms/`, credited in `CREDITS.txt` there and on the page |
| Conway's Life for Game Boy by NovaSquirrel ([source](https://github.com/NovaSquirrel/GameBoyLife), commit `0a32a91`) | zlib. **Altered:** its old assembler syntax was rewritten mechanically to build with RGBDS 0.9.1 (described in `LICENSES.txt`) | Glass Console: **bundled** as `packages/console/public/gb/life.gb`, licence in `public/gb/LICENSES.txt` |
| [riscv-tests](https://github.com/riscv-software-src/riscv-tests) (commit `fbf2e99`, shallow submodule at `packages/kernel/riscv-tests`, with its nested `env` submodule) | BSD-3-Clause, (c) 2012-2015 The Regents of the University of California (its `LICENSE`) | Glass Kernel: used at test time only. The tests are assembled into the git-ignored `target/`; nothing from the suite is copied into the repository or the site, only results are recorded (DECISIONS S27) |
| [dmg-acid2](https://github.com/mattcurrie/dmg-acid2) by Matt Currie | MIT | Glass Console: **bundled** as `packages/console/public/gb/dmg-acid2.gb`, licence in `public/gb/LICENSES.txt` |
| [cgb-acid2](https://github.com/mattcurrie/cgb-acid2) by Matt Currie | MIT | Glass Console: **bundled** as `packages/console/public/gb/cgb-acid2.gbc` (the Game Boy Color's test picture), licence in `public/gb/LICENSES.txt` |
