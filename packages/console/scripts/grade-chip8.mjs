#!/usr/bin/env node
// Grades Glass Console's CHIP-8 machine with Timendus's CHIP-8 test suite
// (submodule chip8-test-suite/). Each test ROM runs headless in the release
// build of the CLI; its final screen must equal, pixel for pixel, the suite's
// own reference picture (pictures/*.png, a 64×32 screen scaled up). Keys are
// pressed where the suite's README says a person would press them.
//   node packages/console/scripts/grade-chip8.mjs [--json]
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { screenFromPng } from './png.mjs';

const root = resolve(import.meta.dirname, '../../..');
const suite = join(root, 'packages/console/chip8-test-suite');
const json = process.argv.includes('--json');

/** The suite's tests, as its README describes running them on CHIP-8 (COSMAC VIP). */
export const TESTS = [
  { name: '1-chip8-logo', rom: '1-chip8-logo.ch8', picture: 'chip-8-logo.png', what: 'the CHIP-8 logo: the first instructions work' },
  { name: '2-ibm-logo', rom: '2-ibm-logo.ch8', picture: 'ibm-logo.png', what: 'the IBM logo: 00E0, 6xnn, Annn, 7xnn, Dxyn, 1nnn' },
  { name: '3-corax+', rom: '3-corax+.ch8', picture: 'corax+.png', what: 'every arithmetic, branch and memory opcode' },
  { name: '4-flags', rom: '4-flags.ch8', picture: 'flags.png', what: 'VF after every arithmetic opcode, including VF as an operand' },
  { name: '5-quirks', rom: '5-quirks.ch8', picture: 'quirks.png', poke: '0x1FF=1', frames: 900, what: 'the six COSMAC VIP quirks, with CHIP-8 chosen' },
  { name: '6-keypad Ex9E', rom: '6-keypad.ch8', picture: 'keypad-down.png', poke: '0x1FF=1', presses: ['1@60-400', '6@60-400'], frames: 300, what: 'Ex9E while keys 1 and 6 are held' },
  { name: '6-keypad ExA1', rom: '6-keypad.ch8', picture: 'keypad-up.png', poke: '0x1FF=2', presses: ['1@60-400', '6@60-400'], frames: 300, what: 'ExA1 while keys 1 and 6 are held' },
  { name: '6-keypad Fx0A', rom: '6-keypad.ch8', picture: 'keypad-getkey.png', poke: '0x1FF=3', presses: ['5@60-70'], frames: 300, what: 'Fx0A waits for a key to be pressed and released' },
  { name: '7-beep', rom: '7-beep.ch8', beep: true, presses: ['0xB@60-120'], frames: 240, what: 'the buzzer sounds the whole time B is held and stops when it is released' },
];

/** Tests that can never pass on a CHIP-8 machine, with the reason. */
export const SKIPS = [{ name: '8-scrolling', reason: 'needs SUPER-CHIP or XO-CHIP scrolling instructions; Glass Console runs CHIP-8 (the COSMAC VIP)' }];

execFileSync('cargo', ['build', '--quiet', '--release', '-p', 'glass-console'], { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
const bin = join(root, 'target/release/glass-console');

const results = [];
for (const t of TESTS) {
  const args = ['chip8', join(suite, 'bin', t.rom), '--frames', String(t.frames ?? 300)];
  if (t.poke) args.push('--poke', t.poke);
  for (const p of t.presses ?? []) args.push('--press', p);
  const out = execFileSync(bin, args).toString();
  const lines = out.trimEnd().split('\n');
  const sound = lines.pop().slice(6);
  const status = lines.pop();
  const screen = lines.join('\n') + '\n';
  const error = /error=(.*)$/.exec(status)[1];
  let pass;
  let reason;
  if (error !== 'none') {
    pass = false;
    reason = `the machine stopped: ${error}`;
  } else if (t.beep) {
    // On its own the test beeps SOS: three short beeps, three long, three short.
    const alone = execFileSync(bin, ['chip8', join(suite, 'bin', t.rom), '--frames', '600']).toString().trimEnd().split('\n').pop().slice(6);
    const beeps = [...alone.matchAll(/1+/g)].map((m) => m[0].length).slice(0, 9);
    const [s1, l1, s2] = [beeps.slice(0, 3), beeps.slice(3, 6), beeps.slice(6, 9)];
    const sos = beeps.length === 9 && Math.max(...s1, ...s2) < Math.min(...l1);
    // With B held it sounds the whole time, and stops once B is released.
    const held = sound.slice(70, 120);
    const after = sound.slice(122);
    pass = sos && !held.includes('0') && !after.includes('1');
    reason = pass ? undefined : `beeps ${JSON.stringify(beeps)} (expected SOS); with B held: ${held}; after release: ${after.slice(0, 20)}`;
    t.what = `${t.what}; on its own it beeps SOS (${beeps.join(' ')} frames)`;
  } else {
    const expected = screenFromPng(readFileSync(join(suite, 'pictures', t.picture)));
    const diff = [...screen].filter((c, i) => c !== expected[i]).length;
    pass = diff === 0;
    reason = pass ? undefined : `${diff} pixels differ from pictures/${t.picture}`;
  }
  results.push({ name: t.name, what: t.what, outcome: pass ? 'pass' : 'fail', ...(reason ? { reason } : {}) });
  if (!json) console.log(`${t.name.padEnd(16)} ${pass ? 'pass' : 'FAIL'}  ${reason ?? t.what}`);
}
for (const s of SKIPS) {
  results.push({ name: s.name, outcome: 'skip', reason: s.reason });
  if (!json) console.log(`${s.name.padEnd(16)} skip  ${s.reason}`);
}
const commit = execFileSync('git', ['-C', suite, 'rev-parse', '--short', 'HEAD']).toString().trim();
const passed = results.filter((r) => r.outcome === 'pass').length;
if (json) console.log(JSON.stringify({ commit, passed, total: results.length, results }));
else console.log(`\n${passed} / ${results.length} pass (${SKIPS.length} skipped)`);
