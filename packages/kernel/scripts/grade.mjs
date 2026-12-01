#!/usr/bin/env node
// Grades Glass Kernel's RISC-V machine with the official riscv-tests (the
// submodule in packages/kernel/riscv-tests). Every test in the RV32 suites the
// machine claims (ui, um, ua, mi, si) is assembled with clang for rv32ima and
// linked against the suite's own environments:
// - "p": physical memory, machine mode only (the tests switch to S or U themselves);
// - "v": the same user tests run in user mode under the suite's small kernel,
//   which pages them in on demand through Sv32 page faults.
// Each test reports through its `tohost` word: 1 is a pass, (n << 1) | 1 a
// failure of check number n. Tests listed in SKIP are not run, with the reason.
//   node packages/kernel/scripts/grade.mjs [--json]
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '../../..');
const suite = join(root, 'packages/kernel/riscv-tests');
const out = join(root, 'target/riscv-tests');
const json = process.argv.includes('--json');

if (!existsSync(join(suite, 'env/p/riscv_test.h'))) {
  console.error('The riscv-tests submodule is missing. Run: git submodule update --init --recursive --depth 1 packages/kernel/riscv-tests');
  process.exit(2);
}

/** Tests the suite has but this machine does not claim, with why. */
export const SKIP = {
  'rv32mi-p-pmpaddr': 'physical memory protection is not implemented: every PMP register reads as zero and all memory is open',
};

const CLANG = ['--target=riscv32-unknown-elf', '-march=rv32ima_zicsr_zifencei', '-mabi=ilp32', '-static', '-mcmodel=medany', '-fvisibility=hidden', '-nostdlib', '-mno-relax', '-fuse-ld=lld',
  // tcontrol (the debug trigger control CSR) is newer than some assemblers' CSR names.
  '-Dtcontrol=0x7a5'];

/** The test names of one suite, from its Makefrag (the suite's own list). */
function tests(dir) {
  const frag = readFileSync(join(suite, 'isa', dir, 'Makefrag'), 'utf8');
  const m = new RegExp(`${dir}_sc_tests\\s*=\\s*\\\\?([^]*?)\\n\\s*\\n`).exec(frag);
  return m[1].split(/[\s\\]+/).filter(Boolean);
}

function build(dir, name, env) {
  const target = join(out, `${dir}-${env}-${name}`);
  const src = join(suite, 'isa', dir, `${name}.S`);
  const inc = ['-I' + join(suite, 'env', env), '-I' + join(suite, 'isa/macros/scalar'), '-T' + join(suite, 'env', env, 'link.ld')];
  // The v environment's small kernel is C. With no small-data section, its
  // variables land in .bss after the page-aligned page tables, not in the test's
  // own data page (which the kernel compares with its copy when it pages it out).
  const extra = env === 'v' ? [join(suite, 'env/v/entry.S'), join(suite, 'env/v/vm.c'), join(suite, 'env/v/string.c'), '-O2', '-ffreestanding', '-msmall-data-limit=0', '-I' + join(import.meta.dirname, 'libc-headers'), '-DENTROPY=0x' + (name.length * 2654435761 >>> 0).toString(16)] : [];
  // The v environment's trap handler assembles one `fssr` to recognise floating-point
  // tests on machines without F, so it needs F to assemble; nothing else uses it.
  const march = env === 'v' ? ['-march=rv32imaf_zicsr_zifencei'] : [];
  execFileSync('clang', [...CLANG, ...march, ...inc, src, ...extra, '-o', target], { stdio: ['ignore', 'ignore', 'inherit'] });
  return target;
}

mkdirSync(out, { recursive: true });
execFileSync('cargo', ['build', '--quiet', '--release', '-p', 'glass-kernel'], { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
const bin = join(root, 'target/release/glass-kernel');

const plan = [
  ...['rv32ui', 'rv32um', 'rv32ua'].flatMap((d) => ['p', 'v'].map((e) => [d, e])),
  ['rv32mi', 'p'],
  ['rv32si', 'p'],
];
const results = [];
for (const [dir, env] of plan) {
  for (const name of tests(dir)) {
    const id = `${dir}-${env}-${name}`;
    if (SKIP[id]) {
      results.push({ suite: `${dir}-${env}`, name, outcome: 'skip', reason: SKIP[id] });
      if (!json) console.log(`skip  ${id}  ${SKIP[id]}`);
      continue;
    }
    let status;
    try {
      const elf = build(dir, name, env);
      status = JSON.parse(execFileSync(bin, ['run', elf, '--max', '20000000']).toString()).status;
    } catch (e) {
      const o = e.stdout?.toString();
      status = o ? JSON.parse(o).status : `error: ${e.message.split('\n')[0]}`;
    }
    const pass = status === 'pass';
    results.push({ suite: `${dir}-${env}`, name, outcome: pass ? 'pass' : 'fail', ...(pass ? {} : { reason: status }) });
    if (!json) console.log(`${(pass ? 'pass' : 'FAIL').padEnd(5)} ${id}${pass ? '' : `  ${status}`}`);
  }
}

const count = (o) => results.filter((r) => r.outcome === o).length;
const commit = execFileSync('git', ['-C', suite, 'rev-parse', '--short', 'HEAD']).toString().trim();
if (json) console.log(JSON.stringify({ commit, results }));
else {
  console.log(`\n${count('pass')} passed, ${count('fail')} failed, ${count('skip')} skipped of ${results.length}`);
  process.exit(count('fail') ? 1 : 0);
}
