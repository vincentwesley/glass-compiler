// Glass Language Tools' LSP server: the Language Server Protocol 3.17, written
// out by hand over JSON-RPC 2.0, with no libraries. It answers from the
// language service (../service); this file only translates between LSP's
// line-and-character positions and the service's offsets, and keeps the open
// documents. The same server runs over stdio for editors (stdio.ts) and over
// an in-memory channel in the web playground, which shows every message.

import { Document, type Diagnostic, type Outline, type Span } from '../service';

/* eslint-disable @typescript-eslint/no-explicit-any -- JSON-RPC payloads are untyped JSON */
export interface Message {
  jsonrpc: '2.0';
  id?: number | string | null;
  method?: string;
  params?: any;
  result?: any;
  error?: { code: number; message: string; data?: unknown };
}

export interface Position {
  line: number;
  character: number;
}
export interface Range {
  start: Position;
  end: Position;
}

/** JSON-RPC and LSP error codes. */
export const ErrorCodes = { ParseError: -32700, InvalidRequest: -32600, MethodNotFound: -32601, InvalidParams: -32602, InternalError: -32603, ServerNotInitialized: -32002, RequestFailed: -32803 } as const;

export const SERVER_INFO = { name: 'pane-language-server', version: '1.0.0' };

/** Lines of a text, for converting LSP positions (UTF-16 characters) and offsets. */
export class LineIndex {
  private starts: number[] = [0];
  constructor(readonly text: string) {
    for (let i = 0; i < text.length; i++) if (text[i] === '\n') this.starts.push(i + 1);
  }
  offsetAt(p: Position): number {
    const line = Math.max(0, Math.min(p.line, this.starts.length - 1));
    const start = this.starts[line]!;
    const end = line + 1 < this.starts.length ? this.starts[line + 1]! - 1 : this.text.length;
    return Math.min(start + Math.max(0, p.character), end);
  }
  positionAt(offset: number): Position {
    const o = Math.max(0, Math.min(offset, this.text.length));
    let lo = 0;
    let hi = this.starts.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (this.starts[mid]! <= o) lo = mid;
      else hi = mid - 1;
    }
    return { line: lo, character: o - this.starts[lo]! };
  }
  range(s: Span): Range {
    return { start: this.positionAt(s.start), end: this.positionAt(s.end) };
  }
}

interface Open {
  uri: string;
  version: number;
  doc: Document;
  lines: LineIndex;
}

const SEVERITY = { error: 1, warning: 2, hint: 4 } as const;
const SYMBOL_KIND = { function: 12, global: 13, parameter: 13, local: 13 } as const;
const COMPLETION_KIND = { keyword: 14, function: 3, variable: 6, snippet: 15 } as const;

class RequestError extends Error {
  constructor(
    readonly code: number,
    message: string,
  ) {
    super(message);
  }
}

export class PaneLanguageServer {
  private docs = new Map<string, Open>();
  private state: 'new' | 'running' | 'shutdown' = 'new';
  /** Set when "exit" arrives: 0 after a shutdown request, 1 without (the LSP rule). */
  exitCode: number | null = null;

  constructor(private send: (m: Message) => void) {}

  capabilities() {
    return {
      positionEncoding: 'utf-16',
      textDocumentSync: { openClose: true, change: 2 },
      hoverProvider: true,
      definitionProvider: true,
      referencesProvider: true,
      documentHighlightProvider: true,
      renameProvider: { prepareProvider: true },
      documentSymbolProvider: true,
      completionProvider: { triggerCharacters: [] },
      signatureHelpProvider: { triggerCharacters: ['(', ','] },
      documentFormattingProvider: true,
      foldingRangeProvider: true,
    };
  }

  handle(m: Message): void {
    const isRequest = m.id !== undefined && m.method !== undefined;
    if (!m.method) return; // a response to us: the server sends no requests
    try {
      const result = this.dispatch(m.method, m.params ?? {}, isRequest);
      if (isRequest) this.send({ jsonrpc: '2.0', id: m.id!, result: result === undefined ? null : result });
    } catch (e) {
      if (!isRequest) return;
      const err = e instanceof RequestError ? { code: e.code, message: e.message } : { code: ErrorCodes.InternalError, message: (e as Error).message };
      this.send({ jsonrpc: '2.0', id: m.id!, error: err });
    }
  }

  private open(uri: string): Open {
    const d = this.docs.get(uri);
    if (!d) throw new RequestError(ErrorCodes.InvalidParams, `The document ${uri} is not open.`);
    return d;
  }

  private at(params: any): { d: Open; offset: number } {
    const d = this.open(params?.textDocument?.uri);
    if (!params.position || typeof params.position.line !== 'number') throw new RequestError(ErrorCodes.InvalidParams, 'A position is needed.');
    return { d, offset: d.lines.offsetAt(params.position) };
  }

  private update(uri: string, version: number, text: string) {
    const o: Open = { uri, version, doc: new Document(text), lines: new LineIndex(text) };
    this.docs.set(uri, o);
    this.publish(o);
  }

  private publish(o: Open) {
    const diagnostics = o.doc.diagnostics().map((x: Diagnostic) => ({
      range: o.lines.range(x.span),
      severity: SEVERITY[x.severity],
      source: 'pane',
      code: x.code,
      message: x.message,
      ...(x.unused ? { tags: [1] } : {}),
    }));
    this.send({ jsonrpc: '2.0', method: 'textDocument/publishDiagnostics', params: { uri: o.uri, version: o.version, diagnostics } });
  }

  private dispatch(method: string, p: any, isRequest: boolean): unknown {
    if (method === 'exit') {
      this.exitCode = this.state === 'shutdown' ? 0 : 1;
      return undefined;
    }
    if (this.state === 'new') {
      if (method === 'initialize') {
        this.state = 'running';
        return { capabilities: this.capabilities(), serverInfo: SERVER_INFO };
      }
      if (isRequest) throw new RequestError(ErrorCodes.ServerNotInitialized, 'The server has not been initialized.');
      return undefined;
    }
    if (this.state === 'shutdown') {
      if (isRequest) throw new RequestError(ErrorCodes.InvalidRequest, 'The server is shutting down.');
      return undefined;
    }
    switch (method) {
      case 'initialize':
        throw new RequestError(ErrorCodes.InvalidRequest, 'The server is already initialized.');
      case 'initialized':
      case '$/cancelRequest':
      case '$/setTrace':
      case 'workspace/didChangeConfiguration':
        return undefined;
      case 'shutdown':
        this.state = 'shutdown';
        return null;
      case 'textDocument/didOpen':
        this.update(p.textDocument.uri, p.textDocument.version ?? 0, String(p.textDocument.text ?? ''));
        return undefined;
      case 'textDocument/didChange': {
        const o = this.docs.get(p.textDocument?.uri);
        if (!o) return undefined;
        let text = o.doc.text;
        for (const c of p.contentChanges ?? []) {
          if (!c.range) text = String(c.text);
          else {
            const li = new LineIndex(text);
            text = text.slice(0, li.offsetAt(c.range.start)) + String(c.text) + text.slice(li.offsetAt(c.range.end));
          }
        }
        this.update(o.uri, p.textDocument.version ?? o.version + 1, text);
        return undefined;
      }
      case 'textDocument/didClose':
        if (this.docs.delete(p.textDocument?.uri)) this.send({ jsonrpc: '2.0', method: 'textDocument/publishDiagnostics', params: { uri: p.textDocument.uri, diagnostics: [] } });
        return undefined;
      case 'textDocument/hover': {
        const { d, offset } = this.at(p);
        const h = d.doc.hover(offset);
        return h ? { contents: { kind: 'markdown', value: h.markdown }, range: d.lines.range(h.span) } : null;
      }
      case 'textDocument/definition': {
        const { d, offset } = this.at(p);
        const spans = d.doc.definition(offset);
        return spans.length ? spans.map((s) => ({ uri: d.uri, range: d.lines.range(s) })) : null;
      }
      case 'textDocument/references': {
        const { d, offset } = this.at(p);
        const spans = d.doc.references(offset, !!p.context?.includeDeclaration);
        return spans.map((s) => ({ uri: d.uri, range: d.lines.range(s) }));
      }
      case 'textDocument/documentHighlight': {
        const { d, offset } = this.at(p);
        return d.doc.highlights(offset).map((h) => ({ range: d.lines.range(h.span), kind: h.write ? 3 : 2 }));
      }
      case 'textDocument/prepareRename': {
        const { d, offset } = this.at(p);
        const r = d.doc.prepareRename(offset);
        return r ? { range: d.lines.range(r.span), placeholder: r.placeholder } : null;
      }
      case 'textDocument/rename': {
        const { d, offset } = this.at(p);
        const r = d.doc.rename(offset, String(p.newName ?? ''));
        if ('error' in r) throw new RequestError(ErrorCodes.RequestFailed, r.error);
        return { changes: { [d.uri]: r.edits.map((e) => ({ range: d.lines.range(e.span), newText: e.text })) } };
      }
      case 'textDocument/documentSymbol': {
        const d = this.open(p.textDocument?.uri);
        const conv = (o: Outline): unknown => ({ name: o.name, detail: o.detail, kind: SYMBOL_KIND[o.kind], range: d.lines.range(o.span), selectionRange: d.lines.range(o.nameSpan), children: o.children.map(conv) });
        return d.doc.outline().map(conv);
      }
      case 'textDocument/completion': {
        const { d, offset } = this.at(p);
        return d.doc.completions(offset).map((c) => ({
          label: c.label,
          kind: COMPLETION_KIND[c.kind],
          detail: c.detail,
          ...(c.insert ? { insertText: c.insert, insertTextFormat: 2 } : {}),
          ...(c.doc ? { documentation: { kind: 'markdown', value: c.doc } } : {}),
        }));
      }
      case 'textDocument/signatureHelp': {
        const { d, offset } = this.at(p);
        const s = d.doc.signatureHelp(offset);
        return s ? { signatures: [{ label: s.label, parameters: s.params.map((x) => ({ label: x.span })) }], activeSignature: 0, activeParameter: s.active } : null;
      }
      case 'textDocument/formatting': {
        const d = this.open(p.textDocument?.uri);
        const f = d.doc.formatted();
        return f === null ? [] : [{ range: d.lines.range({ start: 0, end: d.doc.text.length }), newText: f }];
      }
      case 'textDocument/foldingRange': {
        const d = this.open(p.textDocument?.uri);
        return d.doc
          .folds()
          .map((f) => ({ startLine: d.lines.positionAt(f.start).line, endLine: d.lines.positionAt(f.end).line - (f.comment ? 0 : 1), ...(f.comment ? { kind: 'comment' } : {}) }))
          .filter((f) => f.endLine > f.startLine);
      }
      default:
        if (isRequest) throw new RequestError(ErrorCodes.MethodNotFound, `Unknown method ${method}.`);
        return undefined;
    }
  }
}
