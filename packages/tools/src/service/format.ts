// The Pane formatter. It works on tokens, not the tree, so it never loses a
// comment and every space it writes has a rule:
// - two spaces of indent per open "{";
// - a new line after every ";", "{" and "}" (but "} else" stays together),
//   and before every "}";
// - the author's line breaks inside a statement are kept (the rest of the
//   statement indented one step), and runs of blank lines become one;
// - one space between tokens, except: none before ";", "," or ")", after "(",
//   before a call's "(", or after a negating "-";
// - comments stay where they were: at the end of a line, or on their own line
//   at the indent of what follows.
// It formats only programs the lexer accepts, and formatting twice changes
// nothing (a test checks both on every example).

import { lex } from '../../../compiler/src/lang/lexer';
import type { Token, TokenKind } from '../../../compiler/src/lang/token';

const INDENT = '  ';
/** After these a "-" negates rather than subtracts. */
const BEFORE_UNARY = new Set<TokenKind>([
  'LPAREN', 'COMMA', 'EQ', 'RETURN', 'PRINT', 'IF', 'WHILE', 'NOT', 'AND', 'OR', 'LBRACE', 'SEMI', 'RBRACE',
  'PLUS', 'MINUS', 'STAR', 'SLASH', 'PERCENT', 'EQ_EQ', 'BANG_EQ', 'LT', 'LT_EQ', 'GT', 'GT_EQ',
]);

type Piece =
  | { kind: 'comment'; text: string; ownLine: boolean; newlinesBefore: number }
  | { kind: 'token'; token: Token; newlinesBefore: number; unary: boolean };

const count = (s: string) => (s.match(/\n/g) ?? []).length;

function pieces(source: string, tokens: Token[]): Piece[] {
  const out: Piece[] = [];
  let from = 0;
  let prev: Token | null = null;
  for (const t of tokens) {
    const gap = source.slice(from, t.span.start);
    let at = 0;
    for (let i = gap.indexOf('#'); i >= 0; i = gap.indexOf('#', at)) {
      const end = gap.indexOf('\n', i) < 0 ? gap.length : gap.indexOf('\n', i);
      const before = gap.slice(at, i);
      out.push({ kind: 'comment', text: gap.slice(i, end).trimEnd(), ownLine: count(before) > 0 || (prev === null && out.length === 0), newlinesBefore: count(before) });
      at = end;
    }
    out.push({ kind: 'token', token: t, newlinesBefore: count(gap.slice(at)), unary: t.kind === 'MINUS' && (!prev || BEFORE_UNARY.has(prev.kind)) });
    prev = t;
    from = t.span.end;
  }
  return out;
}

/** The formatted program, or null if the lexer rejects it. */
export function format(source: string): string | null {
  const { tokens, errors } = lex(source);
  if (errors.length) return null;
  const lines: string[] = [];
  let line: string | null = null;
  let depth = 0;
  let prev: Token | null = null;
  let prevUnary = false;
  /** A comment ended the line: whatever comes next starts a new one. */
  let mustBreak = false;

  /** Ends the current line (if any) and returns the indent of the next. */
  const newLine = (current: string | null, indent: number, blank: boolean): string => {
    if (current !== null) lines.push(current.trimEnd());
    if (blank && lines.length && lines[lines.length - 1] !== '') lines.push('');
    return INDENT.repeat(Math.max(0, indent));
  };

  for (const p of pieces(source, tokens)) {
    if (p.kind === 'comment') {
      if (p.ownLine || line === null) {
        line = newLine(line, depth, p.newlinesBefore >= 2 && prev?.kind !== 'LBRACE') + p.text;
      } else {
        line += ` ${p.text}`;
      }
      mustBreak = true;
      continue;
    }
    const t = p.token;
    if (t.kind === 'EOF') break;
    if (t.kind === 'RBRACE') depth = Math.max(0, depth - 1);
    const afterEnd = prev !== null && (prev.kind === 'SEMI' || prev.kind === 'LBRACE' || prev.kind === 'RBRACE');
    let brk: boolean;
    if (prev === null || line === null) brk = true;
    else if (prev.kind === 'RBRACE' && (t.kind === 'ELSE' || t.kind === 'SEMI' || t.kind === 'RPAREN' || t.kind === 'COMMA')) brk = mustBreak;
    else brk = mustBreak || afterEnd || t.kind === 'RBRACE' || p.newlinesBefore > 0;
    if (brk) {
      const continued = prev !== null && !afterEnd && t.kind !== 'RBRACE';
      const blank = p.newlinesBefore >= 2 && prev !== null && prev.kind !== 'LBRACE' && t.kind !== 'RBRACE';
      line = newLine(line, depth + (continued ? 1 : 0), blank);
    } else if (space(prev!, t, prevUnary)) {
      line += ' ';
    }
    line += t.lexeme;
    if (t.kind === 'LBRACE') depth++;
    mustBreak = false;
    prev = t;
    prevUnary = p.unary;
  }
  if (line !== null) lines.push(line.trimEnd());
  while (lines.length && lines[lines.length - 1] === '') lines.pop();
  return lines.length ? lines.join('\n') + '\n' : '';
}

function space(a: Token, b: Token, aUnary: boolean): boolean {
  if (b.kind === 'SEMI' || b.kind === 'COMMA' || b.kind === 'RPAREN') return false;
  if (a.kind === 'LPAREN') return false;
  if (b.kind === 'LPAREN' && (a.kind === 'IDENT' || a.kind === 'RPAREN')) return false; // a call
  if (a.kind === 'MINUS' && aUnary) return false;
  return true;
}
