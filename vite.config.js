import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';
import tailwindcss from '@tailwindcss/vite';

const host = process.env.TAURI_DEV_HOST;

// Two pages share one build while the new interface is written: the current
// one at `index.html`, and the new one at `ui/index.html`. Only the new one's
// stylesheet uses Tailwind, so the plugin leaves the current one alone.
const pages = {
  main: fileURLToPath(new URL('./index.html', import.meta.url)),
  ui: fileURLToPath(new URL('./ui/index.html', import.meta.url)),
};

export default defineConfig({
  plugins: [vue(), tailwindcss()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./ui/src', import.meta.url)),
    },
  },
  clearScreen: false,
  build: {
    rolldownOptions: {
      input: pages,
    },
  },
  optimizeDeps: {
    entries: ['index.html', 'ui/index.html'],
  },
  server: {
    port: 1422,
    strictPort: true,
    host: host || '127.0.0.1',
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
});
