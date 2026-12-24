import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { mockWindows } from '@tauri-apps/api/mocks';
import { preventWebHistory } from '@/interaction/history';
import { useLayout } from '@/stores/layout';
import { useLibrary } from '@/stores/library';
import { usePane } from '@/stores/pane';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';
import { FakeBackend } from '@/testing/fakeBackend';
import '@/theme/app.css';
import PaneView from './PaneView.vue';
import TitleBar from './TitleBar.vue';

const HOME = '/home/test';
const LONG_FOLDER = 'A folder with a name that will need to be shortened in the toolbar';

let backend: FakeBackend;
let pinia: ReturnType<typeof createPinia>;
let unmount: () => void;

const toolbar = () => document.querySelector<HTMLElement>('[role=toolbar]');
const folderName = () => toolbar()?.querySelector('[data-window-drag]')?.textContent?.trim() ?? '';
const filter = () => document.querySelector<HTMLInputElement>('input[aria-label="Search this folder"]');
const activeBar = (pane: 'left' | 'right') =>
  document.querySelector(`section[aria-label="${pane === 'left' ? 'Left' : 'Right'} pane"] [data-active-bar]`);
const actions = () => page.getByRole('button', { name: 'Folder actions' });
const searchField = () => page.getByRole('searchbox', { name: 'Search this folder' });

async function narrowBar() {
  useLayout().setSidebarWidth(420);
  useSettings().update({ windowButtonStyle: 'windows', windowButtons: 'all', windowControls: 'right' });
  const bar = document.querySelector('header')!;
  bar.style.width = '960px';
  await expect.element(actions()).toBeVisible();
  return bar;
}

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
    [`${HOME}/Media`]: { kind: 'directory' },
    [`${HOME}/${LONG_FOLDER}`]: { kind: 'directory' },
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
  it('uses the same link in the full toolbar and compact Folder actions', async () => {
    const link = page.getByRole('button', { name: 'Browse in step' });
    await link.click();
    await expect.element(link).toHaveAttribute('aria-pressed', 'true');
    await usePane('left').open(`${HOME}/Media`);
    await expect.element(page.getByRole('button', { name: /waiting for a match/ })).toBeVisible();
    await narrowBar();
    await actions().click();
    const toggle = page.getByRole('menuitemcheckbox', { name: /Browse in step/ });
    await expect.element(toggle).toHaveAttribute('aria-checked', 'true');
    await toggle.click();
    expect(useWorkspace().browsingInStep).toBe(false);
    await expect.element(searchField()).toBeVisible();
  });

  it('counts rapid side button presses from the pending history entry', async () => {
    const left = usePane('left');
    await left.open(`${HOME}/docs`);
    await left.open(`${HOME}/docs/inner`);
    const pane = document.querySelector('[data-history-pane=left]')!;
    const press = (button: number) => pane.dispatchEvent(new MouseEvent('mousedown', { button, bubbles: true }));
    press(3);
    press(3);
    await expect.poll(() => left.location).toBe(HOME);
    press(4);
    press(4);
    press(3);
    await expect.poll(() => left.location).toBe(`${HOME}/docs`);
    expect(left.history?.index).toBe(1);
    await left.open(HOME);
    press(3);
    press(3);
    await expect.poll(() => left.history?.index).toBe(0);
  });

  it('keeps widths on their own side across swaps, narrowing and widening', async () => {
    const side = (id: string) => document.querySelector<HTMLElement>(`[data-history-pane="${id}"]`)!;
    const handle = (id: string, column: string) => side(id).querySelector<HTMLElement>(`[aria-label="${column} column width"]`);
    await expect.poll(() => handle('right', 'Modified')).not.toBeNull();
    handle('right', 'Modified')!.focus();
    await userEvent.keyboard('{Shift>}{ArrowLeft}{/Shift}');
    const saved = useSettings().settings.columnWidths;
    expect(saved.right.modified).toBe(162);
    expect(saved.left.modified).toBe(126);
    useWorkspace().swapPanes();
    await expect.poll(() => handle('right', 'Modified')?.getAttribute('aria-valuenow')).toBe('162');
    const pane = side('right');
    pane.style.width = '325px';
    await expect.poll(() => handle('right', 'Modified')).toBeNull();
    expect(handle('right', 'Size')).not.toBeNull();
    expect(handle('left', 'Modified')).not.toBeNull();
    pane.style.width = '250px';
    await expect.poll(() => handle('right', 'Size')).toBeNull();
    expect(pane.querySelector<HTMLElement>('[role=option] .truncate')!.clientWidth).toBeGreaterThan(100);
    pane.style.width = '';
    await expect.poll(() => handle('right', 'Modified')?.getAttribute('aria-valuenow')).toBe('162');
    expect(useSettings().settings.columnWidths).toEqual(saved);
    handle('right', 'Modified')?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    expect(useSettings().settings.columnWidths.right.modified).toBe(126);
  });

  it('navigates the hovered tab without changing the source selection or focus', async () => {
    const left = usePane('left');
    const right = usePane('right');
    await right.open(`${HOME}/docs/inner`);
    await right.open(HOME);
    await userEvent.keyboard('{Control>}a{/Control}');
    const selected = left.selectedPaths;
    expect(selected.length).toBeGreaterThan(1);
    const row = document.querySelector<HTMLElement>('[data-pane=right] [role=option]')!;
    const press = new MouseEvent('mousedown', { button: 3, bubbles: true, cancelable: true });
    row.dispatchEvent(new PointerEvent('pointerdown', { button: 3, bubbles: true }));
    row.dispatchEvent(press);
    row.dispatchEvent(new MouseEvent('mousedown', { button: 3, detail: 2, bubbles: true }));
    expect(press.defaultPrevented).toBe(true);
    await expect.poll(() => right.location).toBe(`${HOME}/docs/inner`);
    await expect.poll(() => right.canGoForward).toBe(true);
    const rightPane = document.querySelector('[data-history-pane=right]')!;
    const forward = () => rightPane.dispatchEvent(new MouseEvent('mousedown', { button: 4, bubbles: true }));
    forward();
    await expect.poll(() => right.location).toBe(HOME);
    await expect.poll(() => right.canGoForward).toBe(false);
    forward();
    const release = new MouseEvent('mouseup', { button: 3, cancelable: true });
    preventWebHistory(release);
    expect(release.defaultPrevented).toBe(true);
    expect(right.loading).toBe(false);
    expect(inPane('left')).toBe(true);
    expect(useWorkspace().activePane).toBe('left');
    expect(left.selectedPaths).toEqual(selected);
  });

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

  it('keeps the sidebar divider aligned and the active view accessible at minimum width', async () => {
    await usePane('left').open(`${HOME}/Media`);
    const bar = await narrowBar();
    const title = toolbar()!.querySelector<HTMLElement>('[data-window-drag]')!;
    expect(title.textContent).toBe('Media');
    expect(title.scrollWidth).toBeLessThanOrEqual(title.clientWidth);
    await usePane('left').open(`${HOME}/${LONG_FOLDER}`);
    const divider = bar.querySelector('[data-bar-start] > [data-bar-divider]')!;
    const edge = () => divider.getBoundingClientRect().right - bar.getBoundingClientRect().left;
    expect(edge()).toBe(420);
    expect(folderName()).toBe(LONG_FOLDER);
    expect(toolbar()!.scrollWidth).toBeLessThanOrEqual(toolbar()!.clientWidth);
    expect(bar.querySelector('[data-bar-space]')!.getBoundingClientRect().width).toBeGreaterThan(0);
    await expect.element(searchField()).toBeVisible();
    const grid = page.getByRole('button', { name: 'Show as a grid' });
    await expect.element(grid).not.toBeInTheDocument();
    await actions().click();
    await expect.element(page.getByRole('menuitemradio', { name: 'List' })).toHaveAttribute('aria-checked', 'true');
    await page.getByRole('menuitemradio', { name: 'Grid' }).click();
    await expect.poll(() => inPane('left')).toBe(true);
    expect(usePane('left').view).toBe('grid');
    expect(usePane('right').view).toBe('list');
    bar.style.width = '1280px';
    await expect.element(grid).toHaveAttribute('aria-pressed', 'true');
    await expect.element(actions()).not.toBeInTheDocument();
    expect(edge()).toBe(420);
  });

  it('keeps Search clear of Settings when desktop scaling leaves less space', async () => {
    await usePane('left').open(`${HOME}/Media`);
    const bar = await narrowBar();
    // A 960px native window at 100 DPI has about 922 CSS pixels in WebKitGTK.
    bar.style.width = '922px';
    const title = toolbar()!.querySelector<HTMLElement>('[data-window-drag]')!;
    const search = filter()!.closest('label')!;
    await expect.poll(() => search.getBoundingClientRect().right)
      .toBeLessThanOrEqual(toolbar()!.getBoundingClientRect().right);
    expect(title.scrollWidth).toBeLessThanOrEqual(title.clientWidth);
    await expect.element(searchField()).toBeVisible();
    await expect.element(actions()).toBeVisible();
  });

  it('shares sorting, hidden files and favourites with the compact menu', async () => {
    await narrowBar();
    useWorkspace().focusPane('right');
    const sort = page.getByRole('menuitem', { name: /Sort by/ });
    await actions().click();
    await sort.click();
    await page.getByRole('menuitemradio', { name: 'Size' }).click();
    expect(usePane('right').sortKey).toBe('size');
    expect(usePane('left').sortKey).toBe('name');
    await actions().click();
    await expect.element(sort).toMatchTextContent(/Size/);
    await sort.click();
    await page.getByRole('menuitemcheckbox', { name: 'Reverse order' }).click();
    expect(usePane('right').sortDirection).toBe('desc');
    await actions().click();
    await sort.click();
    await page.getByRole('menuitemcheckbox', { name: /Hidden files/ }).click();
    expect(usePane('right').showHidden).toBe(true);
    await actions().click();
    await page.getByRole('menuitem', { name: 'Add to Favorites' }).click();
    await expect.poll(() => backend.favorites.map((each) => each.path)).toEqual([`${HOME}/docs`]);
    await actions().click();
    await page.getByRole('menuitem', { name: 'Remove from Favorites' }).click();
    await expect.poll(() => backend.favorites.length).toBe(0);
  });

  it('keeps Search visible across resizes, pane changes and clearing the filter', async () => {
    const bar = await narrowBar();
    await expect.element(searchField()).toBeVisible();
    await searchField().click();
    await expect.poll(() => document.activeElement).toBe(filter());
    await userEvent.keyboard('file');
    expect(toolbar()!.scrollWidth).toBeLessThanOrEqual(toolbar()!.clientWidth);
    bar.style.width = '1280px';
    await expect.element(actions()).not.toBeInTheDocument();
    expect(document.activeElement).toBe(filter());
    await userEvent.keyboard('{Enter}');
    bar.style.width = '960px';
    await expect.element(actions()).toBeVisible();
    expect(filter()?.value).toBe('file');
    expect(filter()?.clientWidth).toBeGreaterThan(0);
    useWorkspace().focusPane('right');
    await expect.element(searchField()).toHaveValue('');
    useWorkspace().focusPane('left');
    await userEvent.keyboard('{Control>}f{/Control}');
    await expect.poll(() => document.activeElement).toBe(filter());
    await userEvent.keyboard('{Escape}{Escape}');
    await expect.element(searchField()).toBeVisible();
    expect(usePane('left').query).toBe('');
    expect(inPane('left')).toBe(true);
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
