import js from '@eslint/js';
import globals from 'globals';
import tseslint from 'typescript-eslint';

export default tseslint.config(
  { ignores: ['vendor/', '.claude/', 'packages/wasm/spec/', 'packages/wasm/threads/', 'packages/wasm/generated/', 'packages/tools/generated/', '**/dist/', '_site/', '**/node_modules/', '**/coverage/', '**/test-results/', '**/playwright-report/', '**/target/', '**/pkg/'] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    languageOptions: {
      ecmaVersion: 2022,
      sourceType: 'module',
      globals: { ...globals.browser, ...globals.node },
    },
    rules: {
      '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_' }],
      'no-eval': 'error',
      'no-implied-eval': 'error',
      'no-new-func': 'error',
      eqeqeq: ['error', 'always'],
    },
  },
);
