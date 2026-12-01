// A Pane parser that never gives up, for editors. It reads the same tokens as
// Glass Compiler's parser (the same lexer) and accepts the same programs, but
// on a mistake it keeps what it has: a `let` with no value is still a `let` of
// its name, a call with a missing ")" is still a call, a statement with no ";"
// is still a statement. Missing pieces become `Missing` nodes; tokens it cannot
// use become `Bad` statements. Every name keeps its own span, for
// go-to-definition and rename. The approach is matklad's "resilient LL
// parsing": recover at the nearest token that can start or end something.

import { lex } from '../../../compiler/src/lang/lexer';
import type { Span, Token, TokenKind } from '../../../compiler/src/lang/token';

export type { Span, Token };

export interface Name {
  text: string;
  span: Span;
}

interface Base {
  span: Span;
}

export type BinaryOp = '+' | '-' | '*' | '/' | '%' | '==' | '!=' | '<' | '<=' | '>' | '>=';

export type Expr =
  | (Base & { type: 'Literal'; value: number | string | boolean | null })
  | (Base & { type: 'Variable'; name: Name })
  | (Base & { type: 'Assign'; name: Name; value: Expr })
  | (Base & { type: 'Unary'; op: '-' | 'not'; operand: Expr })
  | (Base & { type: 'Binary'; op: BinaryOp; left: Expr; right: Expr })
  | (Base & { type: 'Logical'; op: 'and' | 'or'; left: Expr; right: Expr })
  | (Base & { type: 'Call'; callee: Expr; args: Expr[]; open: Span; close: Span | null })
  | (Base & { type: 'Group'; expr: Expr })
  /** Something should be here and is not (a zero-width span where it would go). */
  | (Base & { type: 'Missing' });

export interface Block extends Base {
  type: 'Block';
  body: Stmt[];
  /** False when the closing "}" is missing. */
  closed: boolean;
}

export interface FnDecl extends Base {
  type: 'Fn';
  name: Name | null;
  params: Name[];
  body: Block;
}

export interface If extends Base {
  type: 'If';
  cond: Expr;
  then: Block;
  otherwise: Block | If | null;
}

export type Stmt =
  | (Base & { type: 'Let'; name: Name | null; init: Expr })
  | (Base & { type: 'Print'; expr: Expr })
  | (Base & { type: 'ExprStmt'; expr: Expr })
  | Block
  | If
  | (Base & { type: 'While'; cond: Expr; body: Block })
  | FnDecl
  | (Base & { type: 'Return'; value: Expr | null })
  /** Tokens that could not start a statement, skipped. */
  | (Base & { type: 'Bad' });

export interface Program extends Base {
  type: 'Program';
  body: Stmt[];
}

export interface SyntaxError {
  message: string;
  span: Span;
  source: 'lexer' | 'parser';
}

export interface Parsed {
  source: string;
  tokens: Token[];
  program: Program;
  errors: SyntaxError[];
}

const INFIX: Partial<Record<TokenKind, { left: number; right: number; op: BinaryOp | 'and' | 'or' | '=' }>> = {
  EQ: { left: 2, right: 1, op: '=' },
  OR: { left: 3, right: 4, op: 'or' },
  AND: { left: 5, right: 6, op: 'and' },
  EQ_EQ: { left: 7, right: 8, op: '==' },
  BANG_EQ: { left: 7, right: 8, op: '!=' },
  LT: { left: 9, right: 10, op: '<' },
  LT_EQ: { left: 9, right: 10, op: '<=' },
  GT: { left: 9, right: 10, op: '>' },
  GT_EQ: { left: 9, right: 10, op: '>=' },
  PLUS: { left: 11, right: 12, op: '+' },
  MINUS: { left: 11, right: 12, op: '-' },
  STAR: { left: 13, right: 14, op: '*' },
  SLASH: { left: 13, right: 14, op: '/' },
  PERCENT: { left: 13, right: 14, op: '%' },
};
const NOT_RIGHT = 7;
const NEG_RIGHT = 15;
const CALL_LEFT = 17;
const MAX_DEPTH = 200;

/** Tokens a statement can start with (anything else is skipped). */
const STMT_START = new Set<TokenKind>(['LET', 'FN', 'RETURN', 'IF', 'WHILE', 'PRINT', 'LBRACE', 'NUMBER', 'STRING', 'IDENT', 'TRUE', 'FALSE', 'NIL', 'MINUS', 'NOT', 'LPAREN']);
const EXPR_START = new Set<TokenKind>(['NUMBER', 'STRING', 'IDENT', 'TRUE', 'FALSE', 'NIL', 'MINUS', 'NOT', 'LPAREN']);

const DESCRIBE: Partial<Record<TokenKind, string>> = {
  SEMI: '";"',
  LPAREN: '"("',
  RPAREN: '")"',
  LBRACE: '"{"',
  RBRACE: '"}"',
  EQ: '"="',
  IDENT: 'a name',
};

export function parse(source: string): Parsed {
  const lexed = lex(source);
  const tokens = lexed.tokens;
  const errors: SyntaxError[] = lexed.errors.map((e) => ({ message: e.message, span: e.span, source: 'lexer' as const }));
  let pos = 0;
  let depth = 0;
  /** The token position of the last error, so one mistake is reported once. */
  let lastErrorAt = -1;

  const peek = (): Token => tokens[pos]!;
  const prev = (): Token => tokens[Math.max(0, pos - 1)]!;
  const at = (k: TokenKind) => peek().kind === k;
  const advance = (): Token => {
    const t = peek();
    if (t.kind !== 'EOF') pos++;
    return t;
  };
  const describe = (t: Token) => (t.kind === 'EOF' ? 'the end of the program' : `"${t.lexeme}"`);
  const join = (a: Span, b: Span): Span => ({ start: a.start, end: Math.max(a.end, b.end) });
  /** Just after the previous token: where a missing ";" or ")" belongs. */
  const gap = (): Span => {
    const e = pos > 0 ? prev().span.end : 0;
    return { start: e, end: e };
  };

  const error = (message: string, span: Span) => {
    if (lastErrorAt === pos) return;
    lastErrorAt = pos;
    errors.push({ message, span, source: 'parser' });
  };

  /** The expected token, or null (with an error) if it is not there. Nothing is consumed then. */
  const expect = (k: TokenKind, context: string, atGap = false): Token | null => {
    if (at(k)) return advance();
    const t = peek();
    error(`Expected ${DESCRIBE[k] ?? k} ${context}, but found ${describe(t)}.`, atGap ? gap() : t.span);
    return null;
  };

  const missing = (): Expr => {
    const s = peek().span.start;
    return { type: 'Missing', span: { start: s, end: s } };
  };

  // ---------- expressions ----------

  function expression(minBp = 0): Expr {
    if (depth >= MAX_DEPTH) {
      error('This part of the program is nested too deeply.', peek().span);
      return missing();
    }
    depth++;
    try {
      let lhs = prefix();
      for (;;) {
        const t = peek();
        if (t.kind === 'LPAREN') {
          if (CALL_LEFT < minBp) break;
          lhs = call(lhs);
          continue;
        }
        const info = INFIX[t.kind];
        if (!info || info.left < minBp) break;
        advance();
        const rhs = expression(info.right);
        if (info.op === '=') {
          if (lhs.type === 'Variable') lhs = { type: 'Assign', name: lhs.name, value: rhs, span: join(lhs.span, rhs.span) };
          else {
            errors.push({ message: 'Only a variable name can go on the left of "=".', span: lhs.span, source: 'parser' });
            lhs = rhs;
          }
        } else if (info.op === 'and' || info.op === 'or') {
          lhs = { type: 'Logical', op: info.op, left: lhs, right: rhs, span: join(lhs.span, rhs.span) };
        } else {
          lhs = { type: 'Binary', op: info.op, left: lhs, right: rhs, span: join(lhs.span, rhs.span) };
        }
      }
      return lhs;
    } finally {
      depth--;
    }
  }

  function prefix(): Expr {
    const t = peek();
    switch (t.kind) {
      case 'NUMBER':
      case 'STRING':
        advance();
        return { type: 'Literal', value: t.value!, span: t.span };
      case 'TRUE':
      case 'FALSE':
        advance();
        return { type: 'Literal', value: t.kind === 'TRUE', span: t.span };
      case 'NIL':
        advance();
        return { type: 'Literal', value: null, span: t.span };
      case 'IDENT':
        advance();
        return { type: 'Variable', name: { text: t.lexeme, span: t.span }, span: t.span };
      case 'MINUS':
      case 'NOT': {
        advance();
        const operand = expression(t.kind === 'MINUS' ? NEG_RIGHT : NOT_RIGHT);
        return { type: 'Unary', op: t.kind === 'MINUS' ? '-' : 'not', operand, span: join(t.span, operand.span) };
      }
      case 'LPAREN': {
        advance();
        const inner = expression(0);
        const close = expect('RPAREN', 'to close the bracket', true);
        return { type: 'Group', expr: inner, span: join(t.span, close ? close.span : inner.span) };
      }
      default:
        error(`Expected a value or expression, but found ${describe(t)}.`, t.kind === 'EOF' ? gap() : t.span);
        return missing();
    }
  }

  function call(callee: Expr): Expr {
    const open = advance();
    const args: Expr[] = [];
    if (!at('RPAREN')) {
      for (;;) {
        if (!EXPR_START.has(peek().kind)) break;
        args.push(expression(0));
        if (!at('COMMA')) break;
        advance();
        if (!EXPR_START.has(peek().kind)) args.push(missing());
      }
    }
    const close = expect('RPAREN', 'after the arguments', true);
    const end = close ? close.span : args.at(-1)?.span ?? open.span;
    return { type: 'Call', callee, args, open: open.span, close: close ? close.span : null, span: join(callee.span, end) };
  }

  // ---------- statements ----------

  const semi = (context: string) => expect('SEMI', context, true);
  const endOf = (start: Span, last: Token | null, fallback: Span): Span => join(start, last ? last.span : fallback);

  function statement(): Stmt {
    const t = peek();
    switch (t.kind) {
      case 'LET': {
        advance();
        const nameTok = expect('IDENT', 'after "let"');
        const name = nameTok ? { text: nameTok.lexeme, span: nameTok.span } : null;
        let init: Expr;
        if (nameTok && !at('EQ')) {
          error(`Expected "=" after "let ${nameTok.lexeme}" (every variable needs a starting value), but found ${describe(peek())}.`, gap());
          init = EXPR_START.has(peek().kind) ? expression() : missing();
        } else {
          if (at('EQ')) advance();
          init = expression();
        }
        const s = semi("after the variable's value");
        return { type: 'Let', name, init, span: endOf(t.span, s, init.span) };
      }
      case 'FN':
        return fnDecl();
      case 'RETURN': {
        advance();
        const value = at('SEMI') || at('RBRACE') || at('EOF') ? null : expression();
        const s = semi('after "return"');
        return { type: 'Return', value, span: endOf(t.span, s, value?.span ?? t.span) };
      }
      case 'IF':
        return ifStmt();
      case 'WHILE': {
        advance();
        const cond = expression();
        const body = block('after the loop condition');
        return { type: 'While', cond, body, span: join(t.span, body.span) };
      }
      case 'PRINT': {
        advance();
        const expr = expression();
        const s = semi('after the value to print');
        return { type: 'Print', expr, span: endOf(t.span, s, expr.span) };
      }
      case 'LBRACE':
        return block('');
      default: {
        const expr = expression();
        const s = semi('at the end of the statement');
        return { type: 'ExprStmt', expr, span: endOf(expr.span, s, expr.span) };
      }
    }
  }

  function fnDecl(): FnDecl {
    const kw = advance();
    const nameTok = expect('IDENT', 'after "fn"');
    const params: Name[] = [];
    if (expect('LPAREN', 'after the function name')) {
      while (at('IDENT')) {
        const p = advance();
        if (params.some((q) => q.text === p.lexeme)) errors.push({ message: `The parameter "${p.lexeme}" is listed twice.`, span: p.span, source: 'parser' });
        params.push({ text: p.lexeme, span: p.span });
        if (!at('COMMA')) break;
        advance();
        if (!at('IDENT')) expect('IDENT', 'for a parameter name');
      }
      expect('RPAREN', 'after the parameters');
    }
    const body = block('for the function body');
    return { type: 'Fn', name: nameTok ? { text: nameTok.lexeme, span: nameTok.span } : null, params, body, span: join(kw.span, body.span) };
  }

  function ifStmt(): If {
    const kw = advance();
    depth++; // a long "else if" chain nests
    try {
      const cond = expression();
      const then = block('after the condition');
      let otherwise: Block | If | null = null;
      if (at('ELSE')) {
        advance();
        otherwise = at('IF') && depth < MAX_DEPTH ? ifStmt() : block('after "else"');
      }
      return { type: 'If', cond, then, otherwise, span: join(kw.span, (otherwise ?? then).span) };
    } finally {
      depth--;
    }
  }

  function block(context: string): Block {
    const open = peek();
    if (!at('LBRACE')) {
      error(`Expected "{" ${context || 'to start a block'}, but found ${describe(open)}.`, open.kind === 'EOF' ? gap() : open.span);
      const s = gap();
      return { type: 'Block', body: [], closed: false, span: s };
    }
    advance();
    if (depth >= MAX_DEPTH) {
      error('This block is nested too deeply.', open.span);
      return { type: 'Block', body: [], closed: false, span: open.span };
    }
    depth++;
    try {
      const body = statements('RBRACE');
      if (!at('RBRACE')) {
        errors.push({ message: 'This block is missing its closing "}".', span: open.span, source: 'parser' });
        return { type: 'Block', body, closed: false, span: join(open.span, prev().span) };
      }
      const close = advance();
      return { type: 'Block', body, closed: true, span: join(open.span, close.span) };
    } finally {
      depth--;
    }
  }

  function statements(end: TokenKind | null): Stmt[] {
    const body: Stmt[] = [];
    while (!at('EOF') && !(end && at(end))) {
      const t = peek();
      if (!STMT_START.has(t.kind)) {
        // Skip everything up to a token that can start (or end) a statement.
        const first = t;
        error(t.kind === 'RBRACE' ? 'Unexpected "}" with no matching "{".' : `Unexpected ${describe(t)} here.`, t.span);
        advance();
        while (!at('EOF') && !STMT_START.has(peek().kind) && !at('RBRACE') && prev().kind !== 'SEMI') advance();
        body.push({ type: 'Bad', span: join(first.span, prev().span) });
        continue;
      }
      const start = pos;
      body.push(statement());
      if (pos === start) advance(); // always move on
    }
    return body;
  }

  const body = statements(null);
  return { source, tokens, program: { type: 'Program', body, span: { start: 0, end: source.length } }, errors };
}

/** Every direct child expression or statement, in source order. */
export function childrenOf(n: Expr | Stmt | Program): (Expr | Stmt)[] {
  switch (n.type) {
    case 'Program':
    case 'Block':
      return n.body;
    case 'Assign':
      return [n.value];
    case 'Unary':
      return [n.operand];
    case 'Binary':
    case 'Logical':
      return [n.left, n.right];
    case 'Call':
      return [n.callee, ...n.args];
    case 'Group':
      return [n.expr];
    case 'Let':
      return [n.init];
    case 'Print':
    case 'ExprStmt':
      return [n.expr];
    case 'If':
      return n.otherwise ? [n.cond, n.then, n.otherwise] : [n.cond, n.then];
    case 'While':
      return [n.cond, n.body];
    case 'Fn':
      return [n.body];
    case 'Return':
      return n.value ? [n.value] : [];
    default:
      return [];
  }
}
