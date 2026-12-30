import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';
import vue from '@vitejs/plugin-vue';
import tailwindcss from '@tailwindcss/vite';
import { playwright } from '@vitest/browser-playwright';

// Component tests, which run in a real WebKit (Playwright's), the engine
// closest to the WebKitGTK webview Phyle runs in.
export default defineConfig({
  root: fileURLToPath(new URL('.', import.meta.url)),
  plugins: [vue(), tailwindcss()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  // Prebundle the app's webview and lazy preview libraries so Vite doesn't
  // reload other tests when it first encounters these imports.
  optimizeDeps: {
    include: ['@tauri-apps/api/webview', 'highlight.js', 'pdfjs-dist'],
  },
  test: {
    include: ['src/**/*.browser.test.ts'],
    browser: {
      enabled: true,
      headless: true,
      provider: playwright(),
      instances: [{ browser: 'webkit' }],
      // A desktop-sized window, so both panes and the sidebar are on screen.
      viewport: { width: 1280, height: 800 },
    },
  },
});
