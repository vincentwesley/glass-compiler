// The LSP known-answer cases (tests/lsp), through the server in memory: the
// transport the playground uses. scripts/grade.mjs runs the same cases over stdio.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { PaneLanguageServer, type Message } from '../../src/lsp/server';
import { CASES, messages } from '../lsp/cases.mjs';

const expected = JSON.parse(readFileSync(new URL('../lsp/expected.json', import.meta.url), 'utf8')) as Record<string, unknown[]>;

describe('LSP known answers, in memory', () => {
  for (const c of CASES) {
    it(`${c.name}: ${c.about}`, () => {
      const got: unknown[] = [];
      const server = new PaneLanguageServer((m: Message) => got.push(m));
      for (const m of [...messages(c), { jsonrpc: '2.0', id: 9999, method: 'shutdown', params: null }, { jsonrpc: '2.0', method: 'exit' }] as unknown as Message[]) server.handle(m);
      got.push({ exitCode: server.exitCode });
      expect(got).toEqual(expected[c.name]);
    });
  }
});
