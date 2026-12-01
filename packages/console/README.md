# Glass Console

**A games machine you can see through.** First a CHIP-8, the 1977 virtual
machine behind a generation of hobby games, written from scratch in Rust (no
dependencies) and compiled to WebAssembly so it runs in your browser. Play a
game, then pause it: every register, every byte of its 4 KiB, the instruction
about to run, and which instruction drew each pixel on the screen. A Game Boy
comes next.

**Try it:** https://vincentwesley.github.io/glass-compiler/console/

![Glass Console: Br8kout on the CHIP-8 screen, a pixel traced to the DRW instruction that drew it](../../docs/screenshots/console-desktop-dark.png)

## Graded by the CHIP-8 test suite

[Timendus's CHIP-8 test suite](https://github.com/Timendus/chip8-test-suite) is
a pinned submodule at `packages/console/chip8-test-suite`. Each test ROM runs
headless, with keys pressed where the suite's README says a person would press
them, and its final screen must equal the suite's own reference picture **pixel
for pixel**.

**9 of 9 graded tests pass**: the CHIP-8 and IBM logos, every opcode (Corax+),
the flags, the six COSMAC VIP quirks, all three keypad opcodes, and the beep
(graded from the buzzer: SOS on its own, a tone exactly while B is held). The
scrolling test is skipped because it needs SUPER-CHIP or XO-CHIP.

## What you can do

- Play seven programs from the [CHIP-8 Archive](https://github.com/JohnEarnest/chip8Archive)
  (all CC0) with your keyboard (1234, QWER, ASDF, ZXCV) or the on-screen keypad,
  or open your own `.ch8` file. It never leaves your browser.
- Click a pixel (or move with the arrow keys) to see which instruction last drew
  it, on which frame, and from which sprite row.
- Step one instruction or one frame, and go back up to ten seconds.
- Switch each CHIP-8 quirk on or off and see what breaks.

Design notes: [docs/DECISIONS.md](../../docs/DECISIONS.md) S21 to S23.

## Running it yourself

From the repository root, with Rust (pinned in `rust-toolchain.toml`) and Node 24:

```sh
git submodule update --init --depth 1     # the test suite
cargo test -p glass-console               # unit tests
npm run grade -w @glass/console           # the test suite against its pictures
npm run dev -w @glass/console             # the page at http://localhost:5173/glass-compiler/console/
npm run test:e2e -w @glass/console        # Playwright + axe on the built site
node scripts/record-results.mjs console   # re-record results.json
```

The CLI runs any program headless and prints its screen:
`cargo run --release -p glass-console -- chip8 game.ch8 --frames 300`.

## Licence and credits

MIT, copyright (c) 2026 Vin's Atelier (Vincent Wesley). Designed and built by
Vin, Vin's Atelier. The bundled programs are CC0, by their authors (see
`public/roms/CREDITS.txt`); the test suite is GPL-3.0 and is used at test time
only, never shipped (see [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md)).
The logo (by @portus_workstation / @wason25_pz) and the credits-card art are all
rights reserved; see [NOTICE.md](../../NOTICE.md). Provided as is, no warranty.
