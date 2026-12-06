import js from '@eslint/js';
import globals from 'globals';
import pluginVue from 'eslint-plugin-vue';
import tseslint from 'typescript-eslint';

export default tseslint.config(
  {
    ignores: ['dist/**', 'src/generated/**'],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  ...pluginVue.configs['flat/recommended'],
  {
    files: ['**/*.ts', '**/*.vue'],
    languageOptions: {
      ecmaVersion: 2022,
      sourceType: 'module',
      globals: {
        ...globals.browser,
        ...globals.node,
      },
      parserOptions: {
        parser: tseslint.parser,
      },
    },
    rules: {
      'max-depth': ['error', 1],
      'complexity': ['error', 8],
      'max-lines-per-function': ['error', { max: 45, skipBlankLines: true, skipComments: true }],
      'no-continue': 'error',
      'no-labels': 'error',
      'no-restricted-syntax': [
        'error',
        {
          selector: 'BreakStatement',
          message: 'break is forbidden; use pure array combinators, early return, or step functions.',
        },
      ],
      'no-param-reassign': ['error', { props: true }],
      'no-restricted-properties': [
        'error',
        {
          object: 'Date',
          property: 'now',
          message: 'Read current time via the injected Clock interface (SystemClock / FakeClock).',
        },
        {
          object: 'performance',
          property: 'now',
          message: 'Read current time via the injected Clock interface (SystemClock / FakeClock).',
        },
      ],
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/explicit-function-return-type': ['error', { allowExpressions: true }],
      'vue/max-attributes-per-line': 'off',
      'vue/singleline-html-element-content-newline': 'off',
    },
  },
  {
    files: ['src/clock.ts'],
    rules: {
      'no-restricted-properties': 'off',
    },
  },
  {
    files: ['tests/**/*.test.ts'],
    rules: {
      'max-lines-per-function': 'off',
    },
  },
);
