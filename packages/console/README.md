# Glass Console

**A games machine you can see through**, in two parts, written from scratch in
Rust (no dependencies) and compiled to WebAssembly so they run in your browser:
a CHIP-8, the 1977 virtual machine behind a generation of hobby games, and the
original 1989 Game Boy. Play, then pause: every register, the instruction about
to run, memory, the Game Boy's tiles, sprites and sound channels, and where any
pixel on the screen came from.

**Try it:** the CHIP-8 at https://vincentwesley.github.io/glass-compiler/console/
and the Game Boy at https://vincentwesley.github.io/glass-compiler/console/gameboy/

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

## The Game Boy and Game Boy Color, graded by Blargg, Mooneye and the acid2 tests

![The Game Boy: dmg-acid2's face, a pixel of its nose traced to sprite 1](../../docs/screenshots/gameboy-desktop-dark.png)

The SM83 CPU, timer, picture processor, four-channel sound, OAM DMA, joypad,
serial port and MBC1/2/3/5 cartridges (and the MBC1 multicart). **Every
graded test ROM passes: 126 of 126 on the DMG and 119 of 119 on the Game Boy
Color** (from the pinned collection c-sp/gameboy-test-roms v7.0, test time
only). On the DMG:

- **Blargg:** all of cpu_instrs, instr_timing, mem_timing and mem_timing-2,
  halt_bug, and all 12 of dmg_sound, wave RAM read and written while it plays
  included.
- **dmg-acid2:** the screen equals the reference picture pixel for pixel.
- **Mooneye (tests for the original Game Boy):** all 94, picture processor
  timing included: mode 3 grows with the scroll and each sprite to the dot (as
  measured by intr_2_mode0_timing_sprites), the STAT interrupts and LY change
  a cycle ahead of the mode, the first line after the LCD is turned on, the
  power-on state of DIV and every I/O register, the serial clock's phase, and
  the timer's glitches.

**The Game Boy Color** runs any cartridge that asks for one (header byte
0x143): double speed, two VRAM banks, eight work RAM banks, eight background
and eight sprite palettes of 15-bit colours, the background attribute map
(palette, bank, flips, priority), OAM-order sprite priority, and VRAM DMA
(general and H-blank). Graded on it: all 32 Blargg tests (every CPU and
timing test, `interrupt_time` in double speed, all 12 of cgb_sound),
**cgb-acid2 pixel for pixel**, and all 86 Mooneye tests for the CGB. On the
page it draws in colour, shows the sixteen palettes and both tile banks, and
names the palette and bank of any pixel you click. Its power-on colourisation
of old DMG games is not modelled: they run as a DMG.

On the page: click any pixel to see its layer, tile, sprite and colour; watch
all 384 tiles and the sprites on screen; step one instruction back exactly
(the machine replays from the frame's snapshot); mute any sound channel. The
cartridges bundled are Conway's Life by NovaSquirrel (zlib) and dmg-acid2 by
Matt Currie (MIT).

## What you can do

- Play seven programs from the [CHIP-8 Archive](https://github.com/JohnEarnest/chip8Archive)
  (all CC0) with your keyboard (1234, QWER, ASDF, ZXCV) or the on-screen keypad,
  or open your own `.ch8` file. It never leaves your browser.
- Click a pixel (or move with the arrow keys) to see which instruction last drew
  it, on which frame, and from which sprite row.
- Step one instruction or one frame, and go back up to ten seconds.
- Switch each CHIP-8 quirk on or off and see what breaks.

Design notes: [docs/DECISIONS.md](../../docs/DECISIONS.md) S21 to S23, S25, S35 and S44.

## Running it yourself

From the repository root, with Rust (pinned in `rust-toolchain.toml`) and Node 24:

```sh
git submodule update --init --depth 1     # the test suite
cargo test -p glass-console               # unit tests
npm run grade -w @glass/console           # the CHIP-8 test suite against its pictures
node scripts/grade-gb.mjs                 # the Game Boy test ROMs (downloads them once)
npm run dev -w @glass/console             # the page at http://localhost:5173/glass-compiler/console/
npm run test:e2e -w @glass/console        # Playwright + axe on the built site
node scripts/record-results.mjs console   # re-record results.json
```

The CLI runs any program headless:
`cargo run --release -p glass-console -- chip8 game.ch8 --frames 300` prints
the CHIP-8 screen; `-- gb game.gb --frames 600 --screen` prints the Game Boy's
serial output, registers and screen.

## Licence and credits

MIT, copyright (c) 2026 Vin's Atelier (Vincent Wesley). Designed and built by
Vin, Vin's Atelier. The bundled CHIP-8 programs are CC0, by their authors (see
`public/roms/CREDITS.txt`); the Game Boy cartridges are zlib and MIT (see
`public/gb/LICENSES.txt`); the test suites are used at test time only, never
shipped (see [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md)).
The logo (by @portus_workstation / @wason25_pz) and the credits-card art are all
rights reserved; see [NOTICE.md](../../NOTICE.md). Provided as is, no warranty.
