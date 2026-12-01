// Glass Language Tools' language service: everything an editor asks about a
// Pane program, answered from the resilient parse (syntax.ts) and the names
// (resolve.ts). Offsets are UTF-16 code units into the text, as in JavaScript
// strings and LSP positions; the LSP server converts them to lines.

import { KEYWORDS } from '../../../compiler/src/lang/token';
import { format } from './format';
import { resolve, visibleAt, type Problem, type Resolved, type Sym } from './resolve';
import { childrenOf, parse, type Expr, type FnDecl, type Parsed, type Span, type Stmt } from './syntax';

export { format } from './format';
export type { Problem, Resolved, Sym } from './resolve';
export type { Parsed, Span } from './syntax';

export interface Diagnostic {
  span: Span;
  severity: 'error' | 'warning' | 'hint';
  message: string;
  code: string;
  unused?: boolean;
}

export interface Outline {
  name: string;
  kind: 'function' | 'global' | 'parameter' | 'local';
  detail: string;
  span: Span;
  nameSpan: Span;
  children: Outline[];
}

export interface Completion {
  label: string;
  kind: 'keyword' | 'function' | 'variable' | 'snippet';
  detail: string;
  /** For snippets: the text inserted, with ${1} placeholders. */
  insert?: string;
  /** Markdown, for keywords. */
  doc?: string;
}

export interface Signature {
  label: string;
  params: { label: string; span: [number, number] }[];
  active: number;
}

/** What each keyword does, for hover. */
export const KEYWORD_DOCS: Record<string, string> = {
  let: 'Declares a variable with a starting value: `let name = value;`. At the top level it makes a global; inside a block, a local that lasts to the end of the block.',
  fn: 'Declares a function at the top level: `fn name(a, b) { ... }`. Pane has no closures, so functions cannot be nested.',
  return: 'Leaves the function, with a value (`return x;`) or with nil (`return;`).',
  if: 'Runs a block when the condition is true: `if x > 1 { ... } else { ... }`. Only false and nil count as false.',
  else: 'The block an `if` runs when its condition is false. `else if` chains another test.',
  while: 'Runs a block again and again while the condition is true.',
  print: 'Prints a value on its own line: `print value;`.',
  true: 'The boolean true.',
  false: 'The boolean false.',
  nil: 'The absence of a value. Functions that do not return one return nil.',
  and: 'True when both sides are; if the left side is false, the right side is not run.',
  or: 'True when either side is; if the left side is true, the right side is not run.',
  not: 'Negates a condition. (Pane writes `not x`, not `!x`.)',
};

export class Document {
  readonly parsed: Parsed;
  readonly names: Resolved;

  constructor(readonly text: string) {
    this.parsed = parse(text);
    this.names = resolve(this.parsed);
  }

  diagnostics(): Diagnostic[] {
    const syntax: Diagnostic[] = this.parsed.errors.map((e) => ({ span: e.span, severity: 'error', message: e.message, code: e.source === 'lexer' ? 'lexer' : 'syntax' }));
    const names: Diagnostic[] = this.names.problems.map((p: Problem) => ({ span: p.span, severity: p.severity, message: p.message, code: p.code, ...(p.unused ? { unused: true } : {}) }));
    return [...syntax, ...names].sort((a, b) => a.span.start - b.span.start);
  }

  /** The name occurrence at an offset (touching either end counts). */
  refAt(offset: number) {
    return this.names.refs.find((r) => r.name.span.start <= offset && offset <= r.name.span.end) ?? null;
  }

  symbolAt(offset: number): Sym | null {
    return this.refAt(offset)?.sym ?? null;
  }

  private lineOf(offset: number): number {
    let n = 1;
    for (let i = 0; i < offset && i < this.text.length; i++) if (this.text[i] === '\n') n++;
    return n;
  }

  /** The comment lines directly above a declaration, as its documentation. */
  private docComment(at: number): string {
    const lines = this.text.slice(0, at).split('\n');
    lines.pop(); // the declaration's own line
    const out: string[] = [];
    while (lines.length && /^\s*#/.test(lines[lines.length - 1]!)) out.unshift(lines.pop()!.replace(/^\s*#\s?/, ''));
    return out.join('\n');
  }

  signatureOf(sym: Sym): string {
    if (sym.kind === 'function') {
      const f = sym.declNode as FnDecl;
      return `fn ${sym.name}(${f.params.map((p) => p.text).join(', ')})`;
    }
    if (sym.kind === 'parameter') return `${sym.name} (a parameter of ${sym.fn?.name?.text ?? 'a function'})`;
    const s = sym.declNode;
    if (s.type === 'Let') {
      const init = this.text.slice(s.init.span.start, s.init.span.end);
      return `let ${sym.name} = ${init.length > 40 || init.includes('\n') ? '…' : init};`;
    }
    return sym.name;
  }

  /** Markdown for the name or keyword at an offset, with the span it describes. */
  hover(offset: number): { span: Span; markdown: string } | null {
    const ref = this.refAt(offset);
    if (ref) {
      const sym = ref.sym;
      if (!sym) return { span: ref.name.span, markdown: `\`${ref.name.text}\`: nothing declares this name.` };
      const where = (s: Span) => `line ${this.lineOf(s.start)}`;
      const what =
        sym.kind === 'function'
          ? `A function, declared at ${where(sym.decls[0]!)}.`
          : sym.kind === 'global'
            ? `A global, declared at ${sym.decls.map(where).join(', ')}.`
            : sym.kind === 'parameter'
              ? `A parameter of \`${sym.fn?.name?.text ?? '?'}\`.`
              : `A local${sym.fn ? ` in \`${sym.fn.name?.text ?? '?'}\`` : ''}, declared at ${where(sym.decls[0]!)}; it lasts to the end of its block.`;
      const reads = sym.refs.filter((r) => r.role === 'read').length;
      const writes = sym.refs.filter((r) => r.role === 'write').length;
      const doc = sym.kind === 'function' || sym.kind === 'global' ? this.docComment(sym.declNode.span.start) : '';
      const md = ['```pane', this.signatureOf(sym), '```', what + ` Read ${reads} time${reads === 1 ? '' : 's'}, assigned ${writes}.`];
      if (doc) md.push('', doc);
      return { span: ref.name.span, markdown: md.join('\n') };
    }
    const tok = this.parsed.tokens.find((t) => t.span.start <= offset && offset < t.span.end && Object.hasOwn(KEYWORDS, t.lexeme));
    if (tok) return { span: tok.span, markdown: `**${tok.lexeme}**: ${KEYWORD_DOCS[tok.lexeme]}` };
    return null;
  }

  definition(offset: number): Span[] {
    return this.symbolAt(offset)?.decls ?? [];
  }

  references(offset: number, includeDeclaration: boolean): Span[] {
    const sym = this.symbolAt(offset);
    if (!sym) return [];
    return sym.refs.filter((r) => includeDeclaration || r.role !== 'decl').map((r) => r.name.span).sort((a, b) => a.start - b.start);
  }

  highlights(offset: number): { span: Span; write: boolean }[] {
    const sym = this.symbolAt(offset);
    return sym ? sym.refs.map((r) => ({ span: r.name.span, write: r.role !== 'read' })).sort((a, b) => a.span.start - b.span.start) : [];
  }

  prepareRename(offset: number): { span: Span; placeholder: string } | null {
    const ref = this.refAt(offset);
    return ref?.sym ? { span: ref.name.span, placeholder: ref.name.text } : null;
  }

  /**
   * Renames the symbol at an offset. The new program is parsed and resolved
   * again, and the rename is refused if any name would then mean something
   * else (it would capture, or be captured by, another declaration).
   */
  rename(offset: number, newName: string): { edits: { span: Span; text: string }[] } | { error: string } {
    const sym = this.symbolAt(offset);
    if (!sym) return { error: 'There is no name here to rename.' };
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(newName)) return { error: `"${newName}" is not a Pane name: letters, digits and _, not starting with a digit.` };
    if (Object.hasOwn(KEYWORDS, newName)) return { error: `"${newName}" is a keyword.` };
    if (newName === sym.name) return { edits: [] };
    const edits = sym.refs.map((r) => ({ span: r.name.span, text: newName })).sort((a, b) => a.span.start - b.span.start);
    const delta = newName.length - sym.name.length;
    let text = '';
    let from = 0;
    for (const e of edits) {
      text += this.text.slice(from, e.span.start) + newName;
      from = e.span.end;
    }
    text += this.text.slice(from);
    // Where each old offset lands in the new text.
    const moved = (o: number) => o + delta * edits.filter((e) => e.span.end <= o).length;
    const after = new Document(text);
    const binding = (d: Document, offsetOf: (o: number) => number) =>
      new Map(this.names.refs.map((r) => [r.name.span.start, d.symbolAt(offsetOf(r.name.span.start))]));
    const before = binding(this, (o) => o);
    const now = binding(after, moved);
    // Same partition of references into symbols, before and after.
    const key = (m: Map<number, Sym | null>) => {
      const groups = new Map<Sym | null, number[]>();
      for (const [o, s] of m) groups.set(s, [...(groups.get(s) ?? []), o]);
      return [...groups.entries()].map(([s, os]) => (s ? 'S' : 'U') + os.join(',')).sort().join('|');
    };
    if (key(before) !== key(now) || after.names.refs.length !== this.names.refs.length) {
      return { error: `Renaming "${sym.name}" to "${newName}" would change what another name refers to.` };
    }
    return { edits };
  }

  outline(): Outline[] {
    const out: Outline[] = [];
    const locals = (f: FnDecl): Outline[] =>
      this.names.symbols
        .filter((s) => s.fn === f && (s.kind === 'parameter' || s.kind === 'local'))
        .map((s) => ({ name: s.name, kind: s.kind as 'parameter' | 'local', detail: s.kind === 'parameter' ? 'parameter' : this.signatureOf(s), span: s.kind === 'local' ? s.declNode.span : s.decls[0]!, nameSpan: s.decls[0]!, children: [] }));
    for (const s of this.parsed.program.body) {
      if (s.type === 'Fn' && s.name) {
        out.push({ name: s.name.text, kind: 'function', detail: `(${s.params.map((p) => p.text).join(', ')})`, span: s.span, nameSpan: s.name.span, children: locals(s) });
      } else if (s.type === 'Let' && s.name) {
        out.push({ name: s.name.text, kind: 'global', detail: this.signatureOf(this.names.globals.get(s.name.text)!), span: s.span, nameSpan: s.name.span, children: [] });
      }
    }
    return out;
  }

  /** True inside a string or a comment, where nothing should be completed. */
  private inTextOrComment(offset: number): boolean {
    if (this.parsed.tokens.some((t) => t.kind === 'STRING' && t.span.start < offset && offset < t.span.end)) return true;
    const lineStart = this.text.lastIndexOf('\n', offset - 1) + 1;
    const before = this.text.slice(lineStart, offset);
    let inString = false;
    for (const c of before) {
      if (c === '"') inString = !inString;
      else if (c === '#' && !inString) return true;
    }
    return inString;
  }

  completions(offset: number): Completion[] {
    if (this.inTextOrComment(offset)) return [];
    const inFn = this.parsed.program.body.some((s) => s.type === 'Fn' && s.body.span.start < offset && offset <= s.body.span.end);
    const out: Completion[] = visibleAt(this.names, offset).map((s) => ({ label: s.name, kind: s.kind === 'function' ? ('function' as const) : ('variable' as const), detail: this.signatureOf(s) }));
    for (const k of Object.keys(KEYWORDS)) {
      if (k === 'return' && !inFn) continue;
      out.push({ label: k, kind: 'keyword', detail: 'keyword', doc: KEYWORD_DOCS[k]! });
    }
    out.push(
      { label: 'fn', kind: 'snippet', detail: 'a function', insert: 'fn ${1:name}(${2}) {\n  ${0}\n}' },
      { label: 'while', kind: 'snippet', detail: 'a loop', insert: 'while ${1:condition} {\n  ${0}\n}' },
      { label: 'if', kind: 'snippet', detail: 'an if / else', insert: 'if ${1:condition} {\n  ${2}\n} else {\n  ${0}\n}' },
    );
    return out;
  }

  /** The call around an offset, its function's parameters, and which one the cursor is on. */
  signatureHelp(offset: number): Signature | null {
    let best: Extract<Expr, { type: 'Call' }> | null = null;
    const visit = (n: Expr | Stmt) => {
      if (n.type === 'Call') {
        const end = n.close ? n.close.start : n.span.end;
        if (n.open.end <= offset && offset <= end && (!best || n.open.start > best.open.start)) best = n;
      }
      for (const c of childrenOf(n)) visit(c);
    };
    for (const s of this.parsed.program.body) visit(s);
    const call = best as Extract<Expr, { type: 'Call' }> | null;
    if (!call || call.callee.type !== 'Variable') return null;
    const sym = this.symbolAt(call.callee.name.span.start);
    if (!sym || sym.kind !== 'function') return null;
    const params = (sym.declNode as FnDecl).params.map((p) => p.text);
    const label = `${sym.name}(${params.join(', ')})`;
    let at = sym.name.length + 1;
    const spans = params.map((p) => {
      const span: [number, number] = [at, at + p.length];
      at += p.length + 2;
      return { label: p, span };
    });
    // Commas at this call's own level before the cursor.
    let active = 0;
    let level = 0;
    for (const t of this.parsed.tokens) {
      if (t.span.start < call.open.end) continue;
      if (t.span.start >= offset) break;
      if (t.kind === 'LPAREN') level++;
      else if (t.kind === 'RPAREN') level--;
      else if (t.kind === 'COMMA' && level === 0) active++;
    }
    return { label, params: spans, active: Math.min(active, Math.max(0, params.length - 1)) };
  }

  /** The whole document formatted, or null when it can't be (lexer errors) or is already. */
  formatted(): string | null {
    if (this.parsed.errors.length) return null;
    const f = format(this.text);
    return f === null || f === this.text ? null : f;
  }

  /** Blocks spanning lines, and runs of comment lines. */
  folds(): { start: number; end: number; comment: boolean }[] {
    const out: { start: number; end: number; comment: boolean }[] = [];
    const visit = (n: Expr | Stmt) => {
      if (n.type === 'Block' && n.closed) out.push({ start: n.span.start, end: n.span.end, comment: false });
      for (const c of childrenOf(n)) visit(c);
    };
    for (const s of this.parsed.program.body) visit(s);
    let run: { start: number; end: number } | null = null;
    let at = 0;
    for (const l of this.text.split('\n')) {
      if (/^\s*#/.test(l)) {
        if (run) run.end = at + l.length;
        else run = { start: at, end: at + l.length };
      } else {
        if (run && this.text.slice(run.start, run.end).includes('\n')) out.push({ ...run, comment: true });
        run = null;
      }
      at += l.length + 1;
    }
    if (run && this.text.slice(run.start, run.end).includes('\n')) out.push({ ...run, comment: true });
    return out;
  }
}
