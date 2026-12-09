import { fileURLToPath } from 'node:url';
import vue from 'eslint-plugin-vue';
import tseslint from 'typescript-eslint';
import tailwind from 'eslint-plugin-better-tailwindcss';

const stylesheet = fileURLToPath(new URL('./src/theme/app.css', import.meta.url));

// What Vapor components can't use. Vapor compiles templates to direct DOM
// updates and has no component instance or Options API.
const vaporRules = {
  'vue/component-api-style': ['error', ['script-setup']],
  'no-restricted-imports': [
    'error',
    {
      paths: [
        {
          name: 'vue',
          importNames: ['getCurrentInstance'],
          message: 'getCurrentInstance returns null in Vapor components.',
        },
      ],
    },
  ],
  'no-restricted-syntax': [
    'error',
    {
      selector: "MemberExpression[property.name='globalProperties']",
      message: 'Vapor apps have no globalProperties; provide the value instead.',
    },
  ],
  'vue/no-restricted-syntax': [
    'error',
    {
      selector: "VDirectiveKey > VIdentifier[name='memo']",
      message: 'v-memo is not supported in Vapor components.',
    },
  ],
};

// Sizes and colours come from the token scale, never from arbitrary values.
// State variants such as data-[state=open]: are allowed.
const tokenRules = {
  'better-tailwindcss/no-unknown-classes': 'error',
  'better-tailwindcss/no-conflicting-classes': 'error',
  'better-tailwindcss/no-restricted-classes': [
    'error',
    {
      restrict: [
        {
          pattern: '(^|:)[^:\\[]+-\\[[^\\]]+\\]$',
          message: 'Use a token rather than an arbitrary value.',
        },
        {
          pattern: '(^|:)\\[[^\\]]+\\]$',
          message: 'Use a token rather than an arbitrary property.',
        },
      ],
    },
  ],
};

export default tseslint.config(
  { ignores: ['src/api/bindings.ts'] },
  tseslint.configs.recommended,
  vue.configs['flat/recommended'],
  {
    files: ['**/*.vue'],
    languageOptions: {
      parserOptions: {
        parser: tseslint.parser,
        extraFileExtensions: ['.vue'],
      },
    },
  },
  {
    files: ['src/**/*.{ts,vue}'],
    plugins: { 'better-tailwindcss': tailwind },
    settings: { 'better-tailwindcss': { entryPoint: stylesheet } },
    rules: { ...vaporRules, ...tokenRules },
  },
  {
    // The interface runs in the webview; only its tests run in Node.
    files: ['src/**/*.{ts,vue}'],
    ignores: ['src/**/*.test.ts'],
    rules: {
      'no-restricted-imports': [
        'error',
        {
          paths: vaporRules['no-restricted-imports'][1].paths,
          patterns: [{ group: ['node:*'], message: 'The interface runs in the webview, not in Node.' }],
        },
      ],
    },
  },
);
