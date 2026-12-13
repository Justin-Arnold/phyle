import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';

// Tests of the new interface's plain-TypeScript logic, which run in Node.
export default defineConfig({
  root: fileURLToPath(new URL('.', import.meta.url)),
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  test: {
    include: ['src/**/*.test.ts'],
    // Component tests run in WebKit; see vitest.browser.config.js.
    exclude: ['src/**/*.browser.test.ts'],
    environment: 'node',
  },
});
