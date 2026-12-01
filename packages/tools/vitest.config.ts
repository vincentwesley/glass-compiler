import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  test: {
    include: ['tests/unit/**/*.test.ts'],
    environment: 'node',
    // The extension's tests use a stand-in for the VS Code API.
    alias: { vscode: fileURLToPath(new URL('tests/unit/fake-vscode.ts', import.meta.url)) },
  },
});
