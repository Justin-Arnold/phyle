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
import { useSurface } from '@/stores/surface';
import ToolsSection from './sidebar/ToolsSection.vue';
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
    expect(backend.started('archive')[0]).toMatchObject({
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
    expect(backend.started('extract')[0]).toMatchObject({ paths: [`${HOME}/bundle.zip`], destinationDirectory: HOME });
    await expect.poll(() => usePane('left').focused?.name).toBe('bundle');

    usePane('left').focusPath(`${HOME}/bundle.zip`);
    list()?.focus();
    await userEvent.keyboard('{Control>}{PageDown}{/Control}');
    await expect.poll(() => parseLocation(usePane('left').location)).toEqual({ kind: 'archive', file: `${HOME}/bundle.zip`, inner: '' });
  });

  it('packs a folder inside a folder open in place beside it, checking names there', async () => {
    backend.add(`${HOME}/photos/trip`, { kind: 'directory' });
    backend.add(`${HOME}/photos/trip/beach.jpg`);
    backend.add(`${HOME}/photos/trip.zip`);
    await usePane('left').setExpanded(`${HOME}/photos`, true);
    await openMenuOn(`${HOME}/photos/trip`);
    menuItem('Create archive…')?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('into one file in “photos”');
    expect(dialog()?.textContent).toContain('Keep the folder itself inside the archive');
    button('Create', dialog())?.click();
    // trip.zip is taken in photos, not in the pane's own folder.
    await expect.poll(() => dialog()?.textContent ?? '').toContain('“trip.zip” already exists');
    button('Replace', dialog())?.click();
    await expect.poll(() => backend.started('archive').length).toBe(1);
    expect(backend.started('archive')[0]).toMatchObject({ paths: [`${HOME}/photos/trip`], destination: `${HOME}/photos/trip.zip`, overwrite: true });
  });

  it('keeps both under a name numbered before the ending', async () => {
    backend.add(`${HOME}/photos.zip`);
    backend.add(`${HOME}/photos-1.zip`);
    await usePane('left').open(HOME, { record: false });
    await openMenuOn(`${HOME}/photos`);
    menuItem('Create archive…')?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Saved as “photos.zip”');
    button('Create', dialog())?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('“photos.zip” already exists');
    button('Keep Both', dialog())?.click();
    await expect.poll(() => backend.started('archive').length).toBe(1);
    expect(backend.started('archive')[0]).toMatchObject({ destination: `${HOME}/photos-2.zip`, overwrite: false });
  });

  it('extracts an archive inside a folder open in place beside it', async () => {
    backend.add(`${HOME}/photos/album.zip`);
    await usePane('left').setExpanded(`${HOME}/photos`, true);
    await openMenuOn(`${HOME}/photos/album.zip`);
    menuItem('Extract here')?.click();
    await expect.poll(() => backend.has(`${HOME}/photos/album/inside.txt`)).toBe(true);
    expect(backend.started('extract')[0]).toMatchObject({ destinationDirectory: `${HOME}/photos` });
  });

  it('keeps the sixth app in the chooser and reuses the filtered menu lookup', async () => {
    backend.extraRecommendations = 4;
    await openMenuOn(`${HOME}/report.txt`);
    const filter = menu()?.querySelector<HTMLInputElement>('input') as HTMLInputElement;
    await userEvent.fill(filter, 'Open with');
    menuItem('Open with')?.click();
    await expect.poll(() => menuItem('Viewer 3')).not.toBeNull();
    expect(menuItem('Viewer 4')).toBeNull();
    menuItem('Choose application…')?.click();
    await expect.poll(() => dialog()?.textContent).toContain('Viewer 4');
    expect(backend.callsOf('launch_choices')).toHaveLength(1);
  });

  it('leaves the full chooser available when the submenu is empty', async () => {
    backend.noRecommendations = true;
    await openMenuOn(`${HOME}/report.txt`);
    menuItem('Open with')?.click();
    await expect.poll(() => menuItem('Choose application…')).not.toBeNull();
    expect(menuItem('Kate')).toBeNull();
    menuItem('Choose application…')?.click();
    await expect.poll(() => dialog()?.textContent).toContain('Show other apps');
    expect(backend.callsOf('launch_with')).toHaveLength(0);
  });

  it('only loads the submenu when opened and launches a recommendation once', async () => {
    await openMenuOn(`${HOME}/report.txt`);
    expect(backend.callsOf('launch_choices')).toHaveLength(0);
    menuItem('Open with')?.focus();
    await userEvent.keyboard('{ArrowRight}');
    await expect.poll(() => menuItem('Visual Studio Code')).not.toBeNull();
    menuItem('Visual Studio Code')?.click();
    await expect.poll(() => backend.callsOf('launch_with')).toEqual([
      { request: { paths: [`${HOME}/report.txt`], appId: 'code.desktop', remember: false, confirmed: null } },
    ]);
    expect(dialog()).toBeNull();
  });

  it('opens a local archive as a folder on Enter and double-click, and Open with… still lists apps', async () => {
    usePane('left').focusPath(`${HOME}/bundle.zip`);
    list()?.focus();
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => parseLocation(usePane('left').location)).toEqual({ kind: 'archive', file: `${HOME}/bundle.zip`, inner: '' });
    expect(backend.callsOf('launch_default')).toEqual([]);

    await usePane('left').open(HOME);
    await expect.poll(() => list()?.querySelector(`[data-path="${HOME}/bundle.zip"]`)).not.toBeNull();
    list()?.querySelector(`[data-path="${HOME}/bundle.zip"]`)?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    await expect.poll(() => parseLocation(usePane('left').location)?.kind).toBe('archive');

    await usePane('left').open(HOME);
    await openMenuOn(`${HOME}/bundle.zip`);
    menuItem('Open with')?.click();
    await expect.poll(() => menuItem('Choose application…')).not.toBeNull();
    menuItem('Choose application…')?.click();
    await expect.poll(() => dialog()?.textContent).toContain('bundle.zip');
    await expect.poll(() => backend.callsOf('launch_choices')).toEqual([{ paths: [`${HOME}/bundle.zip`] }]);
  });

  it('opens a local archive as a folder on double-click in column view', async () => {
    backend.add(`${HOME}/photos/album.zip`);
    const pane = usePane('left');
    pane.setView('columns');
    pane.focusPath(`${HOME}/photos`);
    const album = () => document.querySelector<HTMLElement>(`[data-child-columns] [data-path="${HOME}/photos/album.zip"]`);
    await expect.poll(album).not.toBeNull();
    album()?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    await expect.poll(() => parseLocation(pane.location)).toEqual({ kind: 'archive', file: `${HOME}/photos/album.zip`, inner: '' });
    expect(backend.callsOf('launch_default')).toEqual([]);
  });

  it('extracts a remote archive into its own folder', async () => {
    const share = 'remote://nas/share';
    backend.add(`${share}/backup.zip`);
    await usePane('left').open(share);
    await openMenuOn(`${share}/backup.zip`);
    expect(menuItem('Browse archive')).toBeNull();
    menuItem('Extract here')?.click();
    await expect.poll(() => backend.has(`${share}/backup/inside.txt`)).toBe(true);
    expect(backend.started('extract')[0]).toMatchObject({ paths: [`${share}/backup.zip`], destinationDirectory: share });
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
    await expect.poll(() => backend.callsOf('launch_tool')).toEqual([{ request: { mode: { kind: 'direct' }, command: 'wc', input: 'selection', paths: [`${HOME}/report.txt`], cwd: HOME } }]);
  });

  it('uses one toggle per tool group without changing the current view', async () => {
    const stop = mount(ToolsSection, {}, document.querySelector<HTMLElement>('[data-test-root]')!);
    try {
      const disk = button('Disk Management')!;
      const custom = button('Custom Tools')!;
      expect(disk.getAttribute('aria-expanded')).toBe('true');
      expect(custom.getAttribute('aria-expanded')).toBe('true');
      button('Duplicate Finder')!.click();
      await nextTick();
      expect(button('Duplicate Finder')?.getAttribute('aria-current')).toBe('page');

      disk.click();
      await nextTick();
      expect(disk.getAttribute('aria-expanded')).toBe('false');
      expect(disk.getAttribute('aria-current')).toBe('page');
      expect(button('Duplicate Finder')).toBeNull();
      expect(custom.getAttribute('aria-expanded')).toBe('true');
      expect(useSurface().files).toBe(false);

      custom.click();
      await nextTick();
      expect(custom.getAttribute('aria-expanded')).toBe('false');
      const section = disk.closest('[data-section="tools"]')!;
      expect([...section.querySelectorAll(':scope > button')]).toEqual([disk, custom]);
      useWorkspace().openHere(HOME);
      disk.focus();
      await userEvent.keyboard('{Enter}');
      await expect.poll(() => disk.getAttribute('aria-expanded')).toBe('true');
      expect(useSurface().files).toBe(true);
      expect(disk.hasAttribute('aria-current')).toBe(false);
      expect(button('Duplicate Finder')).not.toBeNull();
      expect(custom.getAttribute('aria-expanded')).toBe('false');

      const header = section.querySelector<HTMLButtonElement>('h2 button')!;
      header.click();
      await nextTick();
      expect(button('Disk Management')).toBeNull();
      expect(button('Custom Tools')).toBeNull();
      header.click();
      await nextTick();
      expect(button('Disk Management')?.getAttribute('aria-expanded')).toBe('true');
      expect(button('Custom Tools')?.getAttribute('aria-expanded')).toBe('false');
    } finally { stop(); }
  });

  it('keeps sidebar tools in order and never launches against a hidden selection', async () => {
    const base = { enabled: true, command: 'echo', appliesTo: 'both' as const, extensions: [] };
    useSettings().update({ customTools: [
      { ...base, id: 'first', name: 'PDF only', extensions: ['pdf'] },
      { ...base, id: 'second', name: 'Folder tool', input: 'folder', mode: 'terminal', hold: 'always' },
      { ...base, id: 'third', name: 'Standalone', input: 'none', workingDirectory: '~/src' },
    ] });
    usePane('left').focusPath(`${HOME}/report.txt`);
    const root = document.querySelector<HTMLElement>('[data-test-root]')!;
    const stop = mount(ToolsSection, {}, root);
    try {
      await nextTick();
      expect(button('PDF only')!.disabled).toBe(true);
      button('Folder tool')!.click();
      button('Standalone')!.click();
      await expect.poll(() => backend.callsOf('launch_tool')).toEqual([
        { request: { mode: { kind: 'terminal', terminal: '', hold: 'always' }, command: 'echo', input: 'folder', paths: [], cwd: HOME } },
        { request: { mode: { kind: 'direct' }, command: 'echo', input: 'none', paths: [], cwd: '~/src' } },
      ]);
      useSurface().showDisk();
      await nextTick();
      expect(button('Folder tool')!.disabled).toBe(true);
      expect(button('Standalone')!.disabled).toBe(true);
    } finally { stop(); }
  });

  it('shows folder commands only on the background', async () => {
    const base = { enabled: true, command: 'echo', appliesTo: 'both' as const, extensions: [] };
    useSettings().update({ customTools: [
      { ...base, id: 'a', name: 'Here', input: 'folder' },
      { ...base, id: 'b', name: 'Selection only' },
      { ...base, id: 'c', name: 'Standalone', input: 'none' },
    ] });
    const box = list()!.getBoundingClientRect();
    list()!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: box.left + 8, clientY: box.bottom - 5 }));
    await expect.poll(menu).not.toBeNull();
    menuItem('Tools')?.click();
    await expect.poll(() => menuItem('Here')).not.toBeNull();
    expect(menuItem('Selection only')).toBeNull();
    expect(menuItem('Standalone')).toBeNull();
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
