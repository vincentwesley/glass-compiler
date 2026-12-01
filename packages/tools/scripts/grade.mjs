#!/usr/bin/env node
// Grades Glass Language Tools' LSP server: every case in tests/lsp/cases.mjs is
// sent to the bundled server (generated/pane-language-server.cjs) over stdio,
// framed as editors frame it, and everything the server sends back must equal
// the case's known answer in tests/lsp/expected.json.
//   node packages/tools/scripts/grade.mjs [--json] [--record]
// --record rewrites expected.json from the server's answers (then review the diff).
import { spawn } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { isDeepStrictEqual } from 'node:util';
import { join, resolve } from 'node:path';
import { CASES, messages } from '../tests/lsp/cases.mjs';

const pkg = resolve(import.meta.dirname, '..');
const server = join(pkg, 'generated/pane-language-server.cjs');
const expectedPath = join(pkg, 'tests/lsp/expected.json');
const json = process.argv.includes('--json');
const record = process.argv.includes('--record');

/** Runs one session: sends every message, then shutdown and exit; returns what came back. */
function session(msgs) {
  return new Promise((resolveP, reject) => {
    const p = spawn(process.execPath, [server, '--stdio'], { stdio: ['pipe', 'pipe', 'inherit'] });
    let buf = Buffer.alloc(0);
    const got = [];
    p.stdout.on('data', (c) => {
      buf = Buffer.concat([buf, c]);
      for (;;) {
        const h = buf.indexOf('\r\n\r\n');
        if (h < 0) break;
        const len = Number(/Content-Length: (\d+)/.exec(buf.subarray(0, h).toString())[1]);
        if (buf.length < h + 4 + len) break;
        got.push(JSON.parse(buf.subarray(h + 4, h + 4 + len).toString('utf8')));
        buf = buf.subarray(h + 4 + len);
      }
    });
    p.on('error', reject);
    p.on('exit', (code) => resolveP({ got, code }));
    const send = (m) => {
      const body = Buffer.from(JSON.stringify(m), 'utf8');
      p.stdin.write(`Content-Length: ${body.length}\r\n\r\n`);
      p.stdin.write(body);
    };
    for (const m of msgs) send(m);
    // Every session ends properly: the server must exit with 0 after shutdown and exit.
    send({ jsonrpc: '2.0', id: 9999, method: 'shutdown', params: null });
    send({ jsonrpc: '2.0', method: 'exit' });
  });
}

const expected = record ? {} : JSON.parse(readFileSync(expectedPath, 'utf8'));
const results = [];
for (const c of CASES) {
  const { got, code } = await session(messages(c));
  // The closing shutdown and exit are part of the answer: the exit code is 0
  // only if the server was shut down properly first (the LSP rule).
  const answers = [...got, { exitCode: code }];
  if (record) expected[c.name] = answers;
  const pass = isDeepStrictEqual(answers, expected[c.name]);
  results.push({ suite: 'lsp', name: c.name, about: c.about, outcome: pass ? 'pass' : 'fail', ...(pass ? {} : { reason: 'a different answer' }) });
  if (!json) console.log(`${pass ? 'pass' : 'FAIL'}  ${c.name.padEnd(22)} ${c.about}`);
}
if (record) writeFileSync(expectedPath, JSON.stringify(expected, null, 1) + '\n');
const passed = results.filter((r) => r.outcome === 'pass').length;
if (json) console.log(JSON.stringify({ results }));
else console.log(`\n${passed} / ${results.length} LSP sessions give their known answers`);
process.exit(passed === results.length ? 0 : 1);
