// The VS Code extension, run against the real bundled language server, with a
// stand-in for the VS Code API (fake-vscode.ts) that records what it registers.
import { copyFileSync, existsSync, mkdirSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import * as vscode from './fake-vscode';

const server = new URL('../../generated/vsix/pane-language-server.cjs', import.meta.url).pathname;
const text = '# Adds.\nfn add(a, b) {\n  return a + b;\n}\nprint add(1, 2);\nprint nope;\n';
const doc = {
  uri: vscode.Uri.parse('file:///demo.pane'),
  languageId: 'pane',
  version: 1,
  getText: () => text,
};
let ext: typeof import('../../vscode/src/extension');

beforeAll(async () => {
  if (!existsSync(server)) throw new Error('Run node scripts/build-vsix.mjs first.');
  const dir = mkdtempSync(join(tmpdir(), 'pane-ext-'));
  mkdirSync(join(dir, 'dist'));
  copyFileSync(server, join(dir, 'dist/pane-language-server.cjs'));
  ext = await import('../../vscode/src/extension');
  vscode.workspace.textDocuments.push(doc);
  await ext.activate({ extensionPath: dir, subscriptions: [] } as never);
});

afterAll(async () => {
  await ext.deactivate();
});

const until = async (f: () => boolean) => {
  for (let i = 0; i < 200 && !f(); i++) await new Promise((r) => setTimeout(r, 10));
};
const P = (l: number, c: number) => new vscode.Position(l, c);

describe('the VS Code extension', () => {
  it('registers every provider', () => {
    expect(Object.keys(vscode.registered).sort()).toEqual(['completion', 'definition', 'folding', 'formatting', 'highlight', 'hover', 'references', 'rename', 'signature', 'symbols']);
  });

  it('shows the server\'s diagnostics for an open document', async () => {
    await until(() => vscode.diagnostics.has('file:///demo.pane'));
    const ds = vscode.diagnostics.get('file:///demo.pane')!;
    expect(ds.map((d) => [d.range.start.line, d.severity, d.code])).toEqual([[5, vscode.DiagnosticSeverity.Warning, 'undeclared']]);
  });

  it('answers hover, definition, rename, symbols and completion through LSP', async () => {
    const h = await vscode.registered.hover.provideHover(doc, P(4, 7));
    expect(h.contents.value).toContain('fn add(a, b)');
    const def = await vscode.registered.definition.provideDefinition(doc, P(4, 7));
    expect(def.map((l: vscode.Location) => [l.range.start.line, l.range.start.character])).toEqual([[1, 3]]);
    const edit = await vscode.registered.rename.provideRenameEdits(doc, P(1, 7), 'x');
    expect(edit.entries.get('file:///demo.pane').map((e: vscode.TextEdit) => e.newText)).toEqual(['x', 'x']);
    const syms = await vscode.registered.symbols.provideDocumentSymbols(doc);
    expect(syms.map((s: vscode.DocumentSymbol) => [s.name, s.children.length])).toEqual([['add', 2]]);
    const items = await vscode.registered.completion.provideCompletionItems(doc, P(5, 0));
    expect(items.map((i: vscode.CompletionItem) => i.label)).toContain('add');
  });

  it('sends edits as incremental changes', async () => {
    vscode.fire.change({
      document: { ...doc, version: 2 },
      contentChanges: [{ range: new vscode.Range(P(5, 6), P(5, 10)), text: 'add(3, 4)' }],
    });
    await until(() => vscode.diagnostics.get('file:///demo.pane')!.length === 0);
    expect(vscode.diagnostics.get('file:///demo.pane')).toEqual([]);
  });
});
