import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vite';
import { glassPages } from '../glass-ui/vite/glass-pages.ts';
import { gradeHtml, type Grade } from './src/grade.ts';

const results = fileURLToPath(new URL('results.json', import.meta.url));
const vsix = fileURLToPath(new URL('generated/pane-language-1.0.0.vsix', import.meta.url));

/** Renders the recorded grade into the page at build time, and ships the VS Code extension beside it. */
function tools(): Plugin {
  return {
    name: 'tools-page',
    transformIndexHtml: {
      order: 'pre',
      handler: (html) => html.replace('<!-- tools:grade -->', gradeHtml(existsSync(results) ? (JSON.parse(readFileSync(results, 'utf8')) as Grade) : null)),
    },
    generateBundle() {
      if (!existsSync(vsix)) throw new Error('Build the extension first: node scripts/build-vsix.mjs');
      this.emitFile({ type: 'asset', fileName: 'pane-language-1.0.0.vsix', source: readFileSync(vsix) });
    },
  };
}

export default defineConfig({
  // Served from https://vincentwesley.github.io/glass-compiler/tools/
  base: '/glass-compiler/tools/',
  plugins: [glassPages(), tools()],
  build: {
    target: 'es2022',
    sourcemap: false,
    assetsInlineLimit: 0,
  },
});
