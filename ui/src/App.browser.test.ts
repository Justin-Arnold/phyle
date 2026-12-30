import { expect, it } from 'vitest';
import { page } from 'vitest/browser';
import { createPinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { mockWindows } from '@tauri-apps/api/mocks';
import { useLayout } from '@/stores/layout';
import { usePane } from '@/stores/pane';
import { FakeBackend } from '@/testing/fakeBackend';
import '@/theme/app.css';
import App from './App.vue';

it('keeps both filenames readable beside the sidebar and Info at the minimum window size', async () => {
  const backend = new FakeBackend({ '/home/test/notes.txt': { content: 'notes' } });
  backend.install();
  mockWindows('main');
  const host = document.createElement('div');
  document.body.append(host);
  const app = createVaporApp(App);
  app.use(createPinia());
  try {
    await page.viewport(1280, 820);
    app.mount(host);
    await expect.poll(() => usePane('left').location).toBe('/home/test');
    useLayout().set({ sidebarVisible: true, previewVisible: true });
    await usePane('right').open('/home/test');
    await nextTick();
    const layout = useLayout();
    const sidebar = host.querySelector<HTMLElement>('main > div > aside')!;
    const preview = host.querySelector<HTMLElement>('aside[aria-label=Preview]')!;
    for (const [width, height] of [[1280, 820], [960, 640], [1280, 820]] as const) {
      await page.viewport(width, height);
      expect(sidebar.clientWidth).toBeGreaterThanOrEqual(280);
      expect(preview.clientWidth).toBeGreaterThanOrEqual(280);
      expect(preview.getBoundingClientRect().right).toBeLessThanOrEqual(width);
      if (width === 1280) {
        expect(sidebar.clientWidth).toBe(layout.sidebarWidth);
        expect(preview.clientWidth).toBe(layout.previewWidth);
      }
      for (const side of ['left', 'right']) {
        const row = () => host.querySelector<HTMLElement>('[data-pane=' + side + '] [role=option] .truncate');
        await expect.poll(() => row()?.textContent?.trim()).toBe('notes.txt');
        await expect.poll(() => row()!.clientWidth >= row()!.scrollWidth).toBe(true);
        expect(row()!.clientWidth).toBeGreaterThan(0);
      }
    }
  } finally {
    app.unmount();
    host.remove();
    backend.uninstall();
  }
});
