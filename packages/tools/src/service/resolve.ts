// Names in a Pane program: what each one refers to, by the compiler's rules
// (packages/compiler/src/lang/compiler.ts).
// - Top-level `let` and `fn` make globals. Pane looks globals up when the line
//   runs, so code anywhere may name a global declared anywhere at the top level.
// - Everything else is a local: from its `let` to the end of its block. A
//   function's parameters and its body's top-level `let`s share one scope.
// - Functions only at the top level; `return` only in a function; no name
//   declared twice in one block.
// The resolver also warns about what will fail when the program runs, quoting
// the VM's own messages: names nothing declares, a global used before the line
// that declares it has run, and calls with the wrong number of arguments.

import { childrenOf, type Block, type Expr, type FnDecl, type Name, type Parsed, type Program, type Span, type Stmt } from './syntax';

export type SymbolKind = 'global' | 'function' | 'local' | 'parameter';

export interface Sym {
  id: number;
  name: string;
  kind: SymbolKind;
  /** The name's span at each declaration (globals may be declared more than once). */
  decls: Span[];
  /** The `let` or `fn` statement (or the function, for a parameter) of the first declaration. */
  declNode: Stmt;
  /** The function it belongs to, for locals and parameters. */
  fn: FnDecl | null;
  refs: Ref[];
}

export interface Ref {
  name: Name;
  sym: Sym | null;
  /** A declaration, an assignment, or a read. */
  role: 'decl' | 'write' | 'read';
}

export type Severity = 'error' | 'warning' | 'hint';

export interface Problem {
  message: string;
  span: Span;
  severity: Severity;
  /** Unused names are drawn faded by editors. */
  unused?: boolean;
  code: string;
}

/** A scope: where its names can be seen. */
export interface Scope {
  span: Span;
  parent: Scope | null;
  /** Each name with the offset it can be seen from. */
  names: { sym: Sym; from: number }[];
  fn: FnDecl | null;
}

export interface Resolved {
  symbols: Sym[];
  refs: Ref[];
  scopes: Scope[];
  globals: Map<string, Sym>;
  problems: Problem[];
}

export function resolve(parsed: Parsed): Resolved {
  const program: Program = parsed.program;
  const symbols: Sym[] = [];
  const refs: Ref[] = [];
  const problems: Problem[] = [];
  const globals = new Map<string, Sym>();
  const root: Scope = { span: program.span, parent: null, names: [], fn: null };
  const scopes: Scope[] = [root];

  const newSym = (name: Name, kind: SymbolKind, declNode: Stmt, fn: FnDecl | null): Sym => {
    const sym: Sym = { id: symbols.length, name: name.text, kind, decls: [name.span], declNode, fn, refs: [] };
    symbols.push(sym);
    return sym;
  };
  const addRef = (name: Name, sym: Sym | null, role: Ref['role']) => {
    const r: Ref = { name, sym, role };
    refs.push(r);
    sym?.refs.push(r);
  };

  // Globals first: every top-level `let` and `fn`, in order.
  for (const s of program.body) {
    if ((s.type === 'Let' || s.type === 'Fn') && s.name) {
      const g = globals.get(s.name.text);
      if (g) {
        g.decls.push(s.name.span);
        if (s.type === 'Let') g.kind = 'global';
      } else {
        const sym = newSym(s.name, s.type === 'Fn' ? 'function' : 'global', s, null);
        globals.set(s.name.text, sym);
        root.names.push({ sym, from: 0 });
      }
    }
  }
  /** Where each global's first declaration ends: top-level code before it runs before the global exists. */
  const declaredAt = new Map<Sym, number>();
  for (const s of program.body) {
    if ((s.type === 'Let' || s.type === 'Fn') && s.name) {
      const g = globals.get(s.name.text)!;
      if (!declaredAt.has(g)) declaredAt.set(g, s.span.end);
    }
  }

  // Lexical scopes, innermost last.
  let scope = root;
  /** True while resolving top-level code (not inside any function body). */
  let topLevelCode = true;
  let inFn: FnDecl | null = null;

  const lookup = (name: string): Sym | null => {
    for (let s: Scope | null = scope; s && s !== root; s = s.parent) {
      for (let i = s.names.length - 1; i >= 0; i--) if (s.names[i]!.sym.name === name) return s.names[i]!.sym;
    }
    return globals.get(name) ?? null;
  };

  const push = (span: Span, fn: FnDecl | null): Scope => {
    const s: Scope = { span, parent: scope, names: [], fn };
    scopes.push(s);
    scope = s;
    return s;
  };

  function use(name: Name, role: 'read' | 'write') {
    const sym = lookup(name.text);
    addRef(name, sym, role);
    if (!sym) {
      problems.push({
        severity: 'warning',
        code: 'undeclared',
        span: name.span,
        message:
          role === 'read'
            ? `Nothing declares "${name.text}". When this line runs, Pane will stop with: "${name.text}" has not been defined. Declare it first with "let ${name.text} = ...;".`
            : `Nothing declares "${name.text}". When this line runs, Pane will stop with: Can't assign to "${name.text}": it has not been declared. Use "let ${name.text} = ...;" first.`,
      });
    } else if (topLevelCode && (sym.kind === 'global' || sym.kind === 'function') && name.span.start < (declaredAt.get(sym) ?? 0) && !isOwnDecl(sym, name)) {
      problems.push({
        severity: 'warning',
        code: 'before-declared',
        span: name.span,
        message: `"${name.text}" is used here before the line that declares it has run, so Pane will stop with: "${name.text}" has not been defined.`,
      });
    }
  }
  const isOwnDecl = (sym: Sym, name: Name) => sym.decls.some((d) => d.start === name.span.start);

  function expr(e: Expr) {
    switch (e.type) {
      case 'Variable':
        use(e.name, 'read');
        return;
      case 'Assign':
        expr(e.value);
        use(e.name, 'write');
        return;
      case 'Call': {
        for (const c of childrenOf(e)) expr(c as Expr);
        calls.push(e);
        return;
      }
      default:
        for (const c of childrenOf(e)) expr(c as Expr);
    }
  }

  /** Calls, checked once every name is resolved (a later assignment makes a function unknowable). */
  const calls: Extract<Expr, { type: 'Call' }>[] = [];
  function checkArity(e: Extract<Expr, { type: 'Call' }>) {
    const callee = e.callee;
    if (callee.type !== 'Variable') return;
    const sym = refs.find((r) => r.name === callee.name)?.sym;
    if (!sym || sym.kind !== 'function' || sym.decls.length !== 1) return;
    const fn = sym.declNode as FnDecl;
    if (sym.refs.some((r) => r.role === 'write')) return; // reassigned somewhere: can't know
    if (e.args.length !== fn.params.length) {
      problems.push({
        severity: 'warning',
        code: 'arity',
        span: e.span,
        message: `${sym.name}() takes ${fn.params.length} argument${fn.params.length === 1 ? '' : 's'} (${fn.params.map((p) => p.text).join(', ') || 'none'}), but this call gives ${e.args.length}. Pane will stop with: ${sym.name}() expects ${fn.params.length} argument${fn.params.length === 1 ? '' : 's'} but got ${e.args.length}.`,
      });
    }
  }

  function declareLocal(name: Name, kind: 'local' | 'parameter', node: Stmt, from: number) {
    if (scope.names.some((n) => n.sym.name === name.text)) {
      problems.push({
        severity: 'error',
        code: 'duplicate',
        span: name.span,
        message: `"${name.text}" is already declared in this block. Use "${name.text} = ..." to change it.`,
      });
    }
    const sym = newSym(name, kind, node, inFn);
    scope.names.push({ sym, from });
    addRef(name, sym, 'decl');
  }

  function blockBody(b: Block) {
    for (const s of b.body) stmt(s);
  }

  function stmt(s: Stmt) {
    switch (s.type) {
      case 'Let':
        expr(s.init);
        if (!s.name) return;
        if (scope === root) addRef(s.name, globals.get(s.name.text)!, 'decl');
        else declareLocal(s.name, 'local', s, s.span.end);
        return;
      case 'Fn':
        fn(s);
        return;
      case 'Block': {
        const outer = scope;
        push(s.span, inFn);
        blockBody(s);
        scope = outer;
        return;
      }
      case 'Return':
        if (!inFn) problems.push({ severity: 'error', code: 'return-outside', span: s.span, message: '"return" can only be used inside a function.' });
        if (s.value) expr(s.value);
        return;
      default:
        for (const c of childrenOf(s)) {
          if (c.type === 'Block' || c.type === 'If') stmt(c as Stmt);
          else expr(c as Expr);
        }
    }
  }

  function fn(f: FnDecl) {
    if (scope !== root || inFn) {
      problems.push({ severity: 'error', code: 'nested-fn', span: f.name?.span ?? f.span, message: 'Functions can only be declared at the top level of the program (Pane has no closures).' });
    } else if (f.name) {
      addRef(f.name, globals.get(f.name.text)!, 'decl');
    }
    const outer = scope;
    const outerFn = inFn;
    const outerTop = topLevelCode;
    inFn = f;
    topLevelCode = false;
    push(f.body.span.end > f.body.span.start ? { start: (f.params[0]?.span ?? f.body.span).start, end: f.body.span.end } : f.span, f);
    for (const p of f.params) declareLocal(p, 'parameter', f, p.span.start);
    blockBody(f.body); // the body shares the parameters' scope
    scope = outer;
    inFn = outerFn;
    topLevelCode = outerTop;
  }

  for (const s of program.body) stmt(s);
  for (const c of calls) checkArity(c);

  // Locals and parameters nobody reads.
  for (const sym of symbols) {
    if ((sym.kind === 'local' || sym.kind === 'parameter') && !sym.name.startsWith('_') && !sym.refs.some((r) => r.role === 'read')) {
      problems.push({ severity: 'hint', code: 'unused', unused: true, span: sym.decls[0]!, message: `"${sym.name}" is never read.` });
    }
  }
  return { symbols, refs, scopes, globals, problems };
}

/** The names visible at an offset, innermost first (for completion). */
export function visibleAt(r: Resolved, offset: number): Sym[] {
  const inside = r.scopes.filter((s) => s.parent && s.span.start <= offset && offset <= s.span.end).sort((a, b) => b.span.start - a.span.start);
  const out: Sym[] = [];
  const seen = new Set<string>();
  for (const s of inside) {
    for (let i = s.names.length - 1; i >= 0; i--) {
      const n = s.names[i]!;
      if (n.from <= offset && !seen.has(n.sym.name)) {
        seen.add(n.sym.name);
        out.push(n.sym);
      }
    }
  }
  for (const g of r.globals.values()) if (!seen.has(g.name)) out.push(g);
  return out;
}
