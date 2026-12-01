import { describe, expect, it } from 'vitest';
import { EXAMPLES } from '../../../compiler/src/examples';
import { build } from '../../../compiler/src/lang';
import { Document, format } from '../../src/service';
import { parse } from '../../src/service/syntax';

const at = (text: string, needle: string, nth = 0) => {
  let i = -1;
  for (let k = 0; k <= nth; k++) i = text.indexOf(needle, i + 1);
  if (i < 0) throw new Error(`no ${needle}`);
  return i;
};

describe('the resilient parser', () => {
  it('accepts every program the compiler accepts, with no errors', () => {
    for (const ex of EXAMPLES) {
      expect(build(ex.source).diagnostics).toEqual([]);
      expect(parse(ex.source).errors, ex.id).toEqual([]);
    }
  });

  it('keeps a let with no value, a call with no ")", and a statement with no ";"', () => {
    const p = parse('let x\nprint f(1, 2\nlet y = 3');
    expect(p.program.body.map((s) => s.type)).toEqual(['Let', 'Print', 'Let']);
    expect(p.errors.map((e) => e.message)).toEqual([
      'Expected "=" after "let x" (every variable needs a starting value), but found "print".',
      'Expected ")" after the arguments, but found "let".',
      'Expected ";" after the variable\'s value, but found the end of the program.',
    ]);
    const call = (p.program.body[1] as { expr: { type: string; args: unknown[]; close: unknown } }).expr;
    expect(call.type).toBe('Call');
    expect(call.args).toHaveLength(2);
    expect(call.close).toBeNull();
  });

  it('reports each mistake once and always reaches the end', () => {
    const p = parse(') ) let a = ; } fn (x { print x');
    expect(p.program.body.at(-1)?.type).toBe('Fn');
    expect(new Set(p.errors.map((e) => `${e.span.start}:${e.message}`)).size).toBe(p.errors.length);
    // The two ")" at the start are one skipped run, reported once.
    expect(p.errors.filter((e) => e.message.startsWith('Unexpected ")"'))).toHaveLength(1);
  });

  it('does not overflow on deep nesting', () => {
    const p = parse('print ' + '('.repeat(5000) + '1' + ')'.repeat(5000) + ';');
    expect(p.errors.some((e) => e.message.includes('nested too deeply'))).toBe(true);
  });
});

describe('names', () => {
  const src = `let total = 0;
# Adds two numbers.
fn add(a, b) {
  let sum = a + b;
  return sum;
}
total = add(1, 2);
{
  let total = 5;
  print total;
}
print total;
`;
  const d = new Document(src);

  it('goes to the declaration, across scopes and shadowing', () => {
    expect(d.definition(at(src, 'sum', 1))).toEqual([{ start: at(src, 'sum'), end: at(src, 'sum') + 3 }]);
    // The inner print sees the local; the last one the global.
    expect(d.definition(at(src, 'total', 3))[0]!.start).toBe(at(src, 'total', 2));
    expect(d.definition(at(src, 'total', 4))[0]!.start).toBe(at(src, 'total'));
  });

  it('finds references and hovers with the doc comment', () => {
    expect(d.references(at(src, 'add'), true)).toHaveLength(2);
    expect(d.hover(at(src, 'add', 1))!.markdown).toContain('fn add(a, b)');
    expect(d.hover(at(src, 'add', 1))!.markdown).toContain('Adds two numbers.');
    expect(d.hover(at(src, 'print'))!.markdown).toContain('**print**');
  });

  it('renames, and refuses a rename that would capture another name', () => {
    const r = d.rename(at(src, 'sum'), 'result');
    expect('edits' in r && r.edits.length).toBe(2);
    // Renaming the parameter a to b would merge it with b.
    expect(d.rename(at(src, 'a,'), 'b')).toMatchObject({ error: expect.stringContaining('would change what another name refers to') });
    expect(d.rename(at(src, 'sum'), 'while')).toMatchObject({ error: '"while" is a keyword.' });
  });

  it('warns about what will fail at run time, in the VM\'s own words', () => {
    const w = new Document('print nope;\nfn f(x) { return x; }\nprint f(1, 2);\nprint later;\nlet later = 1;\nfn g() { let u = 1; return 2; }\nreturn 3;\n');
    const msgs = w.diagnostics().map((x) => `${x.code}: ${x.message}`);
    expect(msgs).toEqual([
      'undeclared: Nothing declares "nope". When this line runs, Pane will stop with: "nope" has not been defined. Declare it first with "let nope = ...;".',
      'arity: f() takes 1 argument (x), but this call gives 2. Pane will stop with: f() expects 1 argument but got 2.',
      'before-declared: "later" is used here before the line that declares it has run, so Pane will stop with: "later" has not been defined.',
      'unused: "u" is never read.',
      'return-outside: "return" can only be used inside a function.',
    ]);
  });

  it('matches the compiler on its compile-time errors', () => {
    for (const src of ['{ let a = 1; let a = 2; }', 'return 1;', 'if true { fn f() {} }']) {
      const ours = new Document(src).diagnostics().filter((x) => x.severity === 'error').map((x) => x.message);
      const theirs = build(src).diagnostics.map((x) => x.message);
      expect(ours, src).toEqual(theirs);
    }
  });
});

describe('the formatter', () => {
  it('leaves every example as it is, and is idempotent', () => {
    for (const ex of EXAMPLES) {
      expect(format(ex.source), ex.id).toBe(ex.source);
    }
  });

  it('normalises spacing and keeps every comment', () => {
    const messy = '# head\nlet   x=-1 ;# trailing\n\n\n\nfn f( a,b ){return a*-b;}\nif x<1{print f(1,2);}else{print   "no";}\n  # end\n';
    const f = format(messy)!;
    expect(f).toBe('# head\nlet x = -1; # trailing\n\nfn f(a, b) {\n  return a * -b;\n}\nif x < 1 {\n  print f(1, 2);\n} else {\n  print "no";\n}\n# end\n');
    expect(format(f)).toBe(f);
    expect(build(f).diagnostics).toEqual([]);
  });
});

describe('editing help', () => {
  it('completes visible names and keywords, not inside strings or comments', () => {
    const src = 'fn area(w, h) {\n  let a = w * h;\n  \n}\n';
    const d = new Document(src);
    const labels = d.completions(at(src, '  \n') + 2).map((c) => c.label);
    expect(labels).toEqual(expect.arrayContaining(['a', 'w', 'h', 'area', 'return', 'while']));
    expect(new Document('print "ab').completions(9)).toEqual([]);
    expect(new Document('# hi').completions(3)).toEqual([]);
  });

  it('gives signature help with the active parameter', () => {
    const src = 'fn add(a, b) { return a + b; }\nprint add(1, ';
    const s = new Document(src).signatureHelp(src.length)!;
    expect(s.label).toBe('add(a, b)');
    expect(s.active).toBe(1);
  });

  it('outlines functions with their parameters and locals', () => {
    const o = new Document('let g = 1;\nfn f(p) { let q = p; return q; }\n').outline();
    expect(o.map((x) => [x.name, x.kind, x.children.map((c) => c.name)])).toEqual([
      ['g', 'global', []],
      ['f', 'function', ['p', 'q']],
    ]);
  });
});
