import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vitest/config';
import { glassPages } from '../glass-ui/vite/glass-pages.ts';
import { gameBoyGradeHtml, gradeHtml, type Grade } from './src/grade.ts';

const results = fileURLToPath(new URL('results.json', import.meta.url));

/** Renders the recorded grade into the page at build time. */
function recordedGrade(): Plugin {
  return {
    name: 'console-grade',
    transformIndexHtml: {
      order: 'pre',
      handler: (html) => {
        const g = existsSync(results) ? (JSON.parse(readFileSync(results, 'utf8')) as Grade) : null;
        return html.replace('<!-- console:grade -->', gradeHtml(g)).replace('<!-- gameboy:grade -->', gameBoyGradeHtml(g));
      },
    },
  };
}

export default defineConfig({
  // Served from https://vincentwesley.github.io/glass-compiler/console/
  base: '/glass-compiler/console/',
  plugins: [glassPages({ extraPublic: fileURLToPath(new URL('public', import.meta.url)) }), recordedGrade()],
  build: {
    rollupOptions: {
      input: {
        chip8: fileURLToPath(new URL('index.html', import.meta.url)),
        gameboy: fileURLToPath(new URL('gameboy/index.html', import.meta.url)),
      },
    },
    target: 'es2022',
    sourcemap: false,
    assetsInlineLimit: 0,
  },
  test: {
    include: ['tests/unit/**/*.test.ts'],
    environment: 'node',
  },
});
