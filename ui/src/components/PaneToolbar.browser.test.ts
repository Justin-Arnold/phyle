import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { mockWindows } from '@tauri-apps/api/mocks';
import { useLibrary } from '@/stores/library';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import { FakeBackend } from '@/testing/fakeBackend';
import '@/theme/app.css';
import PaneView from './PaneView.vue';
import TitleBar from './TitleBar.vue';

const HOME = '/home/test';

let backend: FakeBackend;
let pinia: ReturnType<typeof createPinia>;
let unmount: () => void;

const toolbar = () => document.querySelector<HTMLElement>('[role=toolbar]');
const folderName = () => toolbar()?.querySelector('[data-window-drag]')?.textContent?.trim() ?? '';
const filter = () => document.querySelector<HTMLInputElement>('input[aria-label="Search this folder"]');
const activeBar = (pane: 'left' | 'right') =>
  document.querySelector(`section[aria-label="${pane === 'left' ? 'Left' : 'Right'} pane"] [data-active-bar]`);
const inPane = (pane: 'left' | 'right') => document.activeElement?.closest(`[data-pane=${pane}]`) !== null;

function mount(component: Parameters<typeof createVaporApp>[0], props: Record<string, unknown>, parent: HTMLElement) {
  const host = document.createElement('div');
  host.style.cssText = 'display:flex;flex-direction:column;min-width:0;min-height:0;flex:1';
  parent.append(host);
  const app = createVaporApp(component, props);
  app.use(pinia);
  app.mount(host);
  return () => {
    app.unmount();
    host.remove();
  };
}

beforeEach(async () => {
  backend = new FakeBackend({
    [`${HOME}/docs`]: { kind: 'directory' },
    [`${HOME}/docs/inner`]: { kind: 'directory' },
    [`${HOME}/file-a.txt`]: { content: 'a' },
    [`${HOME}/file-b.txt`]: { content: 'b' },
    [`${HOME}/notes.md`]: { content: '#' },
  });
  backend.install();
  // The title bar asks the window whether it's maximized.
  mockWindows('main');
  pinia = createPinia();
  setActivePinia(pinia);
  const root = document.createElement('div');
  root.style.cssText = 'display:flex;flex-direction:column;height:600px;width:1200px';
  document.body.append(root);
  const bar = document.createElement('div');
  const panes = document.createElement('div');
  panes.style.cssText = 'display:flex;flex:1;min-height:0';
  root.append(bar, panes);
  const unmounts = [
    mount(TitleBar, {}, bar),
    mount(PaneView, { paneId: 'left' }, panes),
    mount(PaneView, { paneId: 'right' }, panes),
  ];
  unmount = () => {
    unmounts.forEach((each) => each());
    root.remove();
  };
  await useLibrary().load();
  await usePane('left').open(HOME);
  await usePane('right').open(`${HOME}/docs`);
  await nextTick();
  useWorkspace().focusPane('left');
});

afterEach(() => {
  unmount();
  backend.uninstall();
});

describe('the toolbar', () => {
  it('acts on the active pane, and moves to the other pane when it’s activated', async () => {
    await expect.poll(folderName).toBe('test');
    expect(activeBar('left')?.classList).toContain('bg-accent');
    expect(activeBar('right')?.classList).not.toContain('bg-accent');

    await page.getByRole('button', { name: 'Show as a grid' }).click();
    expect(usePane('left').view).toBe('grid');
    expect(usePane('right').view).toBe('list');
    // The button hands the keyboard back to the pane.
    expect(inPane('left')).toBe(true);

    useWorkspace().focusPane('right');
    await expect.poll(folderName).toBe('docs');
    expect(activeBar('right')?.classList).toContain('bg-accent');
    expect(activeBar('left')?.classList).not.toContain('bg-accent');
    await expect.element(page.getByRole('button', { name: 'Show as a list' })).toHaveAttribute('aria-pressed', 'true');
    await expect.element(page.getByRole('button', { name: 'Back' })).toBeDisabled();

    await usePane('right').open(`${HOME}/docs/inner`);
    await page.getByRole('button', { name: 'Back' }).click();
    await expect.poll(() => usePane('right').location).toBe(`${HOME}/docs`);
    expect(usePane('left').location).toBe(HOME);
  });

  it('filters each pane by its own text, reached with Ctrl+F', async () => {
    await userEvent.keyboard('{Control>}f{/Control}');
    await expect.poll(() => document.activeElement).toBe(filter());
    await userEvent.keyboard('file');
    expect(usePane('left').query).toBe('file');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => inPane('left')).toBe(true);

    useWorkspace().focusPane('right');
    await expect.poll(() => filter()?.value).toBe('');
    useWorkspace().focusPane('left');
    await expect.poll(() => filter()?.value).toBe('file');

    filter()?.focus();
    await userEvent.keyboard('{Escape}');
    expect(usePane('left').query).toBe('');
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => inPane('left')).toBe(true);
  });

  it('stars the folder as a favourite, and takes the star off', async () => {
    await page.getByRole('button', { name: 'Add to Favorites' }).click();
    await expect.poll(() => backend.favorites.map((each) => each.path)).toEqual([HOME]);
    await expect.element(page.getByRole('button', { name: 'Remove from Favorites' })).toBeInTheDocument();
    await page.getByRole('button', { name: 'Remove from Favorites' }).click();
    await expect.poll(() => backend.favorites.length).toBe(0);
  });

  it('sorts the active pane from its menu', async () => {
    await page.getByRole('button', { name: 'Sort by Name' }).click();
    await page.getByRole('menuitemradio', { name: 'Size' }).click();
    expect(usePane('left').sortKey).toBe('size');
    await expect.element(page.getByRole('button', { name: 'Sort by Size' })).toBeInTheDocument();
    expect(usePane('right').sortKey).toBe('name');
  });
});
