import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { expect, it } from 'vitest';
import { useSurface } from '@/stores/surface';
import { useDisk } from '@/stores/disk';
import ToolsSection from './ToolsSection.vue';

it('opens each disk tool and preserves the last choice when toggling the group in Files', async () => {
  const pinia = createPinia();
  setActivePinia(pinia);
  const surface = useSurface();
  const disk = useDisk();
  const host = document.createElement('div');
  const app = createVaporApp(ToolsSection);
  app.use(pinia);
  app.mount(host);
  const click = (label: string) => Array.from(host.querySelectorAll('button')).find(b => b.textContent?.trim() === label)!.click();
  for (const tool of disk.tools) {
    click(tool);
    await nextTick();
    expect(host.querySelector('[aria-current]')?.textContent?.trim()).toBe(tool);
  }
  surface.showFiles();
  host.querySelector<HTMLButtonElement>('[aria-expanded]')!.click();
  await nextTick();
  expect(surface.files).toBe(true);
  click('Disk Management');
  await nextTick();
  expect(surface.files).toBe(true);
  expect(disk.tool).toBe('Similar Media');
  click('Similar Media');
  expect(surface.disk).toBe(true);
  app.unmount();
});
