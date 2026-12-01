#!/usr/bin/env node
// Grades Glass Console's Game Boy (DMG) with Blargg's test ROMs, the Mooneye
// test suite and dmg-acid2, from the pinned collection fetch-gb-tests.mjs
// downloads. Each ROM runs headless in the release CLI:
// - Blargg's report "Passed"/"Failed" over the serial port, or in cartridge RAM
//   (status byte at A000 after the DE B0 61 signature); two report only on
//   screen and are compared with their reference picture;
// - Mooneye's end with LD B,B and pass with 3 5 8 13 21 34 in B C D E H L;
// - dmg-acid2's screen must equal its reference picture pixel for pixel.
// Only tests meant for the original Game Boy (DMG) are graded: Mooneye names
// the models a test is for in its file name.
//   node packages/console/scripts/grade-gb.mjs [--json]
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { basename, join, relative, resolve } from 'node:path';
import { readPng } from './png.mjs';

const root = resolve(import.meta.dirname, '../../..');
const roms = join(root, 'packages/console/gb-test-roms');
const json = process.argv.includes('--json');

execFileSync('node', [join(import.meta.dirname, 'fetch-gb-tests.mjs')], { stdio: json ? 'ignore' : 'inherit' });
execFileSync('cargo', ['build', '--quiet', '--release', '-p', 'glass-console'], { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
const bin = join(root, 'target/release/glass-console');

const run = (rom, frames, extra = []) => {
  const out = execFileSync(bin, ['gb', rom, '--frames', String(frames), ...extra], { maxBuffer: 1 << 24 }).toString().trimEnd().split('\n');
  const status = out.slice(-3).join('\n');
  return { out, status, screen: extra.includes('--screen') ? out.slice(0, 144) : [] };
};

/** Compares a screen (rows of shades 0–3) with a reference picture (white is shade 0, black 3). */
function pictureDiff(screen, png) {
  const img = readPng(readFileSync(png));
  let diff = 0;
  for (let y = 0; y < 144; y++) for (let x = 0; x < 160; x++) if (Math.round((255 - img.lum(x, y)) / 85) !== Number(screen[y][x])) diff++;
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

const commit = 'c-sp/gameboy-test-roms v7.0';
const passed = results.filter((r) => r.outcome === 'pass').length;
if (json) console.log(JSON.stringify({ commit, passed, total: results.length, notForDmg, results }));
else console.log(`\n${passed} / ${results.length} pass (${notForDmg} Mooneye tests are for other models and not graded)`);
