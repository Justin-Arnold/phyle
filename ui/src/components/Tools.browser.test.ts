import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { parseLocation } from '@/model/paths';
import { usePane } from '@/stores/pane';
import { useSearch } from '@/stores/search';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';
import { useHelp } from '@/stores/help';
import { useLayout } from '@/stores/layout';
import { FakeBackend } from '@/testing/fakeBackend';
import '@/theme/app.css';
import CreateArchiveDialog from './CreateArchiveDialog.vue';
import DialogHost from './DialogHost.vue';
import JobStrip from './JobStrip.vue';
import PreviewPanel from './preview/PreviewPanel.vue';
import PaneView from './PaneView.vue';
import SearchDialog from './SearchDialog.vue';
import ShortcutsDialog from './ShortcutsDialog.vue';

const HOME = '/home/test';

let backend: FakeBackend;
let pinia: ReturnType<typeof createPinia>;
let unmount: () => void;

const dialog = () => document.querySelector<HTMLElement>('[role=dialog]');
const list = () => document.querySelector<HTMLElement>('[role=listbox][data-pane=left]');
const menu = () => document.querySelector<HTMLElement>('[role=menu]');
const menuItem = (label: string) =>
  [...document.querySelectorAll<HTMLElement>('[role=menuitem]')].find((each) => each.textContent?.trim().startsWith(label)) ?? null;
const button = (label: string, within: ParentNode | null = document) =>
  [...(within?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((each) => each.textContent?.trim() === label) ?? null;

function mount(component: Parameters<typeof createVaporApp>[0], props: Record<string, unknown>, parent: HTMLElement) {
  const host = document.createElement('div');
  host.style.cssText = 'display:flex;flex-direction:column;flex:1;min-height:0';
  parent.append(host);
  const app = createVaporApp(component, props);
  app.use(pinia);
  app.mount(host);
  return () => {
    app.unmount();
    host.remove();
  };
}

async function openMenuOn(path: string): Promise<void> {
  usePane('left').focusPath(path);
  await nextTick();
  const row = list()?.querySelector<HTMLElement>(`[data-path="${path}"]`);
  const box = row?.getBoundingClientRect();
  row?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: (box?.left ?? 0) + 20, clientY: (box?.top ?? 0) + 5 }));
  await expect.poll(menu).not.toBeNull();
}

beforeEach(async () => {
  backend = new FakeBackend({
    [`${HOME}/photos`]: { kind: 'directory' },
    [`${HOME}/photos/report-2025.pdf`]: {},
    [`${HOME}/report.txt`]: { content: 'report' },
    [`${HOME}/bundle.zip`]: { size: 300 },
  });
  backend.install();
  pinia = createPinia();
  setActivePinia(pinia);
  const root = document.createElement('div');
  root.style.cssText = 'display:flex;flex-direction:column;height:700px;width:1000px';
  root.dataset.testRoot = '';
  document.body.append(root);
  const unmounts = [
    mount(PaneView, { paneId: 'left' }, root),
    mount(JobStrip, {}, root),
    mount(DialogHost, {}, document.body),
    mount(SearchDialog, {}, document.body),
    mount(CreateArchiveDialog, {}, document.body),
    mount(ShortcutsDialog, {}, document.body),
  ];
  unmount = () => {
    unmounts.forEach((each) => each());
    root.remove();
  };
  // The home folder comes from the backend; tests that search from home need it.
  await expect.poll(() => useWorkspace().home).toBe(HOME);
  await usePane('left').open(HOME);
  await nextTick();
  useWorkspace().focusPane('left');
});

afterEach(() => {
  unmount();
  backend.uninstall();
});

describe('search', () => {
  it('finds names as you type, marks the match, and Enter shows the result in the pane', async () => {
    useSearch().show('names');
    await expect.poll(() => dialog()?.querySelector('input[aria-label="Search for"]')).not.toBeNull();
    await userEvent.keyboard('report');
    await expect.poll(() => dialog()?.querySelectorAll('[role=option]').length).toBe(2);
    expect(dialog()?.querySelector('[role=option] .text-accent')?.textContent).toBe('report');
    expect(backend.callsOf('search_run')[0]).toMatchObject({ root: HOME, query: 'report', options: { matchScope: 'name' } });

    await userEvent.keyboard('{ArrowDown}{Enter}');
    await expect.poll(dialog).toBeNull();
    const pane = usePane('left');
    await expect.poll(() => pane.focused?.name ?? '').toMatch(/^report/);
  });

  it('shows filters as chips, and removing one searches again without it', async () => {
    const search = useSearch();
    search.show('names');
    search.query = 'report';
    search.setFilters({ ...search.filters, kind: 'files', hidden: true });
    const chips = () => [...(dialog()?.querySelectorAll<HTMLButtonElement>('button[aria-label^="Remove the filter"]') ?? [])];
    await expect.poll(() => chips().map((chip) => chip.textContent?.trim())).toEqual(['Files only ×', 'Hidden files ×']);
    await expect.poll(() => backend.callsOf('search_run').at(-1)).toMatchObject({ options: { includeDirectories: false, includeHidden: true } });
    chips()[1]?.click();
    await expect.poll(() => backend.callsOf('search_run').at(-1)).toMatchObject({ options: { includeHidden: false } });
  });
});

describe('archives', () => {
  it('packs the selection with the chosen format and level, and focuses the new archive', async () => {
    await openMenuOn(`${HOME}/photos`);
    menuItem('Create archive…')?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Create archive');
    expect(dialog()?.textContent).toContain('Saved as “photos.zip”');
    button('TAR.ZST', dialog())?.click();
    button('Best', dialog())?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Saved as “photos.tar.zst”');
    button('Create', dialog())?.click();
    await expect.poll(() => backend.has(`${HOME}/photos.tar.zst`)).toBe(true);
    expect(backend.callsOf('archive_create')[0]).toMatchObject({
      paths: [`${HOME}/photos`],
      destination: `${HOME}/photos.tar.zst`,
      options: { format: 'tarZst', compressionLevel: 'best', includeTopLevelDirectory: true, password: null },
      overwrite: false,
    });
    await expect.poll(() => usePane('left').focused?.name).toBe('photos.tar.zst');
  });

  it('extracts an archive beside itself, and Ctrl+PgDn browses it as a folder', async () => {
    await openMenuOn(`${HOME}/bundle.zip`);
    menuItem('Extract here')?.click();
    await expect.poll(() => backend.has(`${HOME}/bundle/inside.txt`)).toBe(true);
    expect(backend.callsOf('archive_extract')[0]).toMatchObject({ paths: [`${HOME}/bundle.zip`], destinationDirectory: HOME });
    await expect.poll(() => usePane('left').focused?.name).toBe('bundle');

    usePane('left').focusPath(`${HOME}/bundle.zip`);
    list()?.focus();
    await userEvent.keyboard('{Control>}{PageDown}{/Control}');
    await expect.poll(() => parseLocation(usePane('left').location)).toEqual({ kind: 'archive', file: `${HOME}/bundle.zip`, inner: '' });
  });
});

describe('custom tools and the terminal', () => {
  it('lists the tools that fit in the file menu and runs one from the shared folder', async () => {
    useSettings().update({
      customTools: [
        { id: 'pdf', name: 'Shrink PDF', command: 'shrink {files}', enabled: true, appliesTo: 'files', extensions: ['pdf'] },
        { id: 'txt', name: 'Word count', command: 'wc', enabled: true, appliesTo: 'files', extensions: ['txt'] },
      ],
    });
    await openMenuOn(`${HOME}/report.txt`);
    menuItem('Tools')?.click();
    await expect.poll(() => menuItem('Word count')).not.toBeNull();
    expect(menuItem('Shrink PDF')).toBeNull();
    menuItem('Word count')?.click();
    await expect.poll(() => backend.callsOf('launch_tool')).toEqual([{ command: 'wc', paths: [`${HOME}/report.txt`], cwd: HOME }]);
  });

  it('opens a terminal in the pane’s folder with Ctrl+`', async () => {
    useSettings().update({ terminalCommand: 'foot' });
    list()?.focus();
    await userEvent.keyboard('{Control>}`{/Control}');
    await expect.poll(() => backend.callsOf('launch_terminal')).toEqual([{ dir: HOME, command: 'foot' }]);
  });
});

describe('checksums', () => {
  it('Checksum… in the file menu computes the hash in the Info tab, ready to verify', async () => {
    const root = document.querySelector<HTMLElement>('[data-test-root]') ?? document.body;
    const stopPanel = mount(PreviewPanel, {}, root);
    try {
      await openMenuOn(`${HOME}/photos`);
      expect(menuItem('Checksum')).toBeNull();
      await userEvent.keyboard('{Escape}');
      await expect.poll(menu).toBeNull();

      await openMenuOn(`${HOME}/report.txt`);
      menuItem('Checksum…')?.click();
      expect(useLayout().previewVisible).toBe(true);
      const hash = () => document.querySelector('[aria-label=Checksum] code')?.textContent?.trim();
      await expect.poll(hash).toBe('sha256-of-6');
      expect(backend.callsOf('checksum_file')).toEqual([{ path: `${HOME}/report.txt` }]);
      const field = () => document.querySelector<HTMLInputElement>('[aria-label="A SHA-256 hash to verify against"]');
      await expect.poll(() => document.activeElement === field()).toBe(true);
      await userEvent.keyboard('SHA256-OF-6');
      await expect.poll(() => document.querySelector('[aria-label=Checksum] [role=status]')?.textContent?.trim()).toBe('Matches the pasted hash.');
    } finally {
      stopPanel();
    }
  });
});

describe('the shortcuts list', () => {
  it('lists commands with their keys, and filters them', async () => {
    useHelp().showShortcuts();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Keyboard shortcuts');
    expect(dialog()?.textContent).toContain('Search names');
    const filter = dialog()?.querySelector<HTMLInputElement>('input[aria-label="Filter the shortcuts"]');
    filter?.focus();
    await userEvent.keyboard('terminal');
    await expect.poll(() => dialog()?.querySelectorAll('dt').length).toBe(1);
  });
});
