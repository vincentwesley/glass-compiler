import '@glass/ui/fonts';
import '@glass/ui/styles/tokens.css';
import '@glass/ui/styles/base.css';
import '@glass/ui/styles/components.css';
import '@glass/ui/styles/panel.css';
import '@glass/ui/styles/debugger.css';
import './tools.css';
import '@glass/ui/styles/credits.css';
import '@glass/ui/brand/logo.css';
import '@glass/ui/brand/logo-resize';
import '@glass/ui/credits';

import { byId, h } from '@glass/ui/dom';
import { mountThemeToggle } from '@glass/ui/theme';
import { mountTour } from '@glass/ui/tour';
import { EXAMPLES } from '../../compiler/src/examples';
import { PageClient, type Logged } from './client';
import { createEditor, type Mark } from './editor';
import { LineIndex, type Range } from './lsp/server';

/* eslint-disable @typescript-eslint/no-explicit-any -- LSP results are JSON */
const URI = 'file:///playground.pane';

const MISTAKES = `# A program with mistakes, to see the language server keep going.

# Adds up the numbers from 1 to n.
fn total(n) {
  let sum = 0;
  let i = 1
  while i <= n {
    sum = sum + i;
    i = i + 1;
  }
  return sum;
}

print total(10, 20);
print totl(5);
let unused = (1 + 2;
`;

const PROGRAMS = [{ id: 'mistakes', title: 'A program with mistakes', source: MISTAKES }, ...EXAMPLES.map((e) => ({ id: e.id, title: e.title, source: e.source }))];
/** Requests the page makes on every cursor move: hidden in the log unless asked for. */
const CURSOR_METHODS = new Set(['textDocument/hover', 'textDocument/documentHighlight', 'textDocument/signatureHelp', 'textDocument/completion', 'textDocument/prepareRename']);

function start() {
  document.documentElement.classList.add('js');
  const client = new PageClient();
  let version = 1;
  let lines = new LineIndex(PROGRAMS[0]!.source);
  let diagnostics: any[] = [];
  let refsShown: { range: Range }[] | null = null;
  let completionOpen = false;

  // ------------------------------------------------------------ messages
  const msgEl = byId('messages');
  const showCursor = byId<HTMLInputElement>('show-cursor');
  let logDirty = false;
  const methodOf = (l: Logged): string => {
    if (l.msg.method) return l.msg.method;
    const req = client.log.find((x) => x.dir === 'out' && x.msg.id === l.msg.id && x.msg.method);
    return req?.msg.method ?? '';
  };
  function renderLog() {
    logDirty = false;
    const kept = client.log.filter((l) => showCursor.checked || !CURSOR_METHODS.has(methodOf(l)));
    const shown = kept.slice(-120).reverse();
    const hidden = client.log.length - kept.length;
    // Say how many the list leaves out, so the count matches what is there.
    byId('messages-meta').textContent = `${client.log.length} messages${hidden ? ` · ${hidden} from cursor moves hidden` : ''}${kept.length > 120 ? ' · the last 120 shown' : ''}`;
    msgEl.replaceChildren(
      ...shown.map((l) => {
        const kind = l.msg.method ? (l.msg.id !== undefined ? 'request' : 'notification') : l.msg.error ? 'error' : 'response';
        const what = l.msg.method ?? `${l.msg.error ? 'error' : 'result'} for #${String(l.msg.id)}`;
        return h(
          'li',
          { class: `msg msg-${l.dir} msg-${kind}` },
          h(
            'details',
            null,
            h(
              'summary',
              null,
              h('span', { class: 'msg-dir', 'aria-label': l.dir === 'out' ? 'editor to server' : 'server to editor' }, l.dir === 'out' ? '→' : '←'),
              h('span', { class: 'msg-what mono' }, what),
              l.msg.id !== undefined && l.msg.method ? h('span', { class: 'msg-id mono' }, `#${String(l.msg.id)}`) : '',
              h('span', { class: 'msg-bytes small muted' }, `${l.bytes} B`),
            ),
            h('pre', { class: 'msg-json' }, JSON.stringify(l.msg, null, 2)),
          ),
        );
      }),
    );
  }
  client.onLog = () => {
    if (!logDirty) {
      logDirty = true;
      requestAnimationFrame(renderLog);
    }
  };
  showCursor.addEventListener('change', renderLog);
  byId('clear-log').addEventListener('click', () => {
    client.log.length = 0;
    renderLog();
  });

  // ------------------------------------------------------------ the session
  client.onDiagnostics = (p) => {
    diagnostics = p.diagnostics;
    renderProblems();
    paint();
  };
  client.request('initialize', { processId: null, rootUri: null, clientInfo: { name: 'Glass Language Tools playground' }, capabilities: {} });
  client.notify('initialized', {});

  const editorEl = byId('editor');
  const at = (offset: number) => ({ textDocument: { uri: URI }, position: lines.positionAt(offset) });
  const ed = createEditor(editorEl, PROGRAMS[0]!.source, {
    change(text, change) {
      version++;
      const old = lines;
      lines = new LineIndex(text);
      refsShown = null;
      const contentChanges = change ? [{ range: { start: old.positionAt(change.from), end: old.positionAt(change.to) }, text: change.insert }] : [{ text }];
      client.notify('textDocument/didChange', { textDocument: { uri: URI, version }, contentChanges });
      renderOutline();
    },
    cursor: () => renderCursor(),
    keys: {
      F12: () => (goToDefinition(), true),
      'Shift-F12': () => (findReferences(), true),
      F2: () => (byId<HTMLInputElement>('rename-to').focus(), true),
      'Ctrl-Space': () => ((completionOpen = true), renderCursor(), true),
      'Shift-Alt-f': () => (formatDoc(), true),
      Escape: () => (completionOpen ? ((completionOpen = false), renderCursor(), true) : false),
    },
  });
  const offsetOf = (r: Range) => ({ from: lines.offsetAt(r.start), to: lines.offsetAt(r.end) });
  let highlights: any[] = [];
  function paint() {
    const marks: Mark[] = [];
    for (const d of diagnostics) marks.push({ ...offsetOf(d.range), cls: `cm-diag-${d.severity === 1 ? 'error' : d.severity === 2 ? 'warning' : 'hint'}` });
    for (const hl of highlights) marks.push({ ...offsetOf(hl.range), cls: hl.kind === 3 ? 'cm-hl-write' : 'cm-hl-read' });
    ed.marks(marks);
  }

  // ------------------------------------------------------------ problems
  const SEV = ['', 'error', 'warning', 'info', 'hint'];
  function renderProblems() {
    const el = byId('problems');
    const n = (s: number) => diagnostics.filter((d) => d.severity === s).length;
    byId('problems-meta').textContent = `${n(1)} errors · ${n(2)} warnings · ${n(4)} hints`;
    if (!diagnostics.length) {
      el.replaceChildren(h('p', { class: 'small muted' }, 'No problems. The server checks the whole program on every change: syntax, the compiler\'s own errors, and what would fail when it runs.'));
      return;
    }
    el.replaceChildren(
      h(
        'ul',
        { class: 'problem-list' },
        ...diagnostics.map((d) => {
          const b = h('button', { type: 'button', class: `problem problem-${SEV[d.severity]}` }, h('span', { class: 'problem-sev pixel-label' }, SEV[d.severity] ?? ''), h('span', { class: 'mono problem-at' }, `${d.range.start.line + 1}:${d.range.start.character + 1}`), h('span', { class: 'problem-msg' }, d.message));
          b.addEventListener('click', () => ed.select(offsetOf(d.range).from, offsetOf(d.range).to));
          return h('li', null, b);
        }),
      ),
    );
  }

  // ------------------------------------------------------------ at the cursor
  /** A little Markdown: fenced code, `code` and **bold**, as the server writes it. */
  function markdown(md: string): HTMLElement[] {
    const out: HTMLElement[] = [];
    const parts = md.split(/```(?:pane)?\n([^]*?)\n```/);
    parts.forEach((p, i) => {
      if (i % 2) out.push(h('pre', { class: 'hover-code mono' }, p));
      else
        for (const para of p.split(/\n\n+/).filter((x) => x.trim())) {
          const el = h('p', { class: 'small' });
          for (const [k, bit] of para.split(/(`[^`]+`|\*\*[^*]+\*\*)/).entries()) {
            if (k % 2 === 0) el.append(bit);
            else if (bit.startsWith('`')) el.append(h('code', null, bit.slice(1, -1)));
            else el.append(h('strong', null, bit.slice(2, -2)));
          }
          out.push(el);
        }
    });
    return out;
  }

  function renderCursor() {
    const off = ed.cursor();
    const pos = lines.positionAt(off);
    byId('cursor-meta').textContent = `line ${pos.line + 1}, column ${pos.character + 1}`;
    const parts: HTMLElement[] = [];
    const hover = client.request('textDocument/hover', at(off));
    highlights = client.request('textDocument/documentHighlight', at(off)) ?? [];
    paint();
    if (hover) parts.push(...markdown(hover.contents.value));
    else parts.push(h('p', { class: 'small muted' }, 'Put the cursor on a name or a keyword.'));
    const sig = client.request('textDocument/signatureHelp', at(off));
    if (sig) {
      const s = sig.signatures[0];
      const label = h('p', { class: 'mono sig' });
      const [a, b] = s.parameters[sig.activeParameter]?.label ?? [0, 0];
      label.append(s.label.slice(0, a), h('strong', { class: 'sig-active' }, s.label.slice(a, b)), s.label.slice(b));
      parts.push(h('h3', { class: 'pixel-label hart-sub' }, 'Signature help'), label);
    }
    if (refsShown) {
      parts.push(
        h('h3', { class: 'pixel-label hart-sub' }, `${refsShown.length} reference${refsShown.length === 1 ? '' : 's'}`),
        h(
          'ul',
          { class: 'ref-list' },
          ...refsShown.map((r) => {
            const b = h('button', { type: 'button', class: 'linkish mono' }, `line ${r.range.start.line + 1}, column ${r.range.start.character + 1}: ${ed.text().split('\n')[r.range.start.line]?.trim() ?? ''}`);
            b.addEventListener('click', () => ed.select(offsetOf(r.range).from, offsetOf(r.range).to));
            return h('li', null, b);
          }),
        ),
      );
    }
    if (completionOpen) {
      const items: any[] = client.request('textDocument/completion', at(off)) ?? [];
      const word = /[A-Za-z_][A-Za-z0-9_]*$/.exec(ed.text().slice(0, off))?.[0] ?? '';
      const matching = items.filter((i) => i.label.startsWith(word) && i.kind !== 15).slice(0, 12);
      parts.push(
        h('h3', { class: 'pixel-label hart-sub' }, 'Completion'),
        h(
          'ul',
          { class: 'completion-list' },
          ...matching.map((i) => {
            const b = h('button', { type: 'button', class: 'linkish mono' }, i.label);
            b.addEventListener('click', () => {
              completionOpen = false;
              ed.view.dispatch({ changes: { from: off - word.length, to: off, insert: i.label }, selection: { anchor: off - word.length + i.label.length } });
              ed.view.focus();
            });
            return h('li', null, b, h('span', { class: 'small muted' }, ` ${i.detail}`));
          }),
        ),
      );
    }
    byId('cursor').replaceChildren(...parts);
    const prep = client.request('textDocument/prepareRename', at(off));
    const input = byId<HTMLInputElement>('rename-to');
    if (document.activeElement !== input) input.value = prep?.placeholder ?? '';
    input.disabled = !prep;
  }

  function goToDefinition() {
    const locs: any[] | null = client.request('textDocument/definition', at(ed.cursor()));
    if (locs?.length) ed.select(offsetOf(locs[0].range).from, offsetOf(locs[0].range).to);
  }
  function findReferences() {
    refsShown = client.request('textDocument/references', { ...at(ed.cursor()), context: { includeDeclaration: true } }) ?? [];
    renderCursor();
  }
  function formatDoc() {
    const edits: any[] = client.request('textDocument/formatting', { textDocument: { uri: URI }, options: { tabSize: 2, insertSpaces: true } });
    if (edits.length) ed.replaceAll(edits[0].newText);
    byId('editor-meta').textContent = edits.length ? 'formatted' : diagnostics.some((d) => d.severity === 1) ? 'fix the errors first: the formatter needs a program it can read' : 'already formatted';
  }
  byId('go-def').addEventListener('click', goToDefinition);
  byId('find-refs').addEventListener('click', findReferences);
  byId('format').addEventListener('click', formatDoc);
  byId('rename-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const out = byId('rename-result');
    const newName = byId<HTMLInputElement>('rename-to').value.trim();
    try {
      const r = client.request('textDocument/rename', { ...at(ed.cursor()), newName });
      const edits: any[] = (r.changes[URI] ?? []).map((x: any) => ({ ...offsetOf(x.range), insert: x.newText }));
      ed.view.dispatch({ changes: edits });
      out.textContent = `Renamed ${edits.length} place${edits.length === 1 ? '' : 's'}.`;
    } catch (err) {
      out.textContent = (err as Error).message;
    }
  });

  // ------------------------------------------------------------ outline
  function renderOutline() {
    const syms: any[] = client.request('textDocument/documentSymbol', { textDocument: { uri: URI } }) ?? [];
    const item = (s: any): HTMLElement => {
      const b = h('button', { type: 'button', class: 'linkish mono' }, s.name);
      b.addEventListener('click', () => ed.select(offsetOf(s.selectionRange).from, offsetOf(s.selectionRange).to));
      return h('li', null, h('span', { class: 'sym-kind pixel-label' }, s.kind === 12 ? 'fn' : s.detail === 'parameter' ? 'param' : 'let'), ' ', b, h('span', { class: 'small muted' }, ` ${s.kind === 12 ? s.detail : ''}`), s.children?.length ? h('ul', null, ...s.children.map(item)) : '');
    };
    byId('outline').replaceChildren(syms.length ? h('ul', { class: 'outline' }, ...syms.map(item)) : h('p', { class: 'small muted' }, 'No functions or globals yet.'));
  }

  // ------------------------------------------------------------ programs
  const select = byId<HTMLSelectElement>('example');
  for (const p of PROGRAMS) select.append(h('option', { value: p.id }, p.title));
  select.addEventListener('change', () => {
    ed.set(PROGRAMS.find((p) => p.id === select.value)!.source);
    byId('editor-meta').textContent = '';
  });

  // Everything is ready: open the document (the server answers with its diagnostics).
  client.notify('textDocument/didOpen', { textDocument: { uri: URI, languageId: 'pane', version, text: ed.text() } });
  renderOutline();
  renderCursor();
  renderLog();
  mountThemeToggle(byId<HTMLButtonElement>('theme-toggle'));
  mountTour({
    steps: [
      { target: 'panel-editor', title: 'A Pane editor', text: 'Type, and a language server checks the program on every change. This one starts with mistakes on purpose: the parser keeps going past each one.' },
      { target: 'panel-problems', title: 'Problems', text: "Syntax errors, the compiler's own errors, and warnings for what would fail when the program runs, quoted in the VM's own words." },
      { target: 'panel-cursor', title: 'At the cursor', text: 'Hover, highlights and signature help follow the cursor. F12 goes to a definition; F2 renames, and refuses a rename that would change what another name means.' },
      { target: 'panel-messages', title: 'Every message', text: 'The Language Server Protocol, as JSON-RPC: what the editor asks and what the server answers. Open any message to read it.' },
      { target: 'panel-get', title: 'In your editor', text: 'The same server is a VS Code extension, and speaks LSP to any other editor.' },
    ],
    startButton: byId<HTMLButtonElement>('tour-start'),
    doneKey: 'glass-tools-tour-done',
  });
  Object.defineProperty(window, '__glass', { value: { client, editor: ed } });
}

start();
