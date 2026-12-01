#!/usr/bin/env node
// Downloads the Game Boy test ROMs Glass Console is graded with: the compiled
// collection c-sp/gameboy-test-roms v7.0 (Blargg's tests, the Mooneye test
// suite, dmg-acid2 and more, each under its own licence). It is checked against
// a pinned SHA-256 and unpacked into gb-test-roms/ (git-ignored): the ROMs are
// used at test time only and never shipped (docs/DECISIONS.md S23).
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export const URL = 'https://github.com/c-sp/gameboy-test-roms/releases/download/v7.0/game-boy-test-roms-v7.0.zip';
export const SHA256 = 'b9a9d7a1075aa35a3d07c07c34974048672d8520dca9e07a50178f5860c3832c';
const dir = join(import.meta.dirname, '..', 'gb-test-roms');
const stamp = join(dir, `.${SHA256}`);

if (existsSync(stamp)) {
  console.log(`gb-test-roms: v7.0 already here (${dir})`);
} else {
  const res = await fetch(URL);
  if (!res.ok) throw new Error(`download failed: HTTP ${res.status} for ${URL}`);
  const zip = Buffer.from(await res.arrayBuffer());
  const got = createHash('sha256').update(zip).digest('hex');
  if (got !== SHA256) throw new Error(`checksum mismatch: expected ${SHA256}, got ${got}`);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  const file = join(dir, 'roms.zip');
  writeFileSync(file, zip);
  execFileSync('unzip', ['-q', file, '-d', dir]);
  rmSync(file);
  writeFileSync(stamp, '');
  console.log(`gb-test-roms: v7.0 unpacked into ${dir}`);
}
