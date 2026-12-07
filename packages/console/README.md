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

## The Game Boy and Game Boy Color, graded by Blargg, Mooneye, the acid2 tests and more

![The Game Boy: dmg-acid2's face, a pixel of its nose traced to sprite 1](../../docs/screenshots/gameboy-desktop-dark.png)

The SM83 CPU, timer, picture processor, four-channel sound, OAM DMA, joypad,
serial port and MBC1/2/3/5 cartridges (the MBC1 multicart, the MBC30's 256
banks and the MBC3's real-time clock too). **235 of 259
graded test ROMs pass on the DMG and 218 of 250 on the Game Boy Color** (from
the pinned collection c-sp/gameboy-test-roms v7.0, test time only): every
Blargg, Mooneye and acid2 test, and most of wilbertpol's Mooneye fork, the
picture tests and Mealybug Tearoom's mid-line tests. On the DMG:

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
- **wilbertpol's Mooneye fork:** 74 of 95. The 21 that do not pass measure
  picture processor and timer timing to the M-cycle where this older fork
  and Mooneye's own (newer) tests disagree with this model; each is listed on
  the page.
- **Picture tests:** Bully, both TurtleTests window tests, Scribbltests
  (lycscx, lycscy, palettely, scxly, statcount-auto) and little-things
  firstwhite equal their pictures pixel for pixel. Strikethrough is 7 pixels
  off: its sprite search reads OAM while DMA writes it, and the OAM scan
  takes the line's sprites all at once.
- **Cartridges:** all three parts of rtc3test (the MBC3 clock: ticks, halt,
  rollovers, out-of-range values, sub-second writes) and mbc3-tester. The
  clock runs on emulated time, so a run is the same every time; the page's
  status line shows it.
- **Mealybug Tearoom:** 22 of 24 PPU tests. The picture processor draws pixel
  by pixel (a background and a sprite queue fed by a six-step fetcher,
  modelled on SameBoy), so a palette, scroll, LCDC or WX write in the middle
  of a line shows from the pixel it reaches (DECISIONS S46).
- **Gambatte's hardware tests:** 1,490 of 1,873 on the DMG and 2,375 of
  3,352 on the Game Boy Color, graded by the rules of Gambatte's own test
  runner (`node scripts/grade-gambatte.mjs`); thousands of ROMs that each
  time one register access to the clock cycle. The page counts them by
  folder (DECISIONS S48).

**The Game Boy Color** runs any cartridge that asks for one (header byte
0x143): double speed, two VRAM banks, eight work RAM banks, eight background
and eight sprite palettes of 15-bit colours, the background attribute map
(palette, bank, flips, priority), OAM-order sprite priority, and VRAM DMA
(general and H-blank). Graded on it: all 32 Blargg tests (every CPU and
timing test, `interrupt_time` in double speed, all 12 of cgb_sound),
**cgb-acid2 pixel for pixel**, all 86 Mooneye tests for the CGB, 67 of 91 of
wilbertpol's fork, 8 of 10 picture tests (cgb-acid-hell is 2 pixels off,
from registers changed mid-line), and 21 of 27 of Mealybug Tearoom's PPU
tests against the CGB-C pictures. On the
page it draws in colour, shows the sixteen palettes and both tile banks, and
names the palette and bank of any pixel you click. Graded on Game Boy Color
hardware, a DMG cartridge gets the boot ROM's default colours; the palettes
it picks for particular titles are not modelled, and on the page DMG
cartridges run as a DMG.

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

Design notes: [docs/DECISIONS.md](../../docs/DECISIONS.md) S21 to S23, S25, S35 and S44 to S48.

## Running it yourself

From the repository root, with Rust (pinned in `rust-toolchain.toml`) and Node 24:

```sh
git submodule update --init --depth 1     # the test suite
cargo test -p glass-console               # unit tests
npm run grade -w @glass/console           # the CHIP-8 test suite against its pictures
node scripts/grade-gb.mjs                 # the Game Boy test ROMs (downloads them once)
node scripts/grade-gambatte.mjs           # Gambatte's hardware tests (a few minutes)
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
