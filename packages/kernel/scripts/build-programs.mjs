#!/usr/bin/env node
// Assembles the demo programs (programs/*.S, each linked with print.S) into
// public/programs/*.elf with clang, for the page, and copies the sources beside
// them so the page can link to them. The ELF files are committed, so building
// the page does not need clang.
//   node packages/kernel/scripts/build-programs.mjs
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';

const pkg = resolve(import.meta.dirname, '..');
const src = join(pkg, 'programs');
const out = join(pkg, 'public/programs');
mkdirSync(out, { recursive: true });
for (const f of readdirSync(src).filter((f) => f.endsWith('.S') && f !== 'print.S')) {
  const elf = join(out, f.replace(/\.S$/, '.elf'));
  execFileSync('clang', [
    '--target=riscv32-unknown-elf', '-march=rv32ima_zicsr', '-mabi=ilp32', '-nostdlib', '-static', '-mno-relax', '-fuse-ld=lld',
    // Reproducible: no build IDs, and paths relative to the package.
    '-Wl,--build-id=none', '-ffile-prefix-map=' + pkg + '/=',
    '-T', join(src, 'link.ld'), join(src, f), join(src, 'print.S'), '-o', elf,
  ], { cwd: pkg, stdio: 'inherit' });
  console.log(`built ${elf}`);
}
for (const f of readdirSync(src).filter((f) => f.endsWith('.S') || f.endsWith('.ld'))) copyFileSync(join(src, f), join(out, f));
