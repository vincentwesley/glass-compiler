// Writes the WebAssembly programs Glass OS's disk carries: the Pane examples
// compiled by Glass Compiler and the C examples compiled by Small C (the same
// examples their own pages open with), each beside its source.
//   bundled and run by scripts/build-os.mjs: node os-files.mjs <out-dir>
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { EXAMPLES as PANE } from '../../compiler/src/examples';
import { lex, parse } from '../../compiler/src/lang';
import { compileToWasm } from '../../compiler/src/lang/wasm';
import { EXAMPLES as C } from '../../small-c/src/examples';
import { compile } from '../../small-c/src/lang/compile';

const [out, listPath] = process.argv.slice(2);
if (!out || !listPath) throw new Error('usage: os-files <out-dir> <programs.json>');
mkdirSync(out, { recursive: true });
const names: string[] = [];
/** For the page's "follow this program" view and the machine's known-answer tests. */
const list: { id: string; lang: 'pane' | 'c'; title: string; blurb: string; expected: string }[] = [];
for (const ex of PANE) {
  const { program } = parse(lex(ex.source).tokens);
  const wasm = compileToWasm(program, ex.source);
  writeFileSync(join(out, `${ex.id}.wasm`), wasm.bytes);
  writeFileSync(join(out, `${ex.id}.pane`), ex.source);
  names.push(ex.id);
  list.push({ id: ex.id, lang: 'pane', title: ex.title, blurb: ex.blurb, expected: ex.expected.map((l) => l + '\n').join('') });
}
for (const ex of C) {
  const b = compile(ex.source, `${ex.id}.c`);
  if (!b.wasm) throw new Error(`${ex.id}.c: ${b.diagnostics.map((d) => d.message).join('; ')}`);
  writeFileSync(join(out, `${ex.id}.wasm`), b.wasm.bytes);
  writeFileSync(join(out, `${ex.id}.c`), ex.source);
  names.push(ex.id);
  list.push({ id: ex.id, lang: 'c', title: ex.title, blurb: ex.blurb, expected: ex.expected });
}
writeFileSync(listPath, JSON.stringify(list, null, 1) + '\n');
console.log(names.join(' '));
