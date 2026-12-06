#!/usr/bin/env node
// Grades Glass Console's Game Boy (DMG) and Game Boy Color with Blargg's test
// ROMs, the Mooneye test suite (and wilbertpol's fork), dmg-acid2, cgb-acid2 and
// the picture suites (Bully, Strikethrough, TurtleTests, Scribbltests, little-things, cgb-acid-hell) and
// Mealybug Tearoom's mid-line register tests, and the cartridge tests (rtc3test's three parts, chosen
// with button presses, and mbc3-tester), from the pinned
// collection fetch-gb-tests.mjs downloads. Each machine runs the tests meant
// for it, forced with --dmg or --cgb (Blargg's ROMs ask for a Game Boy Color). Each ROM runs headless in the release CLI:
// - Blargg's report "Passed"/"Failed" over the serial port, or in cartridge RAM
//   (status byte at A000 after the DE B0 61 signature); two report only on
//   screen and are compared with their reference picture;
// - Mooneye's end with LD B,B and pass with 3 5 8 13 21 34 in B C D E H L;
// - dmg-acid2's and cgb-acid2's screens must equal their reference pictures
//   pixel for pixel (Game Boy Color colours widened as (x << 3) | (x >> 2)).
// Mooneye names the models a test is for in its file name.
//   node packages/console/scripts/grade-gb.mjs [--json]
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { basename, join, relative, resolve } from 'node:path';
import { readPng } from './png.mjs';

const root = resolve(import.meta.dirname, '../../..');
const roms = join(root, 'packages/console/gb-test-roms');
const json = process.argv.includes('--json');

execFileSync('node', [join(import.meta.dirname, 'fetch-gb-tests.mjs')], { stdio: json ? 'ignore' : 'inherit' });
execFileSync('cargo', ['build', '--quiet', '--release', '-p', 'glass-console'], { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
const bin = join(root, 'target/release/glass-console');

let model = '--dmg';
const run = (rom, frames, extra = []) => {
  const out = execFileSync(bin, ['gb', rom, '--frames', String(frames), model, ...extra], { maxBuffer: 1 << 26 }).toString().trimEnd().split('\n');
  const status = out.slice(-3).join('\n');
  return { out, status, screen: extra.includes('--screen') || extra.includes('--rgb') ? out.slice(0, 144) : [] };
};

/** Compares a screen (rows of shades 0–3) with a reference picture (white is shade 0, black 3). */
function pictureDiff(screen, png) {
  const img = readPng(readFileSync(png));
  let diff = 0;
  for (let y = 0; y < 144; y++) for (let x = 0; x < 160; x++) if (Math.round((255 - img.lum(x, y)) / 85) !== Number(screen[y][x])) diff++;
  return diff;
}

/** Compares a screen of 15-bit colours (--rgb) with a reference picture. On the DMG (`model` --dmg)
 * the four shades are #FFFFFF, #AAAAAA, #555555 and #000000. */
function colourDiff(screen, png) {
  const img = readPng(readFileSync(png));
  const shades = { 0x1f: 255, 0x15: 170, 0x0a: 85, 0: 0 };
  const e = model === '--dmg' ? (v) => shades[v] : (v) => (v << 3) | (v >> 2);
  let diff = 0;
  for (let y = 0; y < 144; y++) {
    const row = screen[y].split(' ');
    for (let x = 0; x < 160; x++) {
      const c = parseInt(row[x], 16);
      const [r, g, b] = img.rgb(x, y);
      if (e(c & 31) !== r || e((c >> 5) & 31) !== g || e((c >> 10) & 31) !== b) diff++;
    }
  }
  return diff;
}

const results = [];
const add = (suite, name, pass, reason) => {
  results.push({ suite, name, outcome: pass ? 'pass' : 'fail', ...(pass ? {} : { reason }) });
  if (!json) console.log(`${(pass ? 'pass' : 'FAIL').padEnd(5)} ${suite.padEnd(8)} ${name}${pass ? '' : `  ${reason}`}`);
};

// ------------------------------------------------------------ Blargg
const B = join(roms, 'blargg');
const blargg = [
  ...readdirSync(join(B, 'cpu_instrs/individual')).map((f) => ['cpu_instrs/individual/' + f, 2400]),
  ['cpu_instrs/cpu_instrs.gb', 4000],
  ['instr_timing/instr_timing.gb', 300],
  ...readdirSync(join(B, 'mem_timing/individual')).map((f) => ['mem_timing/individual/' + f, 300]),
  ['mem_timing/mem_timing.gb', 300],
  ...readdirSync(join(B, 'dmg_sound/rom_singles')).map((f) => ['dmg_sound/rom_singles/' + f, 2400]),
];
for (const [rel, frames] of blargg) {
  const { status } = run(join(B, rel), frames);
  const serial = /serial="(.*)"/.exec(status)?.[1] ?? '';
  const ram = /ram_status=(\w+) ram_text="(.*)"/.exec(status);
  const text = ram ? ram[2] : serial;
  const pass = ram ? ram[1] === '00' : /Passed/.test(serial) && !/Failed/.test(serial);
  add('blargg', rel.replace(/\.gb$/, '').replace('/rom_singles/', '/').replace('/individual/', '/'), pass, (text.replace(/\\n/g, ' ').trim() || 'no result').slice(-160));
}
for (const [rel, png, frames] of [
  ['halt_bug.gb', 'halt_bug-dmg-cgb.png', 120],
  ['mem_timing-2/mem_timing.gb', 'mem_timing-2/mem_timing-dmg-cgb.png', 240],
]) {
  const { screen } = run(join(B, rel), frames, ['--screen']);
  const diff = pictureDiff(screen, join(B, png));
  add('blargg', rel.replace(/\.gb$/, '').replace('mem_timing-2/mem_timing', 'mem_timing-2'), diff === 0, `${diff} pixels differ from ${png}`);
}

// ------------------------------------------------------------ dmg-acid2
{
  const { screen } = run(join(roms, 'dmg-acid2/dmg-acid2.gb'), 60, ['--screen']);
  const diff = pictureDiff(screen, join(roms, 'dmg-acid2/dmg-acid2-dmg.png'));
  add('acid2', 'dmg-acid2', diff === 0, `${diff} pixels differ from dmg-acid2-dmg.png`);
}

// ------------------------------------------------------------ Mooneye
const M = join(roms, 'mooneye-test-suite');
const files = (d) => readdirSync(d).flatMap((f) => (statSync(join(d, f)).isDirectory() ? files(join(d, f)) : f.endsWith('.gb') ? [join(d, f)] : []));
/** Mooneye names the models a test is for after its last dash: G is the DMG, dmgABC its later revisions. */
export function forDmg(name) {
  const m = /-([A-Za-z0-9]+)$/.exec(name);
  if (!m) return true;
  const suffix = m[1];
  if (/^dmg(ABC|ABCmgb)$/.test(suffix)) return true;
  if (/^(dmg0|mgb|sgb|sgb2|cgb|agb|ags)/.test(suffix)) return false;
  return /^[ABCGSM]+$/.test(suffix) ? suffix.includes('G') : true;
}
const mooneye = [...files(join(M, 'acceptance')), ...files(join(M, 'emulator-only'))].sort();
let notForDmg = 0;
for (const f of mooneye) {
  const name = relative(M, f).replace(/\.gb$/, '');
  if (!forDmg(basename(name))) {
    notForDmg++;
    continue;
  }
  const { status } = run(f, 1200, ['--mooneye']);
  const regs = /ld_b_b=(\w+) regs=([0-9A-F ]+) pc/.exec(status);
  const pass = regs?.[1] === 'true' && regs[2].trim() === '03 05 08 0D 15 22';
  add('mooneye', name, pass, regs?.[1] === 'true' ? (regs[2].trim() === '42 42 42 42 42 42' ? 'the test reported a failure' : `registers ${regs[2].trim()}`) : 'did not finish');
}

// ------------------------------------------------------------ More of the collection
// wilbertpol's fork of Mooneye (more picture processor timing; graded like Mooneye, by model),
// and the suites that end on a picture: Bully, Strikethrough, TurtleTests, Scribbltests,
// little-things firstwhite (and on the Game Boy Color, cgb-acid-hell).
const W = join(roms, 'mooneye-test-suite-wilbertpol');
const wilbertpol = ['acceptance', 'emulator-only', 'misc'].flatMap((d) => files(join(W, d))).sort();
function gradeWilbertpol(suite, isFor) {
  let skipped = 0;
  for (const f of wilbertpol) {
    const name = relative(W, f).replace(/\.gb$/, '');
    if (!isFor(basename(name))) {
      skipped++;
      continue;
    }
    const { status } = run(f, 1200, ['--mooneye']);
    const regs = /regs=([0-9A-F ]+) pc/.exec(status)?.[1].trim();
    const pass = regs === '03 05 08 0D 15 22';
    add(suite, name, pass, regs === '42 42 42 42 42 42' ? 'the test reported a failure' : 'the values it read differ from the ones it expects (picture processor or timer timing)');
  }
  return skipped;
}
const pictures = (cgb) => [
  ['bully', 'bully/bully.gb', 'bully/bully.png'],
  ['strikethrough', 'strikethrough/strikethrough.gb', `strikethrough/strikethrough-${cgb ? 'cgb' : 'dmg'}.png`],
  ...['window_y_trigger', 'window_y_trigger_wx_offscreen'].map((t) => [`turtle/${t}`, `turtle-tests/${t}/${t}.gb`, `turtle-tests/${t}/${t}.png`]),
  ...['lycscx', 'lycscy'].map((t) => [`scribbltests/${t}`, `scribbltests/${t}/${t}.gb`, `scribbltests/${t}/${t}-cgb-dmg.png`]),
  ['scribbltests/palettely', 'scribbltests/palettely/palettely.gb', `scribbltests/palettely/palettely-${cgb ? 'cgb' : 'dmg'}.png`],
  // scxly's CGB picture uses green shades no Game Boy Color boot ROM gives a cartridge with no title.
  ...(cgb ? [] : [['scribbltests/scxly', 'scribbltests/scxly/scxly.gb', 'scribbltests/scxly/scxly-dmg.png']]),
  ['scribbltests/statcount-auto', 'scribbltests/statcount/statcount-auto.gb', 'scribbltests/statcount/statcount_auto-cgb-dmg.png'],
  ['little-things/firstwhite', 'little-things-gb/firstwhite.gb', 'little-things-gb/firstwhite-dmg-cgb.png'],
  ...(cgb ? [['cgb-acid-hell', 'cgb-acid-hell/cgb-acid-hell.gbc', 'cgb-acid-hell/cgb-acid-hell.png']] : []),
];
const REASONS = {
  strikethrough: 'the sprite search reads OAM while OAM DMA writes it; the OAM scan takes the line\'s sprites all at once',
  'cgb-acid-hell': 'a register changed in the middle of a line reaches the pixels a dot out',
  m3_lcdc_bg_en_change: 'turning the background off while a sprite at the left edge is fetched shows a dot early',
  m3_lcdc_win_en_change_multiple_wx: 'turning the window on and off on the dot WX matches: not every DMG window glitch is modelled',
  m3_lcdc_obj_size_change_scx: 'changing the sprite height during a sprite fetch under a fine scroll is a dot out',
  m3_lcdc_tile_sel_change: 'the Game Boy Color\'s TILE_SEL glitch is modelled only in part',
  m3_lcdc_tile_sel_change2: 'the Game Boy Color\'s TILE_SEL glitch is modelled only in part',
  m3_lcdc_tile_sel_win_change: 'the Game Boy Color\'s TILE_SEL glitch is modelled only in part',
  m3_lcdc_tile_sel_win_change2: 'the Game Boy Color\'s TILE_SEL glitch is modelled only in part',
  m3_wx_4_change_sprites: 'WX changed while a sprite is fetched is a dot out on the Game Boy Color',
};
function gradePictures(suite, cgb) {
  for (const [name, rom, png] of pictures(cgb)) {
    const { screen } = run(join(roms, rom), 600, ['--rgb']);
    const diff = colourDiff(screen, join(roms, png));
    add(suite, name, diff === 0, `${diff} pixels differ from ${basename(png)}${REASONS[name] ? `: ${REASONS[name]}` : ''}`);
  }
}
// Mealybug Tearoom's PPU tests change registers in the middle of a line and
// end with LD B,B; each machine's screen must equal the reference taken on a
// DMG-B (_dmg_blob) or a CGB-C (_cgb_c).
const Y = join(roms, 'mealybug-tearoom-tests/ppu');
function gradeMealybug(suite, suffix) {
  for (const f of readdirSync(Y).filter((f) => f.endsWith('.gb')).sort()) {
    const name = f.slice(0, -3);
    const png = join(Y, `${name}_${suffix}.png`);
    if (!existsSync(png)) continue;
    const { screen } = run(join(Y, f), 300, ['--rgb', '--mooneye']);
    const diff = colourDiff(screen, png);
    add(suite, name, diff === 0, `${diff} pixels differ from ${basename(png)}${REASONS[name] ? `: ${REASONS[name]}` : ''}`);
  }
}
// The MBC3's clock and banks. rtc3test's parts are picked from its menu with
// button presses (--press BUTTON@FROM-TO, in frames) and run for 8 to 26
// emulated seconds. mbc3-tester's Game Boy Color picture is not graded: its
// green (#7BFF4A) is not the boot ROM's (#7BFF31, as the collection documents).
const cartridges = (cgb) => [
  ['rtc3test/basic', 'rtc3test/rtc3test.gb', `rtc3test/rtc3test-basic-tests-${cgb ? 'cgb' : 'dmg'}.png`, ['--press', 'a@30-35'], 1500],
  ['rtc3test/range', 'rtc3test/rtc3test.gb', `rtc3test/rtc3test-range-tests-${cgb ? 'cgb' : 'dmg'}.png`, ['--press', 'down@30-35', '--press', 'a@40-45'], 1200],
  ['rtc3test/sub-second-writes', 'rtc3test/rtc3test.gb', `rtc3test/rtc3test-sub-second-writes-${cgb ? 'cgb' : 'dmg'}.png`, ['--press', 'down@30-35', '--press', 'down@40-45', '--press', 'a@50-55'], 2200],
  ...(cgb ? [] : [['mbc3-tester', 'mbc3-tester/mbc3-tester.gb', 'mbc3-tester/mbc3-tester-dmg.png', [], 60]]),
];
function gradeCartridges(suite, cgb) {
  for (const [name, rom, png, extra, frames] of cartridges(cgb)) {
    const { screen } = run(join(roms, rom), frames, ['--rgb', ...extra]);
    const diff = colourDiff(screen, join(roms, png));
    add(suite, name, diff === 0, `${diff} pixels differ from ${basename(png)}`);
  }
}
const notForDmgWilbertpol = gradeWilbertpol('wilbertpol', forDmg);
gradePictures('pictures', false);
gradeMealybug('mealybug', 'dmg_blob');
gradeCartridges('cartridges', false);

// ------------------------------------------------------------ Game Boy Color
// The same kinds of test, on the Game Boy Color: Blargg's CPU, timing and CGB sound tests, cgb-acid2,
// and Mooneye's tests for the CGB (C in the models after the dash, or cgbABCDE).
model = '--cgb';
const cgbBlargg = [
  ...readdirSync(join(B, 'cpu_instrs/individual')).map((f) => ['cpu_instrs/individual/' + f, 2400]),
  ['cpu_instrs/cpu_instrs.gb', 4000],
  ['instr_timing/instr_timing.gb', 300],
  ...readdirSync(join(B, 'mem_timing/individual')).map((f) => ['mem_timing/individual/' + f, 300]),
  ['mem_timing/mem_timing.gb', 300],
  ...readdirSync(join(B, 'cgb_sound/rom_singles')).map((f) => ['cgb_sound/rom_singles/' + f, 2400]),
];
for (const [rel, frames] of cgbBlargg) {
  const { status } = run(join(B, rel), frames);
  const serial = /serial="(.*)"/.exec(status)?.[1] ?? '';
  const ram = /ram_status=(\w+) ram_text="(.*)"/.exec(status);
  const text = ram ? ram[2] : serial;
  const pass = ram ? ram[1] === '00' : /Passed/.test(serial) && !/Failed/.test(serial);
  add('cgb-blargg', rel.replace(/\.gb$/, '').replace('/rom_singles/', '/').replace('/individual/', '/'), pass, (text.replace(/\\n/g, ' ').trim() || 'no result').slice(-160));
}
for (const [rel, png, frames] of [
  ['halt_bug.gb', 'halt_bug-dmg-cgb.png', 120],
  ['mem_timing-2/mem_timing.gb', 'mem_timing-2/mem_timing-dmg-cgb.png', 240],
  ['interrupt_time/interrupt_time.gb', 'interrupt_time/interrupt_time-cgb.png', 120],
]) {
  const { screen } = run(join(B, rel), frames, ['--rgb']);
  const diff = colourDiff(screen, join(B, png));
  add('cgb-blargg', rel.replace(/\.gb$/, '').replace('mem_timing-2/mem_timing', 'mem_timing-2').replace('interrupt_time/interrupt_time', 'interrupt_time'), diff === 0, `${diff} pixels differ from ${png}`);
}
{
  const { screen } = run(join(roms, 'cgb-acid2/cgb-acid2.gbc'), 120, ['--rgb', '--mooneye']);
  const diff = colourDiff(screen, join(roms, 'cgb-acid2/cgb-acid2.png'));
  add('cgb-acid2', 'cgb-acid2', diff === 0, `${diff} pixels differ from cgb-acid2.png`);
}
/** Mooneye's tests for the Game Boy Color: C among the models after the dash, or the CGB's revisions A to E. */
export function forCgb(name) {
  const m = /-([A-Za-z0-9]+)$/.exec(name);
  if (!m) return true;
  const suffix = m[1];
  if (suffix === 'cgb' || suffix === 'cgbABCDE') return true;
  if (/^(dmg|mgb|sgb|sgb2|cgb0|agb|ags)/.test(suffix)) return false;
  return /^[ABCGSM]+$/.test(suffix) ? suffix.includes('C') : true;
}
let notForCgb = 0;
for (const f of [...mooneye, ...files(join(M, 'misc'))].sort()) {
  const name = relative(M, f).replace(/\.gb$/, '');
  if (!forCgb(basename(name))) {
    notForCgb++;
    continue;
  }
  const { status } = run(f, 1200, ['--mooneye']);
  const regs = /ld_b_b=(\w+) regs=([0-9A-F ]+) pc/.exec(status);
  const pass = regs?.[1] === 'true' && regs[2].trim() === '03 05 08 0D 15 22';
  add('cgb-mooneye', name, pass, regs?.[1] === 'true' ? (regs[2].trim() === '42 42 42 42 42 42' ? 'the test reported a failure' : `registers ${regs[2].trim()}`) : 'did not finish');
}
const notForCgbWilbertpol = gradeWilbertpol('cgb-wilbertpol', forCgb);
gradePictures('cgb-pictures', true);
gradeMealybug('cgb-mealybug', 'cgb_c');
gradeCartridges('cgb-cartridges', true);

const commit = 'c-sp/gameboy-test-roms v7.0';
const passed = results.filter((r) => r.outcome === 'pass').length;
const dmg = results.filter((r) => !r.suite.startsWith('cgb-'));
const cgb = results.filter((r) => r.suite.startsWith('cgb-'));
const count = (rs) => rs.filter((r) => r.outcome === 'pass').length;
if (json) console.log(JSON.stringify({ commit, passed, total: results.length, notForDmg: notForDmg + notForDmgWilbertpol, notForCgb: notForCgb + notForCgbWilbertpol, results }));
else {
  console.log(`\nDMG: ${count(dmg)} / ${dmg.length} pass (${notForDmg + notForDmgWilbertpol} Mooneye tests are for other models and not graded)`);
  console.log(`Game Boy Color: ${count(cgb)} / ${cgb.length} pass (${notForCgb + notForCgbWilbertpol} Mooneye tests are for other models and not graded)`);
}
