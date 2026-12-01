// The playground's editor: CodeMirror in a shadow root (so its styles pass the
// page's strict CSP, as in Glass Compiler), coloured by Pane's own lexer, with
// the server's diagnostics and highlights painted on.
import { EditorState, RangeSetBuilder, StateEffect, StateField, type Extension } from '@codemirror/state';
import { Decoration, EditorView, drawSelection, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers, type DecorationSet } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { lex } from '../../compiler/src/lang/lexer';
import { tokenCategory } from '../../compiler/src/lang/token';

const setMarks = StateEffect.define<DecorationSet>();
const setTokens = StateEffect.define<DecorationSet>();
const field = (effect: typeof setMarks) =>
  StateField.define<DecorationSet>({
    create: () => Decoration.none,
    update(value, tr) {
      for (const e of tr.effects) if (e.is(effect)) return e.value;
      return value.map(tr.changes);
    },
    provide: (f) => EditorView.decorations.from(f),
  });
const markField = field(setMarks);
const tokenField = field(setTokens);

const theme = EditorView.theme(
  {
    '&': { height: '100%', color: 'var(--ink)', backgroundColor: 'transparent', fontSize: '14px' },
    '&.cm-focused': { outline: '2px solid var(--peach)', outlineOffset: '-2px' },
    '.cm-scroller': { fontFamily: 'var(--font-mono)', lineHeight: '1.6' },
    '.cm-content': { caretColor: 'var(--accent)', padding: '6px 0' },
    '.cm-gutters': { backgroundColor: 'var(--surface)', borderRight: '1px solid var(--line)', color: 'var(--ink-faint)' },
    '.cm-activeLine': { backgroundColor: 'rgba(127, 127, 127, 0.07)' },
    '.cm-activeLineGutter': { backgroundColor: 'var(--surface-2)', color: 'var(--ink)' },
    '.cm-cursor, .cm-dropCursor': { borderLeft: '2px solid var(--accent)' },
    '&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground': { backgroundColor: 'rgba(169, 150, 224, 0.35)' },
    '.tok-keyword': { color: 'var(--c-keyword)', fontWeight: '700' },
    '.tok-literal': { color: 'var(--c-literal)' },
    '.tok-string': { color: 'var(--c-string)' },
    '.tok-name': { color: 'var(--c-name)' },
    '.tok-operator': { color: 'var(--c-operator)', fontWeight: '700' },
    '.tok-punct': { color: 'var(--c-punct)' },
    '.tok-comment': { color: 'var(--ink-faint)', fontStyle: 'italic' },
    '.cm-diag-error': { textDecoration: 'wavy underline var(--bad)', textDecorationSkipInk: 'none', textUnderlineOffset: '3px' },
    '.cm-diag-warning': { textDecoration: 'wavy underline var(--peach)', textDecorationSkipInk: 'none', textUnderlineOffset: '3px' },
    '.cm-diag-hint': { opacity: '0.6', textDecoration: 'underline dotted var(--ink-faint)' },
    '.cm-hl-read': { backgroundColor: 'var(--accent-soft)' },
    '.cm-hl-write': { backgroundColor: 'var(--lav-soft)', outline: '1px solid var(--lav)' },
  },
  { dark: true },
);

export interface Mark {
  from: number;
  to: number;
  cls: string;
}

export interface Editor {
  view: EditorView;
  text(): string;
  set(text: string): void;
  cursor(): number;
  select(from: number, to?: number): void;
  marks(list: Mark[]): void;
  replaceAll(text: string): void;
}

export function createEditor(parent: HTMLElement, initial: string, on: { change: (text: string, change: { from: number; to: number; insert: string } | null) => void; cursor: (offset: number) => void; keys: Record<string, () => boolean> }): Editor {
  let lastChange: { from: number; to: number; insert: string } | null = null;
  const extensions: Extension[] = [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightActiveLine(),
    history(),
    drawSelection(),
    keymap.of([...Object.entries(on.keys).map(([key, run]) => ({ key, run, preventDefault: true })), ...defaultKeymap, ...historyKeymap, indentWithTab]),
    tokenField,
    markField,
    theme,
    EditorState.tabSize.of(2),
    EditorView.contentAttributes.of({ 'aria-label': 'Pane source code', tabindex: '0', spellcheck: 'false', autocapitalize: 'off', autocorrect: 'off' }),
    EditorView.updateListener.of((u) => {
      if (u.docChanged) {
        // One edit is sent to the server as an incremental change; several as the whole text.
        lastChange = null;
        let n = 0;
        u.changes.iterChanges((fromA, toA, _fromB, _toB, ins) => {
          n++;
          lastChange = { from: fromA, to: toA, insert: ins.toString() };
        });
        if (n !== 1 || u.transactions.length !== 1) lastChange = null;
        paintTokens(u.state.doc.toString());
        on.change(u.state.doc.toString(), lastChange);
      }
      if (u.selectionSet || u.docChanged) {
        const head = u.state.selection.main.head;
        queueMicrotask(() => on.cursor(head));
      }
    }),
  ];
  const shadow = parent.attachShadow({ mode: 'open' });
  const mount = document.createElement('div');
  mount.style.height = '100%';
  shadow.append(mount);
  const view = new EditorView({ parent: mount, root: shadow, state: EditorState.create({ doc: initial, extensions }) });

  function paintTokens(text: string) {
    const { tokens } = lex(text);
    const b = new RangeSetBuilder<Decoration>();
    let at = 0;
    const comment = (from: number, to: number) => {
      const gap = text.slice(from, to);
      for (let i = gap.indexOf('#'); i >= 0; i = gap.indexOf('#', i + 1)) {
        const end = gap.indexOf('\n', i) < 0 ? gap.length : gap.indexOf('\n', i);
        b.add(from + i, from + end, Decoration.mark({ class: 'tok-comment' }));
        i = end;
      }
    };
    for (const t of tokens) {
      comment(at, t.span.start);
      if (t.kind !== 'EOF' && t.span.end > t.span.start) b.add(t.span.start, t.span.end, Decoration.mark({ class: `tok-${tokenCategory(t.kind)}` }));
      at = t.span.end;
    }
    view.dispatch({ effects: setTokens.of(b.finish()) });
  }
  paintTokens(initial);

  return {
    view,
    text: () => view.state.doc.toString(),
    set(text) {
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, selection: { anchor: 0 } });
    },
    cursor: () => view.state.selection.main.head,
    select(from, to = from) {
      // The cursor (head) at the start, so hover describes what was selected.
      const len = view.state.doc.length;
      view.dispatch({ selection: { anchor: Math.min(to, len), head: Math.min(from, len) }, scrollIntoView: true });
      view.focus();
    },
    marks(list) {
      const len = view.state.doc.length;
      const sorted = list
        .map((m) => ({ ...m, from: Math.min(m.from, len), to: Math.min(m.to, len) }))
        .map((m) => (m.from === m.to ? (m.to < len ? { ...m, to: m.to + 1 } : m.from > 0 ? { ...m, from: m.from - 1 } : m) : m))
        .filter((m) => m.from < m.to)
        .sort((a, b) => a.from - b.from || a.to - b.to);
      const b = new RangeSetBuilder<Decoration>();
      for (const m of sorted) b.add(m.from, m.to, Decoration.mark({ class: m.cls }));
      view.dispatch({ effects: setMarks.of(b.finish()) });
    },
    replaceAll(text) {
      const head = view.state.selection.main.head;
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, selection: { anchor: Math.min(head, text.length) } });
    },
  };
}
