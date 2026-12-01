// LSP known-answer tests: each case is a session with the server. Unless it
// says `raw`, it starts with initialize, initialized and a didOpen of `text`
// (as file:///test.pane), then sends `steps`. Every message the server sends
// back is compared, in order, with the case's entry in expected.json, which
// was recorded from the server and then checked by hand line by line.
// scripts/grade.mjs runs them against the bundled server over stdio.

const fizz = `let i = 1;
while i <= 15 {
  let fizz = i % 3 == 0;
  if fizz {
    print "Fizz";
  } else {
    print i;
  }
  i = i + 1;
}
`;

const fns = `# Adds two numbers.
fn add(a, b) {
  return a + b;
}
let total = add(1, 2);
print add(total, 3);
`;

const at = (line, character) => ({ line, character });
const req = (method, params = {}) => ({ method, params, request: true });
const note = (method, params = {}) => ({ method, params, request: false });

export const CASES = [
  // ---- lifecycle and protocol ----
  { name: 'initialize', about: 'The server says what it can do.', raw: true, steps: [req('initialize', { capabilities: {} })] },
  { name: 'not-initialized', about: 'A request before initialize is refused with ServerNotInitialized (-32002).', raw: true, steps: [req('textDocument/hover', { textDocument: { uri: 'file:///x.pane' }, position: at(0, 0) })] },
  { name: 'unknown-method', about: 'An unknown request gets MethodNotFound (-32601); an unknown notification is ignored.', text: '', steps: [req('textDocument/codeLens'), note('workspace/somethingElse')] },
  { name: 'shutdown', about: 'shutdown answers null, and later requests are refused with InvalidRequest (-32600).', text: '', steps: [req('shutdown'), req('textDocument/documentSymbol', { textDocument: {} })] },
  { name: 'not-open', about: 'Asking about a document that is not open is InvalidParams (-32602).', text: '', steps: [req('textDocument/hover', { textDocument: { uri: 'file:///other.pane' }, position: at(0, 0) })] },

  // ---- diagnostics ----
  { name: 'diagnostics-clean', about: 'A correct program has no diagnostics.', text: fizz, steps: [] },
  { name: 'diagnostics-syntax', about: 'Syntax errors are reported where they are, and the rest of the program is still read.', text: 'let x\nprint f(1, 2\nlet y = 3', steps: [] },
  { name: 'diagnostics-names', about: 'Names nothing declares, wrong argument counts and unused locals, in the VM\'s own words.', text: 'fn f(x) { let u = 1; return x; }\nprint f(1, 2);\nprint nope;\n', steps: [] },
  { name: 'diagnostics-compiler', about: 'The compiler\'s own compile-time errors, with its messages.', text: '{ let a = 1; let a = 2; print a; }\nreturn 1;\n', steps: [] },
  { name: 'did-change', about: 'An incremental change re-checks the document: the error goes away.', text: 'print x;\n', steps: [note('textDocument/didChange', { contentChanges: [{ range: { start: at(0, 0), end: at(0, 0) }, text: 'let x = 1;\n' }] })] },
  { name: 'did-close', about: 'Closing a document clears its diagnostics.', text: 'print nope;\n', steps: [note('textDocument/didClose')] },

  // ---- navigation ----
  { name: 'hover-function', about: 'Hover on a function call: its signature and doc comment.', text: fns, steps: [req('textDocument/hover', { position: at(5, 7) })] },
  { name: 'hover-parameter', about: 'Hover on a parameter.', text: fns, steps: [req('textDocument/hover', { position: at(2, 9) })] },
  { name: 'hover-keyword', about: 'Hover on a keyword explains it.', text: fizz, steps: [req('textDocument/hover', { position: at(1, 2) })] },
  { name: 'hover-nothing', about: 'Hover on an operator returns null.', text: fizz, steps: [req('textDocument/hover', { position: at(0, 6) })] },
  { name: 'definition', about: 'Go to definition from a use of a local inside a block.', text: fizz, steps: [req('textDocument/definition', { position: at(3, 6) })] },
  { name: 'references', about: 'All references to the global i, with and without its declaration.', text: fizz, steps: [req('textDocument/references', { position: at(0, 4), context: { includeDeclaration: true } }), req('textDocument/references', { position: at(0, 4), context: { includeDeclaration: false } })] },
  { name: 'highlight', about: 'Read and write highlights of i.', text: fizz, steps: [req('textDocument/documentHighlight', { position: at(8, 2) })] },
  { name: 'shadowing', about: 'An inner local shadows the global: each use goes to the right one.', text: 'let n = 1;\n{\n  let n = 2;\n  print n;\n}\nprint n;\n', steps: [req('textDocument/definition', { position: at(3, 8) }), req('textDocument/definition', { position: at(5, 6) })] },

  // ---- rename ----
  { name: 'rename', about: 'prepareRename, then rename a parameter everywhere it is used.', text: fns, steps: [req('textDocument/prepareRename', { position: at(1, 7) }), req('textDocument/rename', { position: at(1, 7), newName: 'first' })] },
  { name: 'rename-capture', about: 'A rename that would make two names one is refused (RequestFailed, -32803).', text: fns, steps: [req('textDocument/rename', { position: at(1, 7), newName: 'b' })] },
  { name: 'rename-keyword', about: 'A keyword is not a name.', text: fns, steps: [req('textDocument/rename', { position: at(1, 3), newName: 'while' })] },
  { name: 'rename-nothing', about: 'prepareRename on something that is not a name returns null.', text: fns, steps: [req('textDocument/prepareRename', { position: at(1, 0) })] },

  // ---- outline, completion, signature help ----
  { name: 'document-symbol', about: 'The outline: globals and functions, with parameters.', text: fns, steps: [req('textDocument/documentSymbol')] },
  { name: 'completion', about: 'Completion inside a function: its parameters, the globals and the keywords.', text: 'fn area(w, h) {\n  let a = w * h;\n  \n}\nlet g = 1;\n', steps: [req('textDocument/completion', { position: at(2, 2) })] },
  { name: 'completion-in-string', about: 'Nothing to complete inside a string.', text: 'print "abc";\n', steps: [req('textDocument/completion', { position: at(0, 9) })] },
  { name: 'signature-help', about: 'Signature help in an unfinished call, on the second argument.', text: 'fn add(a, b) { return a + b; }\nprint add(1, ', steps: [req('textDocument/signatureHelp', { position: at(1, 13) })] },

  // ---- formatting and folding ----
  { name: 'formatting', about: 'Formatting a messy program: one edit, the whole document, comments kept.', text: 'let   x=-1 ;# note\nfn f( a,b ){return a*-b;}\n', steps: [req('textDocument/formatting', { options: { tabSize: 2, insertSpaces: true } })] },
  { name: 'formatting-clean', about: 'A formatted program needs no edits.', text: fizz, steps: [req('textDocument/formatting', { options: { tabSize: 2, insertSpaces: true } })] },
  { name: 'formatting-broken', about: 'A program with syntax errors is not formatted.', text: 'let x = ;\n', steps: [req('textDocument/formatting', { options: { tabSize: 2, insertSpaces: true } })] },
  { name: 'folding', about: 'Folding ranges for blocks over several lines and runs of comments.', text: '# one\n# two\nwhile true {\n  print 1;\n}\n', steps: [req('textDocument/foldingRange')] },
  { name: 'unicode', about: 'Positions count UTF-16 code units: a name after an emoji in a string.', text: 'let s = "😀"; let t = s;\n', steps: [req('textDocument/definition', { position: at(0, 23) })] },
];

export const URI = 'file:///test.pane';

/** The full message list a case sends, ids and the document filled in. */
export function messages(c) {
  const out = [];
  let id = 1;
  if (!c.raw) {
    out.push({ jsonrpc: '2.0', id: id++, method: 'initialize', params: { processId: null, rootUri: null, capabilities: {} } });
    out.push({ jsonrpc: '2.0', method: 'initialized', params: {} });
    out.push({ jsonrpc: '2.0', method: 'textDocument/didOpen', params: { textDocument: { uri: URI, languageId: 'pane', version: 1, text: c.text } } });
  }
  let version = 1;
  for (const s of c.steps) {
    const params = { ...s.params };
    if (!c.raw && !s.method.startsWith('shutdown') && !('textDocument' in params)) params.textDocument = { uri: URI };
    if (s.method === 'textDocument/didChange') params.textDocument = { uri: URI, version: ++version };
    const m = { jsonrpc: '2.0', method: s.method, params };
    if (s.request) m.id = id++;
    out.push(m);
  }
  return out;
}
