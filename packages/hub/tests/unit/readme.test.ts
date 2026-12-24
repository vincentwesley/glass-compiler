import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test } from 'vitest';

// CI re-runs every suite and compares it with packages/<member>/results.json. This ties the READMEs to those files,
// so a count on GitHub can't drift from what CI measured.
const root = resolve(import.meta.dirname, '../../../..');
const read = (file: string) => readFileSync(resolve(root, file), 'utf8').replace(/\s+/g, ' ');
const row = (name: string) => {
  const line = readFileSync(resolve(root, 'README.md'), 'utf8').split('\n').find((l) => l.startsWith('|') && l.includes(`[${name}](`));
  if (!line) throw new Error(`README.md has no table row for ${name}`);
  return line;
};
const n = (v: number) => v.toLocaleString('en-US');

function suite(member: string, start: string) {
  const { suites } = JSON.parse(readFileSync(resolve(root, `packages/${member}/results.json`), 'utf8')) as {
    suites: { name: string; passed: number; failed: number }[];
  };
  const s = suites.find((x) => x.name.startsWith(start));
  if (!s) throw new Error(`${member}/results.json has no suite starting "${start}"`);
  return { passed: n(s.passed), graded: n(s.passed + s.failed) }; // skipped cases aren't graded
}

test.each([
  ['Glass Compiler', 'compiler', 'Unit tests'],
  ['Glass Wasm', 'wasm', 'Spec testsuite commands'],
  ['Glass Wasm', 'wasm', 'Threads testsuite commands'],
  ['Small C', 'small-c', "c-testsuite single-exec, run on Node's"],
  ['Glass Console', 'console', 'CHIP-8 test suite'],
  ['Glass Console', 'console', "Game Boy: Blargg's"],
  ['Glass Console', 'console', "Game Boy Color: Blargg's"],
  ['Glass Kernel', 'kernel', 'riscv-tests'],
  ['Glass Kernel', 'kernel', 'Glass OS: known answers'],
  ['Glass Language Tools', 'tools', 'LSP sessions'],
])('README table, %s: the count is what CI measured (%s, %s)', (name, member, start) => {
  const { passed, graded } = suite(member, start);
  expect(row(name)).toContain(`${passed} / ${graded}`);
});

test.each([
  ['README.md', 'wasm', 'Spec testsuite commands'],
  ['README.md', 'small-c', 'The same programs run on Glass Wasm'],
  ['README.md', 'console', "Game Boy: Blargg's"],
  ['README.md', 'console', "Game Boy Color: Blargg's"],
  ['packages/wasm/README.md', 'wasm', 'The same commands with the JIT'],
  ['packages/small-c/README.md', 'small-c', "c-testsuite single-exec, run on Node's"],
  ['packages/console/README.md', 'console', "Game Boy Color: Blargg's"],
  ['packages/console/README.md', 'console', "Game Boy: Gambatte's"],
  ['packages/console/README.md', 'console', "Game Boy Color: Gambatte's"],
  ['packages/kernel/README.md', 'kernel', 'riscv-tests'],
])('%s: the count in the text is what CI measured (%s, %s)', (file, member, start) => {
  const { passed, graded } = suite(member, start);
  expect(read(file).replaceAll('*', '')).toContain(`${passed} of ${graded}`);
});

test('packages/tools/README.md: the count in the text is what CI measured', () => {
  const { passed, graded } = suite('tools', 'LSP sessions');
  expect(read('packages/tools/README.md')).toContain(`${passed} / ${graded} pass`);
});
