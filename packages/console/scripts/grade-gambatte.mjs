#!/usr/bin/env node
// Grades Glass Console's Game Boy (DMG) and Game Boy Color with Gambatte's
// hardware tests (the gambatte folder of the pinned collection
// fetch-gb-tests.mjs downloads), by the rules of Gambatte's own test runner:
// - each ROM runs for 15 frames' time from power on (1053360 clocks);
// - its file name says which machines it is for and what it must show:
//   "dmg08_cgb04c_out<X>" both, "dmg08_out<X>" the DMG (and "cgb04c_out<Y>"
//   the Game Boy Color, if also there), a plain "_out<X>" the Game Boy Color;
// - <X> is hex digits the test prints at the top left of the screen, 8 by 8
//   pixels each, in black on white; "audio0" or "audio1" means the sound must
//   be silent, or must change, over the last frame;
// - a test with a picture beside it ("_dmg08_cgb04c.png", "_dmg08.png",
//   "_cgb04c.png") must equal it pixel for pixel, Game Boy Color colours
//   mapped as the runner maps them.
//   node packages/console/scripts/grade-gambatte.mjs [--json] [--fails] [--only <regexp>]
// (--only grades just the tests whose path matches the regular expression.)
import { execFile, execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join, relative, resolve } from 'node:path';
import { readPng } from './png.mjs';

const root = resolve(import.meta.dirname, '../../..');
const G = join(root, 'packages/console/gb-test-roms/gambatte');
const json = process.argv.includes('--json');
const only = process.argv.includes('--only') ? process.argv[process.argv.indexOf('--only') + 1] : '';

execFileSync('node', [join(import.meta.dirname, 'fetch-gb-tests.mjs')], { stdio: json ? 'ignore' : 'inherit' });
execFileSync('cargo', ['build', '--quiet', '--release', '-p', 'glass-console'], { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
const bin = join(root, 'target/release/glass-console');

/** The hex digits the tests print: each one's eight rows, a set bit black (the tiles in the tests' own font). */
const DIGITS = {
  0: '00 7f 41 41 41 41 41 7f', 1: '00 08 08 08 08 08 08 08', 2: '00 7f 01 01 7f 40 40 7f', 3: '00 7f 01 01 3f 01 01 7f',
  4: '00 41 41 41 7f 01 01 01', 5: '00 7f 40 40 7e 01 01 7e', 6: '00 7f 40 40 7f 41 41 7f', 7: '00 7f 01 02 04 08 10 10',
  8: '00 3e 41 41 3e 41 41 3e', 9: '00 7f 41 41 7f 01 01 7f', A: '00 08 22 41 7f 41 41 41', B: '00 7e 41 41 7e 41 41 7e',
  C: '00 3e 41 40 40 40 41 3e', D: '00 7e 41 41 41 41 41 7e', E: '00 7f 40 40 7f 40 40 7f', F: '00 7f 40 40 7f 40 40 40',
};

const walk = (d) => readdirSync(d).flatMap((f) => (statSync(join(d, f)).isDirectory() ? walk(join(d, f)) : [join(d, f)]));
const jobs = [];
for (const f of walk(G).filter((f) => /\.gbc?$/.test(f) && new RegExp(only).test(relative(G, f))).sort()) {
  const s = f.replace(/\.gbc?$/, '');
  const b = s.slice(s.lastIndexOf('/') + 1);
  let dmg = null;
  let cgb = null;
  if (b.includes('dmg08_cgb04c_out')) dmg = cgb = 'dmg08_cgb04c_out';
  else if (b.includes('dmg08_out')) {
    dmg = 'dmg08_out';
    if (b.includes('cgb04c_out')) cgb = 'cgb04c_out';
  } else if (b.includes('_out')) cgb = '_out';
  const want = (key) => /^audio[01]|^[0-9A-Fa-f]+/.exec(b.slice(b.indexOf(key) + key.length))?.[0];
  if (dmg && want(dmg)) jobs.push({ f, model: 'dmg', want: want(dmg) });
  if (cgb && want(cgb)) jobs.push({ f, model: 'cgb', want: want(cgb) });
  if (existsSync(s + '_dmg08_cgb04c.png')) for (const model of ['dmg', 'cgb']) jobs.push({ f, model, png: s + '_dmg08_cgb04c.png' });
  else {
    if (existsSync(s + '_dmg08.png')) jobs.push({ f, model: 'dmg', png: s + '_dmg08.png' });
    if (existsSync(s + '_cgb04c.png')) jobs.push({ f, model: 'cgb', png: s + '_cgb04c.png' });
  }
}

/** A 15-bit colour as the runner sees it: the DMG's four shades, or the Game Boy Color's colour correction. */
function toRgb(c, model) {
  if (model === 'dmg') return { 0x7fff: 0xf8f8f8, 0x56b5: 0xa8a8a8, 0x294a: 0x505050, 0: 0 }[c] ?? -1;
  const r = c & 31;
  const g = (c >> 5) & 31;
  const b = (c >> 10) & 31;
  return ((((r * 13 + g * 2 + b) >> 1) << 16) | (((g * 3 + b) << 1) << 8) | ((r * 3 + g * 2 + b * 11) >> 1)) & 0xf8f8f8;
}

const run = (j) =>
  new Promise((res) =>
    execFile(bin, ['gb', j.f, '--clocks', '1053360', `--${j.model}`, '--rgb'], { maxBuffer: 1 << 26 }, (_err, out) => res(out ? out.toString().split('\n') : [])),
  );

function grade(j, out) {
  if (out.length < 145) return 'did not run';
  const px = (x, y) => toRgb(parseInt(out[y].split(' ')[x], 16), j.model);
  if (j.png) {
    const img = readPng(readFileSync(j.png));
    let diff = 0;
    for (let y = 0; y < 144; y++)
      for (let x = 0; x < 160; x++) {
        const [r, g, b] = img.rgb(x, y);
        if ((((r << 16) | (g << 8) | b) & 0xf8f8f8) !== px(x, y)) diff++;
      }
    return diff === 0 ? null : `${diff} pixels differ`;
  }
  if (j.want.startsWith('audio')) {
    const varied = /audio_varied=true/.test(out.join('\n'));
    return varied === (j.want === 'audio1') ? null : `the sound ${varied ? 'changes' : 'is silent'}`;
  }
  const tile = (i) => {
    const rows = [];
    for (let y = 0; y < 8; y++) {
      let row = 0;
      for (let x = 0; x < 8; x++) {
        const c = px(i * 8 + x, y);
        if (c !== 0 && c !== 0xf8f8f8) return null;
        row = (row << 1) | (c === 0 ? 1 : 0);
      }
      rows.push(row.toString(16).padStart(2, '0'));
    }
    return rows.join(' ');
  };
  const got = [...j.want].map((_, i) => Object.keys(DIGITS).find((k) => DIGITS[k] === tile(i)) ?? '?').join('');
  return got === j.want.toUpperCase() ? null : `shows ${got}, not ${j.want.toUpperCase()}`;
}

const results = [];
let next = 0;
async function worker() {
  while (next < jobs.length) {
    const j = jobs[next++];
    const why = grade(j, await run(j));
    results.push({ model: j.model, name: relative(G, j.f).replace(/\.gbc?$/, '') + (j.png ? ' (picture)' : ''), pass: why === null, why });
  }
}
await Promise.all(Array.from({ length: availableParallelism() }, worker));
results.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.model < b.model ? -1 : 1));

// Counts by the test's folder (the part of the chip it is about).
const groups = new Map();
for (const r of results) {
  const dir = r.name.includes('/') ? r.name.slice(0, r.name.indexOf('/')) : '(top level)';
  const g = groups.get(dir) ?? { dir, dmg: [0, 0], cgb: [0, 0] };
  g[r.model][1]++;
  if (r.pass) g[r.model][0]++;
  groups.set(dir, g);
}
const total = (m) => {
  const rs = results.filter((r) => r.model === m);
  return { passed: rs.filter((r) => r.pass).length, total: rs.length };
};
const commit = 'c-sp/gameboy-test-roms v7.0, gambatte/';
if (json) console.log(JSON.stringify({ commit, dmg: total('dmg'), cgb: total('cgb'), groups: [...groups.values()] }));
else {
  if (process.argv.includes('--fails')) for (const r of results.filter((r) => !r.pass)) console.log(`FAIL ${r.model} ${r.name}  ${r.why}`);
  for (const g of groups.values()) console.log(`${g.dir.padEnd(28)} DMG ${String(g.dmg[0]).padStart(4)} / ${String(g.dmg[1]).padEnd(4)} Game Boy Color ${String(g.cgb[0]).padStart(4)} / ${g.cgb[1]}`);
  console.log(`\nDMG: ${total('dmg').passed} / ${total('dmg').total} pass`);
  console.log(`Game Boy Color: ${total('cgb').passed} / ${total('cgb').total} pass`);
}
