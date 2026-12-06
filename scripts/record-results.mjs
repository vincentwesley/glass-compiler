#!/usr/bin/env node
// Records a member's test results into packages/<member>/results.json, which the
// hub shows. Never edit results.json by hand: run this instead.
//   node scripts/record-results.mjs compiler          write results.json
//   node scripts/record-results.mjs compiler --check  fail if results.json is stale
//   node scripts/record-results.mjs wasm              the WebAssembly spec testsuite pass counts
//   node scripts/record-results.mjs small-c           c-testsuite on Node and on Glass Wasm (needs the wasm build)
//   node scripts/record-results.mjs console           the CHIP-8 test suite, compared with its reference pictures
//   node scripts/record-results.mjs tools             LSP known-answer sessions
//   node scripts/record-results.mjs kernel            riscv-tests on the RISC-V machine (needs clang)
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [member, flag] = process.argv.slice(2);
const root = resolve(import.meta.dirname, '..');
const pkg = join(root, 'packages', member ?? '');
if (!member) {
  console.error('usage: record-results.mjs <member> [--check]');
  process.exit(2);
}

/** Vitest's JSON report reduced to the numbers the hub shows. */
function vitestSuite(name) {
  const dir = mkdtempSync(join(tmpdir(), 'glass-results-'));
  const out = join(dir, 'vitest.json');
  try {
    execFileSync('npx', ['vitest', 'run', '--reporter=json', `--outputFile=${out}`], { cwd: pkg, stdio: ['ignore', 'ignore', 'inherit'] });
    const r = JSON.parse(readFileSync(out, 'utf8'));
    return { name, passed: r.numPassedTests, failed: r.numFailedTests, skipped: r.numPendingTests + r.numTodoTests, total: r.numTotalTests };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Runs the WebAssembly spec testsuites through the Glass Wasm CLI, interpreted and with the JIT. */
function wasmSpec() {
  const cli = (dir, jit) =>
    JSON.parse(
      execFileSync('cargo', ['run', '--quiet', '--release', '-p', 'glass-wasm', '--', 'spec', join(pkg, dir), '--json', ...(jit ? ['--jit'] : [])], {
        cwd: root,
        stdio: ['ignore', 'pipe', 'inherit'],
        maxBuffer: 64 * 1024 * 1024,
      }).toString(),
    );
  const r = cli('spec/test/core', false);
  // The same testsuite with the JIT (x86-64 Linux), every function compiled before its first call.
  const j = cli('spec/test/core', true);
  // The threads proposal is not part of 3.0: its own repository's test/core/threads.
  const t = cli('threads/test/core/threads', false);
  const tj = cli('threads/test/core/threads', true);
  const rev = (dir) => execFileSync('git', ['-C', join(pkg, dir), 'rev-parse', '--short', 'HEAD']).toString().trim();
  return {
    member: 'wasm',
    testsuite: `WebAssembly/spec tag wg-3.0 (${rev('spec')}), test/core and its subdirectories; WebAssembly/threads (${rev('threads')}), test/core/threads`,
    suites: [
      { name: `Spec testsuite commands, ${r.files.length} .wast files (WebAssembly 3.0)`, passed: r.passed, failed: r.total - r.passed, skipped: 0, total: r.total },
      { name: `The same commands with the JIT (x86-64): ${j.jit.compiled} functions compiled, ${j.jit.not_compiled} left to the interpreter`, passed: j.passed, failed: j.total - j.passed, skipped: 0, total: j.total },
      { name: `Threads testsuite commands, ${t.files.length} .wast files (shared memory, atomics, wait and notify)`, passed: t.passed, failed: t.total - t.passed, skipped: 0, total: t.total },
      { name: 'The threads commands with the JIT (x86-64)', passed: tj.passed, failed: tj.total - tj.passed, skipped: 0, total: tj.total },
    ],
    jit: { compiled: j.jit.compiled, notCompiled: j.jit.not_compiled },
    files: [...r.files, ...t.files],
  };
}

/** Grades Small C with c-testsuite on Node's WebAssembly and on Glass Wasm. */
function smallC() {
  const dir = mkdtempSync(join(tmpdir(), 'glass-results-'));
  const bundle = join(dir, 'run-testsuite.mjs');
  try {
    // The runner is TypeScript; bundle it (with the compiler) for Node.
    execFileSync('npx', ['rolldown', join(pkg, 'scripts/run-testsuite.ts'), '-o', bundle, '--platform', 'node'], { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
    const run = (engine) => JSON.parse(execFileSync('node', [bundle, '--json', `--engine=${engine}`], { cwd: pkg, stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 64 * 1024 * 1024 }).toString());
    const node = run('node');
    const glass = run('glass-wasm');
    const count = (r, o) => r.results.filter((x) => x.outcome === o).length;
    const suite = (name, r) => ({ name, passed: r.passed, failed: r.total - r.passed - count(r, 'skip'), skipped: count(r, 'skip'), total: r.total });
    // Every test that does not pass, with the reason (the page lists them all).
    const notPassing = node.results.filter((x) => x.outcome !== 'pass').map(({ name, outcome, reason }) => ({ name, outcome, reason }));
    const differ = node.results.filter((x, i) => x.outcome !== glass.results[i].outcome).map((x) => x.name);
    return {
      member: 'small-c',
      testsuite: `c-testsuite (${node.commit}), tests/single-exec`,
      suites: [
        suite(`c-testsuite single-exec, run on Node's WebAssembly`, node),
        suite('The same programs run on Glass Wasm', glass),
        vitestSuite('Unit tests: semantics, printf, preprocessor, errors, code shape'),
      ],
      notPassing,
      enginesDisagree: differ,
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Grades Glass Console: the CHIP-8 with Timendus's suite (pictures compared pixel for pixel), the Game Boy and Game Boy Color with Blargg, Mooneye, dmg-acid2 and cgb-acid2. */
function consoleGrade() {
  const r = JSON.parse(execFileSync('node', [join(pkg, 'scripts/grade-chip8.mjs'), '--json'], { cwd: root, stdio: ['ignore', 'pipe', 'inherit'] }).toString());
  const count = (o) => r.results.filter((x) => x.outcome === o).length;
  const gb = JSON.parse(execFileSync('node', [join(pkg, 'scripts/grade-gb.mjs'), '--json'], { cwd: root, stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1 << 24 }).toString());
  const gambatte = JSON.parse(execFileSync('node', [join(pkg, 'scripts/grade-gambatte.mjs'), '--json'], { cwd: root, stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1 << 24 }).toString());
  const machine = (cgb) => {
    const rs = gb.results.filter((x) => x.suite.startsWith('cgb-') === cgb);
    const passed = rs.filter((x) => x.outcome === 'pass').length;
    return { passed, failed: rs.length - passed, skipped: 0, total: rs.length };
  };
  return {
    member: 'console',
    testsuite: `Timendus's CHIP-8 test suite (${r.commit}), bin/`,
    suites: [
      { name: 'CHIP-8 test suite ROMs, final screen equal to the reference picture', passed: count('pass'), failed: count('fail'), skipped: count('skip'), total: r.results.length },
      { name: "Game Boy: Blargg's, Mooneye's (DMG) and dmg-acid2 test ROMs", ...machine(false) },
      { name: "Game Boy Color: Blargg's, Mooneye's (CGB) and cgb-acid2 test ROMs", ...machine(true) },
      { name: "Game Boy: Gambatte's hardware tests", passed: gambatte.dmg.passed, failed: gambatte.dmg.total - gambatte.dmg.passed, skipped: 0, total: gambatte.dmg.total },
      { name: "Game Boy Color: Gambatte's hardware tests", passed: gambatte.cgb.passed, failed: gambatte.cgb.total - gambatte.cgb.passed, skipped: 0, total: gambatte.cgb.total },
      vitestSuite('Unit tests: the machine built for the browser, the disassemblers'),
    ],
    tests: r.results,
    gameboy: { testsuite: gb.commit, notForDmg: gb.notForDmg, notForCgb: gb.notForCgb, results: gb.results, gambatte },
  };
}

/**
 * Glass OS, booted headless from the committed kernel and disk image: systest's
 * known answers for every system call, and every Pane and C example run as
 * WebAssembly (Glass Wasm compiled for RISC-V), checked against its own page.
 */
function glassOs() {
  const os = join(pkg, 'public/os');
  const programs = JSON.parse(readFileSync(join(os, 'programs.json'), 'utf8'));
  const commands = ['systest', ...programs.map((p) => p.id)];
  const out = execFileSync(join(root, 'target/release/glass-kernel'), ['os', join(os, 'kernel.elf'), join(os, 'disk.img'), ...commands], { cwd: root, stdio: ['ignore', 'pipe', 'ignore'] }).toString();
  // The console, cut at each prompt: "command\noutput".
  const runs = out.split(/(?<=^|\n)\$ /).slice(1).map((r) => ({ cmd: r.slice(0, r.indexOf('\n')), out: r.slice(r.indexOf('\n') + 1) }));
  const ran = (cmd) => runs.find((r) => r.cmd === cmd)?.out ?? '';
  const systest = ran('systest').split('\n').filter((l) => /^(ok {2}|FAIL) /.test(l)).map((l) => ({ name: l.slice(5).replace(/ \(got .*\)$/, ''), outcome: l.startsWith('ok') ? 'pass' : 'fail' }));
  const examples = programs.map((p) => {
    const got = ran(p.id).replace(/^\n/, '');
    return { name: `${p.id} (${p.lang === 'pane' ? 'Pane' : 'C'})`, outcome: got === p.expected ? 'pass' : 'fail' };
  });
  return { systest, examples };
}

/** Grades Glass Kernel's RISC-V machine with riscv-tests, and Glass OS with its known answers. */
function kernelGrade() {
  const r = JSON.parse(execFileSync('node', [join(pkg, 'scripts/grade.mjs'), '--json'], { cwd: root, stdio: ['ignore', 'pipe', 'inherit'] }).toString());
  const count = (o) => r.results.filter((x) => x.outcome === o).length;
  const os = glassOs();
  const suite = (name, list) => ({ name, passed: list.filter((x) => x.outcome === 'pass').length, failed: list.filter((x) => x.outcome === 'fail').length, skipped: 0, total: list.length });
  return {
    member: 'kernel',
    testsuite: `riscv-tests (${r.commit}), the RV32 ui, um, ua, mi and si suites`,
    suites: [
      { name: 'riscv-tests: RV32IMA, machine and supervisor modes, user tests under Sv32 paging', passed: count('pass'), failed: count('fail'), skipped: count('skip'), total: r.results.length },
      suite('Glass OS: known answers for every system call (systest)', os.systest),
      suite('Glass OS: the Pane and C examples, run as WebAssembly on Glass OS, print what their own pages do', os.examples),
      vitestSuite('Unit tests: the machine built for the browser, its demo programs and Glass OS'),
    ],
    results: r.results,
    os,
  };
}

/** Grades Glass Language Tools' LSP server with its known-answer sessions over stdio. */
function toolsGrade() {
  execFileSync('node', [join(pkg, 'scripts/build-vsix.mjs')], { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
  execFileSync('node', [join(pkg, 'scripts/build-server.mjs')], { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
  let out;
  try {
    out = execFileSync('node', [join(pkg, 'scripts/grade.mjs'), '--json'], { cwd: root, stdio: ['ignore', 'pipe', 'inherit'] }).toString();
  } catch (e) {
    out = e.stdout.toString(); // failures are recorded, not thrown
  }
  const r = JSON.parse(out);
  const passed = r.results.filter((x) => x.outcome === 'pass').length;
  return {
    member: 'tools',
    testsuite: 'LSP known-answer sessions (packages/tools/tests/lsp)',
    suites: [
      { name: 'LSP sessions over stdio: every message and the exit code equal the known answer', passed, failed: r.results.length - passed, skipped: 0, total: r.results.length },
      vitestSuite('Unit tests: the resilient parser, names, formatter, the sessions in memory, and the VS Code extension against the server'),
    ],
    results: r.results,
  };
}

const RECORDERS = {
  tools: toolsGrade,
  kernel: kernelGrade,
  console: consoleGrade,
  'small-c': smallC,
  compiler: () => ({ member: 'compiler', suites: [vitestSuite('Unit tests: lexer, parser, compiler, VM and UI logic')] }),
  wasm: wasmSpec,
};

const record = RECORDERS[member];
if (!record) {
  console.error(`No results recorder for "${member}". Known: ${Object.keys(RECORDERS).join(', ')}`);
  process.exit(2);
}
const next = JSON.stringify(record(), null, 2) + '\n';
const file = join(pkg, 'results.json');
if (flag === '--check') {
  let current = '';
  try {
    current = readFileSync(file, 'utf8');
  } catch {
    // missing counts as stale
  }
  if (current !== next) {
    console.error(`${file} is stale. Run: node scripts/record-results.mjs ${member}`);
    process.exit(1);
  }
  console.log(`${member}: results.json is current`);
} else {
  writeFileSync(file, next);
  console.log(`${member}: wrote ${file}`);
}
