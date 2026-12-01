# Glass Language Tools

**What an editor knows about a program, made to be looked through.** A
language server for Pane, the language of
[Glass Compiler](https://vincentwesley.github.io/glass-compiler/), written over
the Language Server Protocol by hand, with no libraries:

- errors as you type: syntax (the parser keeps going past each mistake), the
  compiler's own compile-time errors, and warnings for what will fail when the
  program runs, in the VM's own words;
- hover with doc comments, go to definition, find references, highlights;
- rename, refused if it would change what another name means;
- an outline, completion, signature help, folding and formatting.

**Try it:** https://vincentwesley.github.io/glass-compiler/tools/ (the
playground shows every LSP message the editor and the server exchange).

![Glass Language Tools: a Pane program with mistakes, its problems, the hover for a function and the outline](../../docs/screenshots/tools-desktop-dark.png)

## In your editor

- **VS Code:** download `pane-language-1.0.0.vsix` from the playground page (or
  build it: `npm run vsix -w @glass/tools`), then **Extensions: Install from
  VSIX…**.
- **Anything else that speaks LSP:** `npm run server -w @glass/tools`, then run
  `node packages/tools/generated/pane-language-server.cjs --stdio` for `.pane`
  files.

## Graded by known answers

32 scripted LSP sessions (`tests/lsp/cases.mjs`) are run against the bundled
server over stdio, and every message it sends back, and its exit code, must
equal the recorded answer (`tests/lsp/expected.json`, checked by hand):
**32 / 32 pass**. `npm run grade -w @glass/tools` runs them;
`node scripts/grade.mjs --record` re-records them (then review the diff).

## Layout

- `src/service/`: `syntax.ts` (the resilient parser), `resolve.ts` (names and
  scopes, by the compiler's rules), `format.ts`, and `index.ts` (the
  language service: offsets in, answers out).
- `src/lsp/`: `server.ts` (LSP over JSON-RPC, transport-free), `stdio.ts`,
  `main.ts`.
- `vscode/`: the extension (`src/extension.ts`, a small LSP client), its
  manifest, the Pane grammar and language configuration.
- `scripts/`: `build-server.mjs`, `build-vsix.mjs` (with `zip.mjs`) and
  `grade.mjs`.
- `src/main.ts` and friends: the playground.

Design notes: [docs/DECISIONS.md](../../docs/DECISIONS.md) S31.

## Licence and credits

MIT, copyright (c) 2026 Vin's Atelier (Vincent Wesley). Designed and built by
Vin, Vin's Atelier. The editor is CodeMirror (MIT). See
[THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md). The logo (by
@portus_workstation / @wason25_pz) and the credits-card art are all rights
reserved; see [NOTICE.md](../../NOTICE.md). Provided as is, no warranty.
