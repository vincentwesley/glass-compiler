import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vitest/config';
import { glassPages } from '../glass-ui/vite/glass-pages.ts';
import { gradeHtml, type Grade } from './src/grade.ts';

const results = fileURLToPath(new URL('results.json', import.meta.url));

/** Renders the recorded grade into the page at build time. */
function recordedGrade(): Plugin {
  return {
    name: 'console-grade',
    transformIndexHtml: {
      order: 'pre',
      handler: (html) => html.replace('<!-- console:grade -->', gradeHtml(existsSync(results) ? (JSON.parse(readFileSync(results, 'utf8')) as Grade) : null)),
    },
  };
}

export default defineConfig({
  // Served from https://vincentwesley.github.io/glass-compiler/console/
  base: '/glass-compiler/console/',
  plugins: [glassPages({ extraPublic: fileURLToPath(new URL('public', import.meta.url)) }), recordedGrade()],
  build: {
    target: 'es2022',
    sourcemap: false,
    assetsInlineLimit: 0,
  },
  test: {
    include: ['tests/unit/**/*.test.ts'],
    environment: 'node',
  },
});
