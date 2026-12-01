#!/usr/bin/env node
// Bundles the LSP server into one CommonJS file editors can run with Node:
//   node generated/pane-language-server.cjs --stdio
import { execFileSync } from 'node:child_process';
import { join, resolve } from 'node:path';

const pkg = resolve(import.meta.dirname, '..');
const root = resolve(pkg, '../..');
execFileSync(join(root, 'node_modules/.bin/rolldown'), [join(pkg, 'src/lsp/main.ts'), '--format', 'cjs', '--platform', 'node', '-o', join(pkg, 'generated/pane-language-server.cjs')], { cwd: pkg, stdio: ['ignore', 'ignore', 'inherit'] });
console.log('built generated/pane-language-server.cjs');
