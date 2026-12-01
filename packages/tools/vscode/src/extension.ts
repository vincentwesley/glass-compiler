// Glass Language Tools for VS Code: a small LSP client, written out by hand
// like the server. It starts the Pane language server (bundled beside this file)
// with the editor's own Node, keeps it told about every open .pane file, and
// turns VS Code's questions (hover, definition, rename…) into LSP requests.

import { spawn, type ChildProcess } from 'node:child_process';
import { join } from 'node:path';
import * as vscode from 'vscode';

/* eslint-disable @typescript-eslint/no-explicit-any -- LSP payloads are JSON */
type Json = any;

interface Pending {
  resolve: (v: Json) => void;
  reject: (e: Error) => void;
}

export class Client {
  private proc: ChildProcess;
  private buf = Buffer.alloc(0);
  private nextId = 1;
  private pending = new Map<number, Pending>();
  onNotification: (method: string, params: Json) => void = () => {};

  constructor(serverPath: string) {
    // ELECTRON_RUN_AS_NODE makes VS Code's executable behave as plain Node.
    this.proc = spawn(process.execPath, [serverPath, '--stdio'], { env: { ...process.env, ELECTRON_RUN_AS_NODE: '1' }, stdio: ['pipe', 'pipe', 'inherit'] });
    this.proc.stdout!.on('data', (c: Buffer) => this.read(c));
    this.proc.on('exit', () => {
      for (const p of this.pending.values()) p.reject(new Error('The Pane language server stopped.'));
      this.pending.clear();
    });
  }

  private read(chunk: Buffer) {
    this.buf = Buffer.concat([this.buf, chunk]);
    for (;;) {
      const head = this.buf.indexOf('\r\n\r\n');
      if (head < 0) return;
      const m = /Content-Length:\s*(\d+)/i.exec(this.buf.subarray(0, head).toString('ascii'));
      const len = m ? Number(m[1]) : 0;
      if (this.buf.length < head + 4 + len) return;
      const msg = JSON.parse(this.buf.subarray(head + 4, head + 4 + len).toString('utf8')) as Json;
      this.buf = this.buf.subarray(head + 4 + len);
      if (msg.id !== undefined && msg.method === undefined) {
        const p = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) p?.reject(new Error(msg.error.message));
        else p?.resolve(msg.result);
      } else if (msg.method) {
        this.onNotification(msg.method, msg.params);
      }
    }
  }

  private write(m: Json) {
    const body = Buffer.from(JSON.stringify({ jsonrpc: '2.0', ...m }), 'utf8');
    this.proc.stdin!.write(`Content-Length: ${body.length}\r\n\r\n`);
    this.proc.stdin!.write(body);
  }

  request<T = Json>(method: string, params: Json): Promise<T> {
    const id = this.nextId++;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.write({ id, method, params });
    });
  }

  notify(method: string, params: Json) {
    this.write({ method, params });
  }

  async stop() {
    try {
      await this.request('shutdown', null);
    } finally {
      this.notify('exit', null);
    }
  }
}

// ---- conversions between LSP and VS Code ----

const pos = (p: vscode.Position) => ({ line: p.line, character: p.character });
const toPos = (p: Json) => new vscode.Position(p.line, p.character);
const toRange = (r: Json) => new vscode.Range(toPos(r.start), toPos(r.end));
const lspRange = (r: vscode.Range) => ({ start: pos(r.start), end: pos(r.end) });
const at = (doc: vscode.TextDocument, p: vscode.Position) => ({ textDocument: { uri: doc.uri.toString() }, position: pos(p) });
const SEVERITY: Record<number, vscode.DiagnosticSeverity> = { 1: vscode.DiagnosticSeverity.Error, 2: vscode.DiagnosticSeverity.Warning, 3: vscode.DiagnosticSeverity.Information, 4: vscode.DiagnosticSeverity.Hint };
const SYMBOL: Record<number, vscode.SymbolKind> = { 12: vscode.SymbolKind.Function, 13: vscode.SymbolKind.Variable };
const COMPLETION: Record<number, vscode.CompletionItemKind> = { 3: vscode.CompletionItemKind.Function, 6: vscode.CompletionItemKind.Variable, 14: vscode.CompletionItemKind.Keyword, 15: vscode.CompletionItemKind.Snippet };
const edits = (list: Json[]) => list.map((e) => vscode.TextEdit.replace(toRange(e.range), e.newText));

let client: Client | null = null;

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  const c = new Client(join(context.extensionPath, 'dist', 'pane-language-server.cjs'));
  client = c;
  const diagnostics = vscode.languages.createDiagnosticCollection('pane');
  context.subscriptions.push(diagnostics);
  c.onNotification = (method, params) => {
    if (method !== 'textDocument/publishDiagnostics') return;
    diagnostics.set(
      vscode.Uri.parse(params.uri),
      params.diagnostics.map((d: Json) => {
        const v = new vscode.Diagnostic(toRange(d.range), d.message, SEVERITY[d.severity] ?? vscode.DiagnosticSeverity.Error);
        v.source = d.source;
        v.code = d.code;
        if (d.tags?.includes(1)) v.tags = [vscode.DiagnosticTag.Unnecessary];
        return v;
      }),
    );
  };
  await c.request('initialize', { processId: process.pid, rootUri: null, clientInfo: { name: 'vscode' }, capabilities: {} });
  c.notify('initialized', {});

  const isPane = (d: vscode.TextDocument) => d.languageId === 'pane';
  const open = (d: vscode.TextDocument) => {
    if (isPane(d)) c.notify('textDocument/didOpen', { textDocument: { uri: d.uri.toString(), languageId: 'pane', version: d.version, text: d.getText() } });
  };
  vscode.workspace.textDocuments.forEach(open);
  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument(open),
    vscode.workspace.onDidChangeTextDocument((e) => {
      if (!isPane(e.document) || !e.contentChanges.length) return;
      c.notify('textDocument/didChange', {
        textDocument: { uri: e.document.uri.toString(), version: e.document.version },
        contentChanges: e.contentChanges.map((ch) => ({ range: lspRange(ch.range), text: ch.text })),
      });
    }),
    vscode.workspace.onDidCloseTextDocument((d) => {
      if (isPane(d)) c.notify('textDocument/didClose', { textDocument: { uri: d.uri.toString() } });
    }),
  );

  const sel: vscode.DocumentSelector = { language: 'pane' };
  const loc = (l: Json) => new vscode.Location(vscode.Uri.parse(l.uri), toRange(l.range));
  context.subscriptions.push(
    vscode.languages.registerHoverProvider(sel, {
      async provideHover(doc, p) {
        const h = await c.request('textDocument/hover', at(doc, p));
        return h ? new vscode.Hover(new vscode.MarkdownString(h.contents.value), h.range ? toRange(h.range) : undefined) : null;
      },
    }),
    vscode.languages.registerDefinitionProvider(sel, {
      async provideDefinition(doc, p) {
        return ((await c.request('textDocument/definition', at(doc, p))) ?? []).map(loc);
      },
    }),
    vscode.languages.registerReferenceProvider(sel, {
      async provideReferences(doc, p, ctx) {
        return ((await c.request('textDocument/references', { ...at(doc, p), context: { includeDeclaration: ctx.includeDeclaration } })) ?? []).map(loc);
      },
    }),
    vscode.languages.registerDocumentHighlightProvider(sel, {
      async provideDocumentHighlights(doc, p) {
        const hs: Json[] = (await c.request('textDocument/documentHighlight', at(doc, p))) ?? [];
        return hs.map((h) => new vscode.DocumentHighlight(toRange(h.range), h.kind === 3 ? vscode.DocumentHighlightKind.Write : vscode.DocumentHighlightKind.Read));
      },
    }),
    vscode.languages.registerRenameProvider(sel, {
      async prepareRename(doc, p) {
        const r = await c.request('textDocument/prepareRename', at(doc, p));
        if (!r) throw new Error('There is no name here to rename.');
        return { range: toRange(r.range), placeholder: r.placeholder };
      },
      async provideRenameEdits(doc, p, newName) {
        const r = await c.request('textDocument/rename', { ...at(doc, p), newName });
        const edit = new vscode.WorkspaceEdit();
        for (const [uri, list] of Object.entries(r.changes ?? {})) edit.set(vscode.Uri.parse(uri), edits(list as Json[]));
        return edit;
      },
    }),
    vscode.languages.registerDocumentSymbolProvider(sel, {
      async provideDocumentSymbols(doc) {
        const conv = (s: Json): vscode.DocumentSymbol => {
          const d = new vscode.DocumentSymbol(s.name, s.detail ?? '', SYMBOL[s.kind] ?? vscode.SymbolKind.Variable, toRange(s.range), toRange(s.selectionRange));
          d.children = (s.children ?? []).map(conv);
          return d;
        };
        return ((await c.request('textDocument/documentSymbol', { textDocument: { uri: doc.uri.toString() } })) ?? []).map(conv);
      },
    }),
    vscode.languages.registerCompletionItemProvider(sel, {
      async provideCompletionItems(doc, p) {
        const items: Json[] = (await c.request('textDocument/completion', at(doc, p))) ?? [];
        return items.map((i) => {
          const item = new vscode.CompletionItem(i.label, COMPLETION[i.kind] ?? vscode.CompletionItemKind.Text);
          item.detail = i.detail;
          if (i.insertText) item.insertText = new vscode.SnippetString(i.insertText);
          if (i.documentation) item.documentation = new vscode.MarkdownString(i.documentation.value);
          return item;
        });
      },
    }),
    vscode.languages.registerSignatureHelpProvider(
      sel,
      {
        async provideSignatureHelp(doc, p) {
          const s = await c.request('textDocument/signatureHelp', at(doc, p));
          if (!s) return null;
          const help = new vscode.SignatureHelp();
          help.signatures = s.signatures.map((sig: Json) => {
            const info = new vscode.SignatureInformation(sig.label);
            info.parameters = sig.parameters.map((x: Json) => new vscode.ParameterInformation(x.label));
            return info;
          });
          help.activeSignature = s.activeSignature;
          help.activeParameter = s.activeParameter;
          return help;
        },
      },
      '(',
      ',',
    ),
    vscode.languages.registerDocumentFormattingEditProvider(sel, {
      async provideDocumentFormattingEdits(doc, options) {
        return edits((await c.request('textDocument/formatting', { textDocument: { uri: doc.uri.toString() }, options: { tabSize: options.tabSize, insertSpaces: options.insertSpaces } })) ?? []);
      },
    }),
    vscode.languages.registerFoldingRangeProvider(sel, {
      async provideFoldingRanges(doc) {
        const fs: Json[] = (await c.request('textDocument/foldingRange', { textDocument: { uri: doc.uri.toString() } })) ?? [];
        return fs.map((f) => new vscode.FoldingRange(f.startLine, f.endLine, f.kind === 'comment' ? vscode.FoldingRangeKind.Comment : undefined));
      },
    }),
  );
}

export async function deactivate(): Promise<void> {
  await client?.stop();
  client = null;
}
