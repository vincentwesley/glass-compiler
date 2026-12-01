#!/usr/bin/env node
// Builds Glass OS: the kernel and user programs (C, with clang for rv32ima),
// the `wasm` runner (Glass Wasm's VM in Rust, for riscv32im), and the
// WebAssembly examples (with Glass Compiler and Small C), then packs the
// programs into a disk image with the machine's mkfs. The kernel and the disk
// image land in public/os/ and are committed, so building the page needs none
// of these tools; the build is reproducible, and CI checks that it is.
//   node packages/kernel/scripts/build-os.mjs
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readdirSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '../../..');
const pkg = join(root, 'packages/kernel');
const os = join(pkg, 'os');
const tmp = join(root, 'target/os');
const pub = join(pkg, 'public/os');
const files = join(tmp, 'files');
rmSync(files, { recursive: true, force: true });
mkdirSync(files, { recursive: true });
mkdirSync(pub, { recursive: true });

const run = (cmd, args, opts = {}) => execFileSync(cmd, args, { cwd: root, stdio: ['ignore', 'pipe', 'inherit'], ...opts });

const CFLAGS = [
  '--target=riscv32-unknown-elf', '-march=rv32ima_zicsr_zifencei', '-mabi=ilp32', '-mcmodel=medany', '-O2',
  '-ffreestanding', '-fno-builtin', '-nostdlib', '-fno-pic', '-static', '-msmall-data-limit=0', '-mno-relax',
  '-fuse-ld=lld', '-Wall', '-Wextra', '-Wno-unused-parameter', '-Werror',
  // Reproducible: no build IDs, and no absolute paths.
  '-Wl,--build-id=none', '-ffile-prefix-map=' + root + '/=',
];

// The kernel.
const k = join(os, 'kernel');
const ksrc = readdirSync(k).filter((f) => f.endsWith('.c') || f.endsWith('.S')).sort().map((f) => join(k, f));
run('clang', [...CFLAGS, '-T', join(k, 'kernel.ld'), ...ksrc, '-o', join(pub, 'kernel.elf')]);
console.log('built public/os/kernel.elf');

// The C user programs, each linked with the user library.
const u = join(os, 'user');
const progs = readdirSync(u).filter((f) => f.endsWith('.c') && f !== 'ulib.c').sort();
for (const f of progs) {
  run('clang', [...CFLAGS, '-T', join(u, 'user.ld'), join(u, 'start.S'), join(u, 'ulib.c'), join(u, f), '-o', join(files, f.slice(0, -2))]);
}
console.log(`built ${progs.length} programs`);

// wasm: Glass Wasm's VM for the machine.
// RUSTFLAGS reaches every crate (glass-wasm too), so no absolute path from this
// machine ends up in the binary's panic messages: the build is the same anywhere.
const home = process.env.HOME ?? '/root';
const rustflags = [`-Clink-arg=-T${join(u, 'user.ld')}`, '-Clink-arg=--build-id=none', `--remap-path-prefix=${root}=.`, `--remap-path-prefix=${home}=~`].join(' ');
run('cargo', ['build', '--quiet', '--release', '--target', 'riscv32im-unknown-none-elf', '-p', 'glass-os-wasm', '--config', 'profile.release.strip=true', '--target-dir', join(root, 'target/os-wasm')], {
  env: { ...process.env, RUSTFLAGS: rustflags },
});
copyFileSync(join(root, 'target/os-wasm/riscv32im-unknown-none-elf/release/wasm'), join(files, 'wasm'));
console.log('built wasm (Glass Wasm for RISC-V)');

// The WebAssembly examples, from the compilers' own example lists.
const bundle = join(root, 'node_modules/.cache/os-files.mjs');
run(join(root, 'node_modules/.bin/rolldown'), [join(pkg, 'scripts/os-files.ts'), '-o', bundle, '--platform', 'node'], { stdio: 'ignore' });
console.log('compiled ' + run('node', [bundle, files, join(pub, 'programs.json')]).toString().trim());

// The README the shell's `cat README` shows.
copyFileSync(join(os, 'README'), join(files, 'README'));

// The disk.
run('cargo', ['build', '--quiet', '--release', '-p', 'glass-kernel']);
const names = readdirSync(files).sort();
run(join(root, 'target/release/glass-kernel'), ['mkfs', join(pub, 'disk.img'), ...names.map((n) => join(files, n))]);
console.log(`packed ${names.length} files into public/os/disk.img`);
