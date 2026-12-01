// Just enough of the VS Code API for the extension's tests: it records what the
// extension registers, so a test can call the providers as VS Code would.
/* eslint-disable @typescript-eslint/no-explicit-any */

export class Position {
  constructor(
    readonly line: number,
    readonly character: number,
  ) {}
}
export class Range {
  constructor(
    readonly start: Position,
    readonly end: Position,
  ) {}
}
export class Uri {
  private constructor(private s: string) {}
  static parse(s: string) {
    return new Uri(s);
  }
  toString() {
    return this.s;
  }
}
export class Location {
  constructor(
    readonly uri: Uri,
    readonly range: Range,
  ) {}
}
export enum DiagnosticSeverity {
  Error = 0,
  Warning = 1,
  Information = 2,
  Hint = 3,
}
export enum DiagnosticTag {
  Unnecessary = 1,
}
export class Diagnostic {
  source?: string;
  code?: string;
  tags?: DiagnosticTag[];
  constructor(
    readonly range: Range,
    readonly message: string,
    readonly severity: DiagnosticSeverity,
  ) {}
}
export class MarkdownString {
  constructor(readonly value: string) {}
}
export class Hover {
  constructor(
    readonly contents: MarkdownString,
    readonly range?: Range,
  ) {}
}
export enum DocumentHighlightKind {
  Text = 0,
  Read = 1,
  Write = 2,
}
export class DocumentHighlight {
  constructor(
    readonly range: Range,
    readonly kind: DocumentHighlightKind,
  ) {}
}
export class TextEdit {
  constructor(
    readonly range: Range,
    readonly newText: string,
  ) {}
  static replace(r: Range, t: string) {
    return new TextEdit(r, t);
  }
}
export class WorkspaceEdit {
  entries = new Map<string, TextEdit[]>();
  set(uri: Uri, edits: TextEdit[]) {
    this.entries.set(uri.toString(), edits);
  }
}
export enum SymbolKind {
  Function = 11,
  Variable = 12,
}
export class DocumentSymbol {
  children: DocumentSymbol[] = [];
  constructor(
    readonly name: string,
    readonly detail: string,
    readonly kind: SymbolKind,
    readonly range: Range,
    readonly selectionRange: Range,
  ) {}
}
export enum CompletionItemKind {
  Text = 0,
  Function = 2,
  Variable = 5,
  Keyword = 13,
  Snippet = 14,
}
export class SnippetString {
  constructor(readonly value: string) {}
}
export class CompletionItem {
  detail?: string;
  insertText?: SnippetString;
  documentation?: MarkdownString;
  constructor(
    readonly label: string,
    readonly kind: CompletionItemKind,
  ) {}
}
export class ParameterInformation {
  constructor(readonly label: unknown) {}
}
export class SignatureInformation {
  parameters: ParameterInformation[] = [];
  constructor(readonly label: string) {}
}
export class SignatureHelp {
  signatures: SignatureInformation[] = [];
  activeSignature = 0;
  activeParameter = 0;
}
export enum FoldingRangeKind {
  Comment = 1,
}
export class FoldingRange {
  constructor(
    readonly start: number,
    readonly end: number,
    readonly kind?: FoldingRangeKind,
  ) {}
}

type Listener = (e: any) => void;
const listeners = { open: [] as Listener[], change: [] as Listener[], close: [] as Listener[] };
export const registered: Record<string, any> = {};
export const diagnostics = new Map<string, Diagnostic[]>();

export const workspace = {
  textDocuments: [] as any[],
  onDidOpenTextDocument: (f: Listener) => (listeners.open.push(f), { dispose() {} }),
  onDidChangeTextDocument: (f: Listener) => (listeners.change.push(f), { dispose() {} }),
  onDidCloseTextDocument: (f: Listener) => (listeners.close.push(f), { dispose() {} }),
};
export const fire = { open: (d: any) => listeners.open.forEach((f) => f(d)), change: (e: any) => listeners.change.forEach((f) => f(e)) };

const reg = (name: string) => (_sel: unknown, provider: any) => {
  registered[name] = provider;
  return { dispose() {} };
};
export const languages = {
  createDiagnosticCollection: () => ({
    set: (uri: Uri, ds: Diagnostic[]) => diagnostics.set(uri.toString(), ds),
    dispose() {},
  }),
  registerHoverProvider: reg('hover'),
  registerDefinitionProvider: reg('definition'),
  registerReferenceProvider: reg('references'),
  registerDocumentHighlightProvider: reg('highlight'),
  registerRenameProvider: reg('rename'),
  registerDocumentSymbolProvider: reg('symbols'),
  registerCompletionItemProvider: reg('completion'),
  registerSignatureHelpProvider: reg('signature'),
  registerDocumentFormattingEditProvider: reg('formatting'),
  registerFoldingRangeProvider: reg('folding'),
};
