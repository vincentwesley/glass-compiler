# Glass

**Computers you can see through.** The Glass series is a set of small machines
built from scratch with the glass left off. Each one is a compiler, a virtual
machine, a console or a kernel you can watch working. Click any part and see
where it came from and where it goes next. Real test suites grade every one.

**Live:** https://vincentwesley.github.io/glass-compiler/series/ (the whole series) · **Stage:** finished; only real bugs get fixed

![Glass Compiler on a desktop, dark theme, with a + selected in the Fibonacci example](docs/screenshots/desktop-dark.png)

## Glass Compiler (live)

**Try it:** https://vincentwesley.github.io/glass-compiler/

Write a few lines in **Pane**, a tiny language made for looking at, and watch
every stage of a real compiler work on it: the tokens, the syntax tree, the
bytecode, and a virtual machine stepping through it with its stack and variables
on show. Every stage is linked. Click a `+` in your code and its token, its tree
node, the `ADD` instruction and every VM step that ran it all light up together.

| Desktop, light theme | Phone, dark theme |
| --- | --- |
| ![Light theme on desktop](docs/screenshots/desktop-light.png) | ![Dark theme at 375px wide](docs/screenshots/mobile-dark.png) |

More in [packages/compiler/README.md](packages/compiler/README.md): the Pane
language, keyboard use, and how it is built.

## Glass Wasm (live)

**Try it:** https://vincentwesley.github.io/glass-compiler/wasm/

A WebAssembly virtual machine (all of 3.0, and threads) written from scratch in Rust, then compiled
to WebAssembly so its debugger runs in your browser. Step through a module and
watch the value stack, frames and locals, open blocks, linear memory, the
garbage-collected heap and every thread. It is
graded by the official WebAssembly 3.0 testsuite, and passes all of it:
**65,199 of 65,199 commands**, garbage collection included, plus all 551 of the
threads proposal's. One button runs them again in your browser.

![Glass Wasm stepping through a recursive factorial, four frames deep](docs/screenshots/wasm-desktop-dark.png)

More in [packages/wasm/README.md](packages/wasm/README.md).

## Small C (live)

**Try it:** https://vincentwesley.github.io/glass-compiler/small-c/

A compiler for most of C, written from scratch in the spirit of chibicc. Type C
and watch its tokens, its typed syntax tree (with every conversion C makes on
its own) and the WebAssembly it compiles to, all linked; then run it, or step
through it in Glass Wasm. printf and malloc are C too, compiled with your
program. Graded by c-testsuite: **220 of 220 programs pass, on Node's
WebAssembly and on Glass Wasm**.

![Small C: a linked list in C, its typed syntax tree, its WebAssembly and its output](docs/screenshots/small-c-desktop-dark.png)

More in [packages/small-c/README.md](packages/small-c/README.md).

## Glass Console (live: CHIP-8 and Game Boy)

**Try it:** the [CHIP-8](https://vincentwesley.github.io/glass-compiler/console/)
and the [Game Boy](https://vincentwesley.github.io/glass-compiler/console/gameboy/).

Two machines written from scratch in Rust. Play, then pause and look inside:
registers, memory, the instruction about to run, the Game Boy's tiles, sprites
and sound channels, and, for any pixel you click, where it came from. Step
forwards and back. The CHIP-8 passes **9 of 9** graded tests of Timendus's
suite, screens equal to its pictures pixel for pixel; the Game Boy passes
**235 of 259** graded test ROMs (every Blargg, Mooneye and dmg-acid2 test, and
most of wilbertpol's Mooneye fork, the picture suites and Mealybug Tearoom's
mid-line tests, and the MBC3 clock's rtc3test), and the Game Boy Color **218 of 250**, cgb-acid2 included. Every test that does not pass is
listed on the page with the reason. Gambatte's 3,524 timing ROMs are graded too
(1,490 of 1,873 on the DMG, 2,375 of 3,352 on the Game Boy Color).

![Glass Console: Br8kout, with a pixel traced to the instruction that drew it](docs/screenshots/console-desktop-dark.png)

More in [packages/console/README.md](packages/console/README.md).

## The series

| # | Project | What it is | Graded by | Status |
| --- | --- | --- | --- | --- |
| 1 | [Glass Compiler](packages/compiler) | Pane through tokens, syntax tree, bytecode and a stack VM, every stage linked | Unit tests: 251 / 251; browser checks with axe | **Live** |
| 2 | [Glass Wasm](packages/wasm) | A WebAssembly VM from scratch in Rust, with a debugger for the value stack, locals, linear memory and frames | The official WebAssembly 3.0 spec testsuite: 65,199 / 65,199; the threads testsuite: 551 / 551 | **Live** |
| 3 | [Small C](packages/small-c) | Most of C compiled to WebAssembly in the spirit of chibicc: tokens, typed tree and Wasm, running in Glass Wasm | c-testsuite: 220 / 220 on two engines | **Live** |
| 4 | [Glass Console](packages/console) | A CHIP-8, a Game Boy and a Game Boy Color, with registers, memory, tiles, sprites and every pixel's origin on show | CHIP-8 suite 9 / 9; Game Boy ROMs 235 / 259; Game Boy Color 218 / 250 | **Live** |
| 5 | [Glass Kernel](packages/kernel) | A RISC-V machine and Glass OS, a tiny teaching OS in C on it, with registers, page tables and processes on show | riscv-tests 141 / 141; Glass OS system tests 46 / 46 | **Live** |
| 6 | [Glass Language Tools](packages/tools) | A language server for Pane, a VS Code extension and a playground showing every message | Known-answer LSP sessions: 32 / 32 | **Live** |

They connect. A Pane program compiles to WebAssembly in Glass Compiler, and a
C program in Small C. One click opens either in the Glass Wasm debugger, with
every instruction linked back to the line it came from. Both also run inside
Glass OS on Glass Kernel, as WebAssembly on Glass Wasm built for RISC-V. Every engine (the bytecode VM, your browser's WebAssembly and Glass
Wasm) gives the same output, and that is tested. The order, and why, is in
[docs/PLAN.md](docs/PLAN.md).

## How this repository is laid out

```
packages/glass-ui   the shared debugger kit: step controls, timeline, panels, highlighting, theme, credits
packages/compiler   Glass Compiler
packages/wasm       Glass Wasm: crate/ (Rust VM), spec/ (testsuite submodule), the debugger page
packages/small-c    Small C: src/lang/ (the compiler and its C library), testsuite/ (c-testsuite submodule), the page
packages/wasm-encode the WebAssembly encoder Glass Compiler and Small C share
packages/console    Glass Console: crate/ (Rust machines), chip8-test-suite/ (submodule), the page
packages/hub        the series site (/glass-compiler/series/)
site.config.mjs     every page's path and status
scripts/            site assembly, site checks, recorded test results
docs/               research, plan, decisions, acceptance checks, handover
```

## Privacy and security

Every Glass page is static. There is no server, no accounts, no analytics and
no requests to other sites. Your code runs in your own browser, inside virtual
machines written in TypeScript or Rust, never through `eval`. A strict Content
Security Policy blocks inline scripts and third-party hosts. See
[SECURITY.md](SECURITY.md) to report a problem.

## Running it yourself

You need Node 24 (see `.nvmrc`) and Rust (pinned in `rust-toolchain.toml`,
installed by rustup on first use).

```sh
git submodule update --init --depth 1   # the WebAssembly testsuite, c-testsuite and the CHIP-8 test suite
npm ci --ignore-scripts
npm run dev          # Glass Compiler at http://localhost:5173/glass-compiler/
npm run verify       # typecheck, lint, unit tests and build for every package
npm run test:e2e     # Playwright + axe for every package
```

`npm run build` writes the whole site to `_site/`; `node scripts/check-site.mjs`
checks it, and `node scripts/serve-site.mjs` serves it locally.

## Licence

MIT, copyright (c) 2026 Vin's Atelier (Vincent Wesley). See [LICENSE](LICENSE).

This project is **provided as is, no warranty**: use it at your own risk.

Third-party components and their licences are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The fonts (Space Grotesk,
Inter, Silkscreen and JetBrains Mono) are bundled from
[Fontsource](https://fontsource.org/) under the SIL Open Font License 1.1.

## Credits

Designed and built by Vin, Vin's Atelier (https://vwesley.dev). Logo by
@portus_workstation / @wason25_pz (Instagram). The logo and the credits-card
art are all rights reserved (see [NOTICE.md](NOTICE.md)) and are not covered by
the MIT licence.

---

Made by Vin, Vin's Atelier.
