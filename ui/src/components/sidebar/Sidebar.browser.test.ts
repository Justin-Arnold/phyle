import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import type { NetworkServer_Serialize } from '@/api/bindings';
import { activeDrag, dropTargetAt, groupTargetAt } from '@/interaction/drag';
import { goingWith, newerHealth, useDrives } from '@/stores/drives';
import { useLibrary } from '@/stores/library';
import { LOOKING_MS, useNetwork } from '@/stores/network';
import { useNotices } from '@/stores/notices';
import { usePane } from '@/stores/pane';
import { useRemoteDialog } from '@/stores/remoteDialog';
import { useSettings } from '@/stores/settings';
import { useSession } from '@/stores/session';
import { useSignIn } from '@/stores/signIn';
import { useWorkspace } from '@/stores/workspace';
import { FakeBackend } from '@/testing/fakeBackend';
import '@/theme/app.css';
import DialogHost from '../DialogHost.vue';
import JobStrip from '../JobStrip.vue';
import PaneView from '../PaneView.vue';
import SidebarPanel from './SidebarPanel.vue';

const HOME = '/home/test';

let backend: FakeBackend;
let pinia: ReturnType<typeof createPinia>;
let unmount: () => void;

const sidebar = () => document.querySelector<HTMLElement>('nav[aria-label=Sidebar]');
const fileSystem = () => sidebar()?.querySelector<HTMLElement>('[data-sidebar-item="location"][data-item-id="/"]') ?? null;
/** The footer below the sidebar's list, which holds the workspaces menu. */
const sidebarFooter = () => sidebar()?.parentElement?.querySelector<HTMLElement>(':scope > footer') ?? null;
const dialog = () => document.querySelector<HTMLElement>('[role=dialog]');
const dialogField = () => dialog()?.querySelector<HTMLInputElement>('input') ?? null;
const editor = () => sidebar()?.querySelector<HTMLInputElement>('input[aria-label^="Rename"]') ?? null;
const menu = () => document.querySelector<HTMLElement>('[role=menu]');
const strip = () => document.querySelector<HTMLElement>('footer[aria-label=Jobs]');

/** The sidebar row whose label is `label`, in the section named `section`. */
function row(section: string, label: string): HTMLElement | null {
  const area = sidebar()?.querySelector(`[aria-label="${section}"]`);
  return [...(area?.querySelectorAll<HTMLElement>('[data-sidebar-item]') ?? [])].find(
    (each) => each.querySelector('button')?.textContent?.includes(label),
  ) ?? null;
}

const rowButton = (section: string, label: string) => row(section, label)?.querySelector('button') ?? null;
const rowIcon = (section: string, label: string) => row(section, label)?.querySelector<SVGElement>('[data-icon]') ?? null;
const menuItem = (label: string) =>
  [...document.querySelectorAll<HTMLElement>('[role=menuitem]')].find((each) => each.textContent?.trim().startsWith(label)) ?? null;

function openMenu(element: Element | null | undefined): void {
  const box = element?.getBoundingClientRect();
  element?.dispatchEvent(
    new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: (box?.left ?? 0) + 10, clientY: (box?.top ?? 0) + 5 }),
  );
}

function mount(component: Parameters<typeof createVaporApp>[0], props: Record<string, unknown>, parent: HTMLElement) {
  const host = document.createElement('div');
  host.style.cssText = 'display:flex;flex-direction:column;min-width:0';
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
    [`${HOME}/music`]: { kind: 'directory' },
    [`${HOME}/notes`]: { kind: 'directory' },
    [`${HOME}/todo.txt`]: {},
  });
  backend.favorite(`${HOME}/docs`);
  backend.favorite(`${HOME}/music`);
  backend.favorite(`${HOME}/notes`);
  backend.recents = [{ path: `${HOME}/music`, name: 'music', visitedAt: 1 }];
  backend.install();

  pinia = createPinia();
  setActivePinia(pinia);
  const root = document.createElement('div');
  root.style.cssText = 'display:flex;height:700px;width:1100px';
  document.body.append(root);
  const side = document.createElement('div');
  side.style.cssText = 'display:flex;flex-direction:column;width:280px';
  const panes = document.createElement('div');
  panes.style.cssText = 'display:flex;flex:1;flex-direction:column;min-width:0';
  const paneRow = document.createElement('div');
  paneRow.style.cssText = 'display:flex;flex:1;min-height:0';
  panes.append(paneRow);
  root.append(side, panes);
  const unmounts = [
    mount(SidebarPanel, {}, side),
    mount(PaneView, { paneId: 'left' }, paneRow),
    mount(PaneView, { paneId: 'right' }, paneRow),
    mount(JobStrip, {}, panes),
    mount(DialogHost, {}, document.body),
  ];
  unmount = () => {
    unmounts.forEach((each) => each());
    root.remove();
  };
  await useSession().restore(HOME);
  await useLibrary().load();
  useDrives().start();
  useSignIn().start();
  await usePane('left').open(HOME);
  await usePane('right').open(HOME);
  await nextTick();
  useWorkspace().focusPane('left');
});

afterEach(() => {
  useDrives().stop();
  useSignIn().stop();
  unmount();
  backend.uninstall();
});

describe('collapsible sections', () => {
  const heading = (id: string) => sidebar()?.querySelector<HTMLButtonElement>(`[data-section="${id}"] h2 button`);

  it('keeps File System first and accessible even with a saved collapse for the former heading', async () => {
    useSession().setCollapsed(['locations'], true);
    await nextTick();
    expect(heading('locations')).toBeNull();
    expect(sidebar()?.firstElementChild).toBe(fileSystem());
    const button = fileSystem()!.querySelector('button')!;
    expect(button.hasAttribute('aria-expanded')).toBe(false);
    openMenu(button);
    await expect.poll(() => menuItem('Open in new tab')).not.toBeNull();
    expect(menuItem('Collapse')).toBeNull();
    expect(menuItem('Expand')).toBeNull();
    menuItem('Open in new tab')?.click();
    await expect.poll(() => usePane('left').location).toBe('/');
    expect(usePane('left').tabList).toHaveLength(2);
  });

  it('folds groups independently, keeps the heading reachable and saves the default layout', async () => {
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await useLibrary().load();
    const favorites = heading('group:favorites')!;
    favorites.focus();
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => favorites.getAttribute('aria-expanded')).toBe('false');
    expect(row('Favorites', 'docs')).toBeNull();
    expect(heading('group:work')?.getAttribute('aria-expanded')).toBe('true');
    expect(heading('remotes')?.getAttribute('aria-expanded')).toBe('true');
    await useSession().flush();
    expect(backend.callsOf('prefs_save').filter((c) => c.key === 'ui:session').at(-1)?.value)
      .toMatchObject({ layout: { collapsedSections: ['group:favorites'] } });
    await userEvent.keyboard(' ');
    await expect.poll(() => row('Favorites', 'docs')).not.toBeNull();
  });

  it('opens a heading menu from the keyboard and restores focus without toggling on Escape', async () => {
    backend.drives = [
      { name: 'USB', path: '/run/media/test/USB', devicePath: '/dev/sdd1', isRemovable: true, isMounted: true, needsUnlock: false },
    ];
    await useDrives().refresh();
    const devices = heading('devices')!;
    devices.focus();
    await userEvent.keyboard('{Shift>}{F10}{/Shift}');
    await expect.poll(() => menuItem('Collapse')).not.toBeNull();
    expect(menu()?.querySelectorAll('[role=menuitem]')).toHaveLength(1);
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => document.activeElement).toBe(devices);
    expect(devices.getAttribute('aria-expanded')).toBe('true');
    openMenu(devices);
    await expect.poll(() => menuItem('Collapse')).not.toBeNull();
    menuItem('Collapse')?.click();
    await expect.poll(() => devices.getAttribute('aria-expanded')).toBe('false');
    openMenu(devices);
    await expect.poll(() => menuItem('Expand')).not.toBeNull();
  });

  it('offers section actions and general commands on the sidebar background', async () => {
    openMenu(heading('remotes'));
    await expect.poll(() => menuItem('Connect to server')).not.toBeNull();
    expect(menuItem('New group')).toBeNull();
    await userEvent.keyboard('{Escape}');
    await expect.poll(menu).toBeNull();
    openMenu(heading('recent'));
    await expect.poll(() => menuItem('Clear recent folders')).not.toBeNull();
    menuItem('Clear recent folders')?.click();
    await expect.poll(() => heading('recent')).toBeNull();
    openMenu(sidebar());
    await expect.poll(() => menuItem('Collapse all')).not.toBeNull();
    expect(menuItem('New group')).not.toBeNull();
    expect(menuItem('Connect to server')).not.toBeNull();
    menuItem('Collapse all')?.click();
    await expect.poll(() => sidebar()?.querySelectorAll('h2 button[aria-expanded=true]').length).toBe(0);
    expect(useSession().collapsedSections).not.toContain('locations');
    expect(fileSystem()?.querySelector('button')?.textContent).toContain('File System');
    openMenu(sidebar());
    await expect.poll(() => menuItem('Expand all')).not.toBeNull();
    menuItem('Expand all')?.click();
    await expect.poll(() => useSession().collapsedSections).toEqual([]);
    openMenu(sidebar());
    await expect.poll(() => menuItem('Add current folder')).not.toBeNull();
    menuItem('Add current folder')?.click();
    await expect.poll(() => useLibrary().favoriteAt(HOME, HOME)).not.toBeNull();
  });

  it('adds the captured folder to a closed group and validates names without losing identity', async () => {
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await useLibrary().load();
    const work = heading('group:work')!;
    work.click();
    await nextTick();
    openMenu(work);
    await expect.poll(() => menuItem('Add current folder')).not.toBeNull();
    await usePane('left').open(HOME + '/docs');
    menuItem('Add current folder')?.click();
    await expect.poll(() => useLibrary().shortcutAt('work', HOME, HOME)).not.toBeNull();
    expect(work.getAttribute('aria-expanded')).toBe('false');
    expect(useLibrary().favoriteAt(HOME, HOME)).toBeNull();
    openMenu(work);
    await expect.poll(() => menuItem('Rename group')).not.toBeNull();
    menuItem('Rename group')?.click();
    await expect.poll(editor).not.toBeNull();
    expect(dialog()).toBeNull();
    expect(document.activeElement).toBe(editor());
    expect([editor()?.selectionStart, editor()?.selectionEnd]).toEqual([0, 4]);
    await userEvent.keyboard(' favorites {Enter}');
    await expect.poll(() => editor()?.getAttribute('aria-invalid')).toBe('true');
    expect(backend.callsOf('group_rename')).toHaveLength(0);
    await userEvent.keyboard('{Control>}a{/Control} WORK ');
    expect(editor()?.value).toBe(' WORK ');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => heading('group:work')?.textContent).toBe('WORK');
    expect(heading('group:work')?.getAttribute('aria-expanded')).toBe('false');
    expect(document.activeElement).toBe(heading('group:work'));
    expect(backend.callsOf('group_rename')).toHaveLength(1);
    openMenu(heading('group:favorites'));
    await expect.poll(() => menuItem('New group')).not.toBeNull();
    expect(menuItem('Rename group')).toBeNull();
    expect(menuItem('Remove group')).toBeNull();
    menuItem('New group')?.click();
    await expect.poll(dialogField).not.toBeNull();
    await userEvent.keyboard('{Control>}a{/Control}work{Enter}');
    await expect.poll(() => dialogField()?.getAttribute('aria-invalid')).toBe('true');
    await userEvent.keyboard('{Control>}a{/Control} {Enter}');
    await expect.poll(() => dialog()?.textContent).toContain('Enter a group name');
    await userEvent.keyboard('{Escape}');
    expect(backend.callsOf('group_add')).toHaveLength(0);
    expect(backend.groups.map((group) => group.name)).toEqual(['Favorites', 'WORK']);
  });

  it('edits only custom headers with F2 and leaves a click on another row in control', async () => {
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await useLibrary().load();
    heading('group:favorites')!.focus();
    await userEvent.keyboard('{F2}');
    expect(editor()).toBeNull();
    heading('group:work')!.focus();
    await userEvent.keyboard('{Alt>}{F2}{/Alt}');
    expect(editor()).toBeNull();
    await userEvent.keyboard('{F2}');
    await expect.poll(editor).not.toBeNull();
    await userEvent.keyboard('Other{Escape}');
    expect(editor()).toBeNull();
    expect(document.activeElement).toBe(heading('group:work'));
    await userEvent.keyboard('{F2}');
    await expect.poll(editor).not.toBeNull();
    await userEvent.keyboard('  ');
    const destination = heading('group:favorites')!;
    destination.focus();
    await expect.poll(editor).toBeNull();
    expect(useNotices().current?.text).toContain('Enter a group name');
    expect(heading('group:work')?.textContent).toContain('Work');
    expect(backend.callsOf('group_rename')).toHaveLength(0);
    heading('group:work')!.focus();
    await userEvent.keyboard('{F2}');
    await expect.poll(editor).not.toBeNull();
    await userEvent.keyboard(' Projects ');
    editor()!.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
    await nextTick();
    expect(editor()?.value).toBe(' Projects ');
    await userEvent.click(destination);
    await expect.poll(() => heading('group:work')?.textContent).toContain('Projects');
    expect(destination.getAttribute('aria-expanded')).toBe('false');
    expect(backend.callsOf('group_rename')).toEqual([{ id: 'work', name: 'Projects' }]);
  });

  it('keeps the rename controls inside the edit until the user saves or cancels', async () => {
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await useLibrary().load();
    heading('group:work')!.focus();
    for (const label of ['Cancel rename', 'Save name']) {
      await userEvent.keyboard('{F2}');
      await expect.poll(editor).not.toBeNull();
      await userEvent.keyboard('Projects');
      await userEvent.click(sidebar()!.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)!);
      await expect.poll(editor).toBeNull();
      expect(document.activeElement).toBe(heading('group:work'));
      if (label === 'Cancel rename') {
        expect(backend.callsOf('group_rename')).toHaveLength(0);
      }
    }
    await expect.poll(() => heading('group:work')?.textContent).toBe('Projects');
    expect(backend.callsOf('group_rename')).toHaveLength(1);
  });

  it('keeps temporary pane changes separate from the last workspace and the default sidebar', async () => {
    const session = useSession();
    useSettings().update({ features: { ...useSettings().settings.features, workspaces: true } });
    heading('group:favorites')?.click();
    const create = session.saveWorkspace();
    await expect.poll(dialogField).not.toBeNull();
    await userEvent.keyboard('{Enter}');
    await create;
    const id = session.lastWorkspace!;
    const saved = session.workspaces[0]?.panes;
    await usePane('left').open(HOME + '/music');
    await expect.poll(() => session.activeWorkspace).toBeNull();
    heading('remotes')?.click();
    await nextTick();
    await session.flush();
    expect(session.workspaces[0]?.panes).toEqual(saved);
    const state = backend.callsOf('prefs_save').filter((c) => c.key === 'ui:session').at(-1)?.value;
    expect(state).toMatchObject({ lastWorkspace: id, activeWorkspace: null,
      layout: { collapsedSections: ['group:favorites'] },
      workspaces: [{ id, collapsedSections: ['group:favorites', 'remotes'] }] });
    useSettings().update({ features: { ...useSettings().settings.features, workspaces: false } });
    expect(session.collapsedSections).toEqual(['group:favorites']);
    useSettings().update({ features: { ...useSettings().settings.features, workspaces: true } });
    session.applyWorkspace(id);
    expect(session.collapsedSections).toEqual(['group:favorites', 'remotes']);
  });
});

describe('icons and actions', () => {
  it('marks each place with an icon by where it is, tinted by its tag, and the current one in the accent', async () => {
    await expect.poll(() => rowIcon('Favorites', 'docs')).not.toBeNull();
    expect(fileSystem()?.querySelector('[data-icon]')?.getAttribute('data-icon')).toBe('hard-drive');
    expect(rowIcon('Favorites', 'docs')?.getAttribute('data-icon')).toBe('folder');
    expect(rowIcon('Favorites', 'docs')?.classList).toContain('text-fg-muted');
    expect(rowIcon('Recent', 'music')?.getAttribute('data-icon')).toBe('folder');

    // A favourite saved as ~ is home: its icon, and it's current while a pane is there.
    const homeId = backend.favorite('~');
    backend.favorites = backend.favorites.map((each) => (each.id === homeId ? { ...each, name: 'Home' } : each));
    await useLibrary().load();
    await expect.poll(() => rowIcon('Favorites', 'Home')?.getAttribute('data-icon')).toBe('house');
    expect(row('Favorites', 'Home')?.querySelector('button')?.getAttribute('aria-current')).toBe('location');

    await useLibrary().setTag([`${HOME}/docs`], 'green');
    await expect.poll(() => rowIcon('Favorites', 'docs')?.classList.contains('text-tag-green')).toBe(true);

    // A job that moves the folder away takes its tag along, and the sidebar follows.
    await backend.moveTagsAsAJob([[`${HOME}/docs`, `${HOME}/papers`]]);
    await expect.poll(() => useLibrary().tagOf(`${HOME}/papers`)).toBe('green');
    expect(rowIcon('Favorites', 'docs')?.classList.contains('text-tag-green')).toBe(false);
    await backend.moveTagsAsAJob([[`${HOME}/papers`, `${HOME}/docs`]]);
    await expect.poll(() => rowIcon('Favorites', 'docs')?.classList.contains('text-tag-green')).toBe(true);

    await usePane('left').open(`${HOME}/docs`);
    await expect.poll(() => rowIcon('Favorites', 'docs')?.classList.contains('text-accent')).toBe(true);
    expect(rowIcon('Favorites', 'docs')?.classList).not.toContain('text-tag-green');
  });

  it('shows a section’s action while it’s pointed at, and runs it', async () => {
    const add = () => sidebar()?.querySelector<HTMLButtonElement>('button[aria-label="New group"]') ?? null;
    await expect.poll(add).not.toBeNull();
    const holder = add()?.parentElement;
    if (!holder) {
      throw new Error('missing the action');
    }
    expect(getComputedStyle(holder).opacity).toBe('0');
    const header = sidebar()?.querySelector<HTMLElement>('[aria-label="Favorites"] h2');
    if (header) {
      await userEvent.hover(header);
    }
    await expect.poll(() => getComputedStyle(holder).opacity).toBe('1');
    add()?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('New group');
  });
});

describe('favourites', () => {
  it('opens one in the active pane, or in a new tab with a middle click', async () => {
    await expect.poll(() => rowButton('Favorites', 'docs')).not.toBeNull();
    rowButton('Favorites', 'docs')?.click();
    await expect.poll(() => usePane('left').location).toBe(`${HOME}/docs`);
    expect(row('Favorites', 'docs')?.querySelector('button')?.getAttribute('aria-current')).toBe('location');

    rowButton('Favorites', 'music')?.dispatchEvent(new MouseEvent('auxclick', { bubbles: true, button: 1 }));
    await expect.poll(() => usePane('left').tabList.length).toBe(2);
  });

  it('reorders by dragging', async () => {
    await expect.poll(() => rowButton('Favorites', 'notes')).not.toBeNull();
    const notes = rowButton('Favorites', 'notes');
    const docs = row('Favorites', 'docs');
    if (!notes || !docs) {
      throw new Error('missing rows');
    }
    await userEvent.dragAndDrop(notes, docs, { targetPosition: { x: 20, y: 2 } });
    await expect.poll(() => backend.favoriteNames()).toEqual(['notes', 'docs', 'music']);
    // The drag didn't open the folder it started on.
    expect(usePane('left').location).toBe(HOME);
  });

  it('moves one down one place by dragging it onto the lower half of the next', async () => {
    await expect.poll(() => rowButton('Favorites', 'docs')).not.toBeNull();
    const docs = rowButton('Favorites', 'docs');
    const music = row('Favorites', 'music');
    if (!docs || !music) {
      throw new Error('missing rows');
    }
    const height = music.getBoundingClientRect().height;
    await userEvent.dragAndDrop(docs, music, { targetPosition: { x: 20, y: height - 2 } });
    await expect.poll(() => backend.favoriteNames()).toEqual(['music', 'docs', 'notes']);
  });

  it('moves a shortcut on a quick drop and checks Ctrl at release after a temporary expansion', async () => {
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    backend.favorite(HOME + '/notes', 'work');
    await useLibrary().load();
    const header = sidebar()!.querySelector<HTMLButtonElement>('[data-favorite-group=work] h2 button')!;
    header.click();
    await nextTick();
    await userEvent.dragAndDrop(rowButton('Favorites', 'music')!, header);
    await expect.poll(() => backend.favoriteNames('work')).toEqual(['notes', 'music']);
    expect(backend.favoriteNames()).toEqual(['docs', 'notes']);
    expect(header.getAttribute('aria-expanded')).toBe('false');

    // Synthetic pointer events let Ctrl change between the last move and release.
    const source = rowButton('Favorites', 'docs')!;
    const list = header.closest<HTMLElement>('[data-favorite-group]')!.parentElement!;
    list.setPointerCapture = () => {};
    const fire = (event: string, to: HTMLElement, ctrlKey = false) => {
      const box = to.getBoundingClientRect();
      source.dispatchEvent(new PointerEvent(event, {
        pointerId: 8, bubbles: true, clientX: box.left + 20, clientY: box.top + 3, ctrlKey,
      }));
    };
    fire('pointerdown', source);
    fire('pointermove', header);
    await expect.poll(() => header.getAttribute('aria-expanded')).toBe('true');
    expect(useSession().collapsedSections).toContain('group:work');
    const music = row('Work', 'music')!;
    fire('pointermove', music);
    await nextTick();
    expect(list.textContent).toContain('Move shortcut');
    fire('pointerup', music, true);
    await expect.poll(() => backend.favoriteNames('work')).toEqual(['notes', 'docs', 'music']);
    expect(backend.favoriteNames()).toEqual(['docs', 'notes']);
    await expect.poll(() => header.getAttribute('aria-expanded')).toBe('false');
    fire('pointerdown', source);
    fire('pointermove', header);
    fire('pointerup', header);
    await expect.poll(() => backend.callsOf('favorite_move')).toHaveLength(2);
    expect(backend.favoriteNames()).toEqual(['docs', 'notes']);
    expect(backend.favoriteNames('work')).toEqual(['notes', 'docs', 'music']);
  });

  it('keeps a temporary group open over its children and clears hover on leave and Escape', async () => {
    const button = sidebar()!.querySelector<HTMLButtonElement>('[data-favorite-group=favorites] h2 button')!;
    button.click();
    await nextTick();
    const hover = (element: HTMLElement, source: 'outside' | 'left', edge = false) => {
      const box = element.getBoundingClientRect();
      const x = box.left + 12;
      const y = box.top + (edge ? 2 : box.height / 2);
      const paths = [HOME + '/todo.txt'];
      const group = groupTargetAt(x, y);
      activeDrag.value = { paths, source, x, y, target: group ? null : dropTargetAt(x, y, paths, () => HOME), group, mode: 'copy' };
      return group;
    };
    hover(button, 'outside');
    await expect.poll(() => button.getAttribute('aria-expanded')).toBe('true');
    expect(hover(row('Favorites', 'music')!, 'outside')).toBeNull();
    await nextTick();
    expect(button.getAttribute('aria-expanded')).toBe('true');
    const place = hover(row('Favorites', 'music')!, 'outside', true)!;
    expect(place.index).toBe(1);
    activeDrag.value = null;
    await useLibrary().dropExternalFavorites([HOME + '/todo.txt'], place.id, place.index);
    expect(backend.favoriteNames()).toEqual(['docs', 'todo.txt', 'music', 'notes']);
    expect(button.getAttribute('aria-expanded')).toBe('false');
    hover(button, 'left');
    await expect.poll(() => button.getAttribute('aria-expanded')).toBe('true');
    hover(fileSystem()!, 'left');
    await expect.poll(() => button.getAttribute('aria-expanded')).toBe('false');
    hover(button, 'outside');
    await expect.poll(() => button.getAttribute('aria-expanded')).toBe('true');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await expect.poll(() => button.getAttribute('aria-expanded')).toBe('false');
    expect(useSession().collapsedSections).toContain('group:favorites');
    expect(activeDrag.value).toBeNull();
  });

  it('keeps a saved folder in Favorites when adding it to another group from a pane', async () => {
    backend.groups.push({ id: 'group-work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await useLibrary().load();
    await expect.poll(() => sidebar()?.querySelector('[data-favorite-group=group-work]')).not.toBeNull();
    const folderRow = document.querySelector<HTMLElement>(`[data-pane=left] [data-path="${HOME}/docs"]`);
    const work = sidebar()?.querySelector<HTMLElement>('[data-favorite-group=group-work]');
    if (!folderRow || !work) {
      throw new Error('missing elements');
    }
    await userEvent.dragAndDrop(folderRow, work, { targetPosition: { x: 20, y: 10 } });
    await expect.poll(() => backend.favoriteNames('group-work')).toEqual(['docs']);
    expect(backend.favoriteNames()).toEqual(['docs', 'music', 'notes']);
    await expect.poll(() => sidebar()?.querySelectorAll('[data-favorite-id]').length).toBe(4);
  });

  it('adds a folder dragged onto a group from a pane', async () => {
    usePane('left').focusPath(`${HOME}/todo.txt`);
    const folderRow = document.querySelector<HTMLElement>(`[data-pane=left] [data-path="${HOME}/docs"]`);
    const group = sidebar()?.querySelector<HTMLElement>('[data-favorite-group=favorites]');
    backend.favorites = backend.favorites.filter((each) => each.name !== 'docs');
    await useLibrary().load();
    if (!folderRow || !group) {
      throw new Error('missing elements');
    }
    // The group's header adds it; the middle of a favourite's row would move it into that folder.
    await userEvent.dragAndDrop(folderRow, group, { targetPosition: { x: 20, y: 10 } });
    await expect.poll(() => backend.favoriteNames()).toEqual(['music', 'notes', 'docs']);
    expect(backend.has(`${HOME}/docs`)).toBe(true);
  });

  it('take a file dropped on one into its folder', async () => {
    const fileRow = document.querySelector<HTMLElement>(`[data-pane=left] [data-path="${HOME}/todo.txt"]`);
    const music = row('Favorites', 'music');
    if (!fileRow || !music) {
      throw new Error('missing elements');
    }
    await userEvent.dragAndDrop(fileRow, music);
    await expect.poll(() => backend.has(`${HOME}/music/todo.txt`)).toBe(true);
    expect(backend.has(`${HOME}/todo.txt`)).toBe(false);
  });

  it('show the place a drag is over as where it will drop, and only that row', async () => {
    const music = row('Favorites', 'music');
    const box = music?.getBoundingClientRect();
    if (!music || !box) {
      throw new Error('missing elements');
    }
    const paths = [`${HOME}/todo.txt`];
    const target = dropTargetAt(box.left + 40, box.top + box.height / 2, paths, () => HOME);
    expect(target).toMatchObject({ pane: 'sidebar', folder: `${HOME}/music`, label: 'music' });
    activeDrag.value = { paths, source: 'left', x: box.left + 40, y: box.top + 14, target, mode: 'move' };
    await expect.poll(() => music.classList.contains('outline-accent')).toBe(true);
    // The recent folder is the same folder, but the drag isn't over it.
    expect(row('Recent', 'music')?.classList.contains('outline-accent')).toBe(false);
    activeDrag.value = null;
    await expect.poll(() => music.classList.contains('outline-accent')).toBe(false);
  });

  it('add dragged folders at a favourite’s edges, and drop into it in its middle', () => {
    const music = row('Favorites', 'music');
    const box = music?.getBoundingClientRect();
    if (!box) {
      throw new Error('missing elements');
    }
    const x = box.left + 40;
    expect(groupTargetAt(x, box.top + 2)?.id).toBe('favorites');
    expect(groupTargetAt(x, box.bottom - 2)?.id).toBe('favorites');
    const docs = row('Favorites', 'docs')!;
    const notes = row('Favorites', 'notes')!;
    const gap = (docs.getBoundingClientRect().bottom + box.top) / 2;
    expect(groupTargetAt(x, gap, notes.dataset.favoriteId)).toMatchObject({ index: 1, beforeId: music?.dataset.favoriteId });
    expect(groupTargetAt(x, gap)).toMatchObject({ index: 1, beforeId: music?.dataset.favoriteId });
    expect(groupTargetAt(x, box.top + box.height / 2)).toBeNull();
    expect(dropTargetAt(x, box.top + box.height / 2, [`${HOME}/docs`], () => HOME)?.folder).toBe(`${HOME}/music`);
  });

  it('let File System and recent folders take drops, but not into the folder an item is already in', () => {
    const at = (element: HTMLElement | null) => {
      const box = element?.getBoundingClientRect();
      return [(box?.left ?? 0) + 40, (box?.top ?? 0) + (box?.height ?? 0) / 2] as const;
    };
    const [rootX, rootY] = at(fileSystem());
    expect(dropTargetAt(rootX, rootY, [`${HOME}/todo.txt`], () => HOME)?.folder).toBe('/');
    const [recentX, recentY] = at(row('Recent', 'music'));
    expect(dropTargetAt(recentX, recentY, [`${HOME}/todo.txt`], () => HOME)?.folder).toBe(`${HOME}/music`);
    backend.add(`${HOME}/music/song.flac`);
    expect(dropTargetAt(recentX, recentY, [`${HOME}/music/song.flac`], () => HOME)).toBeNull();
  });

  it('moves one to a new group from its menu, and removes the group after asking', async () => {
    await expect.poll(() => row('Favorites', 'docs')).not.toBeNull();
    openMenu(rowButton('Favorites', 'docs'));
    await expect.poll(() => menuItem('Move to group')).not.toBeNull();
    menuItem('Move to group')?.click();
    await expect.poll(() => menuItem('New group…')).not.toBeNull();
    menuItem('New group…')?.click();
    await expect.poll(dialogField).not.toBeNull();
    await userEvent.keyboard('{Control>}a{/Control}Work{Enter}');
    await expect.poll(() => backend.favoriteNames('group-4')).toEqual(['docs']);

    const header = sidebar()?.querySelector('[aria-label="Work"] [data-sidebar-item=group] h2');
    openMenu(header);
    await expect.poll(() => menuItem('Remove group…')).not.toBeNull();
    menuItem('Remove group…')?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Its shortcut goes with it');
    [...(dialog()?.querySelectorAll('button') ?? [])].find((each) => each.textContent?.includes('Remove Group'))?.click();
    await expect.poll(() => backend.groups.map((each) => each.name)).toEqual(['Favorites']);
  });
});

describe('recent folders', () => {
  it('lists them, and clears them', async () => {
    await expect.poll(() => rowButton('Recent', 'music')).not.toBeNull();
    const clear = sidebar()?.querySelector<HTMLButtonElement>('[aria-label="Recent"] button[aria-label="Clear the recent folders"]');
    clear?.click();
    await expect.poll(() => sidebar()?.querySelector('[aria-label="Recent"]')).toBeNull();
    expect(backend.recents).toEqual([]);
  });
});

describe('workspaces', () => {
  const trigger = () => sidebarFooter()?.querySelector<HTMLElement>('button[aria-label^="Workspace"]') ?? null;

  async function pick(label: string): Promise<void> {
    const button = trigger();
    if (button) {
      await userEvent.click(button);
    }
    await expect.poll(() => menuItem(label)).not.toBeNull();
    menuItem(label)?.click();
  }

  it('are off until turned on in the settings, then sit in the footer', async () => {
    await expect.poll(() => rowButton('Favorites', 'docs')).not.toBeNull();
    expect(sidebarFooter()).toBeNull();
    useSettings().update({ features: { ...useSettings().settings.features, workspaces: true } });
    await expect.poll(trigger).not.toBeNull();
    useSettings().update({ features: { ...useSettings().settings.features, workspaces: false } });
    await expect.poll(sidebarFooter).toBeNull();
  });

  it('saves the panes, notices when they change, updates, and opens one again', async () => {
    useSettings().update({ features: { ...useSettings().settings.features, workspaces: true } });
    await expect.poll(trigger).not.toBeNull();
    // The menu sits in the footer, below the places, as wide as the sidebar allows.
    expect(trigger()).not.toBeNull();
    expect(trigger()?.getBoundingClientRect().width).toBeGreaterThan(200);
    expect(sidebar()?.querySelector('button[aria-label^="Workspace"]')).toBeNull();
    await pick('Save as new workspace…');
    await expect.poll(dialogField).not.toBeNull();
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => trigger()?.textContent ?? '').toContain('Workspace 1');

    await usePane('left').open(`${HOME}/docs`);
    await expect.poll(() => trigger()?.textContent ?? '').toContain('(changed)');
    await pick('Update “Workspace 1” from the panes');
    await expect.poll(() => trigger()?.textContent ?? '').not.toContain('(changed)');

    await usePane('left').open(`${HOME}/music`);
    await pick('Workspace 1');
    await expect.poll(() => usePane('left').location).toBe(`${HOME}/docs`);
    expect(useSession().activeWorkspace).toEqual(expect.stringContaining('workspace-'));
  });
});

describe('shortcut labels', () => {
  it('resets only the selected copy of an offline remote root without contacting it', async () => {
    const path = 'remote://nas/';
    backend.remotes = [{ id: 'nas', name: 'Lab storage', status: 'offline' }];
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    const id = backend.favorite(path);
    await useDrives().refresh();
    const library = useLibrary();
    await library.load();
    await library.renameFavorite(id, 'Server');
    await library.copyFavorite(id, 'work', 0);
    const copy = library.shortcutAt('work', path, HOME)!;
    const start = backend.calls.length;
    rowButton('Work', 'Server')!.focus();
    await userEvent.keyboard('{F2}');
    await expect.poll(editor).not.toBeNull();
    await userEvent.keyboard('Backup{Enter}');
    await expect.poll(() => rowButton('Work', 'Backup')).not.toBeNull();
    openMenu(rowButton('Work', 'Backup'));
    await expect.poll(() => menuItem('Use default name')).not.toBeNull();
    menuItem('Use default name')!.click();
    await expect.poll(() => rowButton('Work', 'Lab storage')?.title).toBe(path);
    expect(library.favoriteAt(path, HOME)?.name).toBe('Server');
    expect(backend.callsOf('favorite_rename').at(-1)).toEqual({ id: copy.id, name: 'Lab storage' });
    expect(backend.calls.slice(start).filter(({ cmd }) => /^(remote_|entry_|folder_list)/.test(cmd))).toEqual([]);
    await library.load();
    openMenu(rowButton('Work', 'Lab storage'));
    await expect.poll(() => menuItem('Use default name')?.getAttribute('aria-disabled')).toBe('true');
    await userEvent.keyboard('{Escape}');
  });

  it('restores a missing file’s extension and uses friendly names for fresh additions', async () => {
    const library = useLibrary();
    const path = '/mnt/unplugged/summary.pdf';
    const id = backend.favorite(path, 'favorites', true);
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await library.load();
    await library.renameFavorite(id, 'Summary');
    await library.dropFavorites([{ path, kind: 'file' }, { path: HOME, kind: 'directory' }], 'work');
    expect(backend.favoriteNames('work')).toEqual(['summary.pdf', 'Home']);
    await library.toggleFavorite(HOME, HOME);
    expect(library.favoriteAt(HOME, HOME)?.name).toBe('Home');
    openMenu(rowButton('Favorites', 'Summary'));
    await expect.poll(() => menuItem('Use default name')).not.toBeNull();
    menuItem('Use default name')!.click();
    await expect.poll(() => rowButton('Favorites', 'summary.pdf')?.title).toBe(path);
    expect(backend.callsOf('launch_default')).toHaveLength(0);
    expect(backend.callsOf('entry_details')).toHaveLength(0);
  });

  it('renames the chosen file from its keyboard menu without changing its type or opening it', async () => {
    const path = HOME + '/todo.txt';
    const id = backend.favorite(path, 'favorites', true);
    await useLibrary().load();
    rowButton('Favorites', 'todo.txt')!.focus();
    await userEvent.keyboard('{Shift>}{F10}{/Shift}');
    await expect.poll(() => menuItem('Rename shortcut')).not.toBeNull();
    menuItem('Rename shortcut')!.click();
    await expect.poll(editor).not.toBeNull();
    expect(editor()?.value).toBe('todo.txt');
    await userEvent.keyboard('  Tasks  {Enter}');
    await expect.poll(() => rowButton('Favorites', 'Tasks')?.title).toBe(path);
    expect(rowIcon('Favorites', 'Tasks')?.dataset.icon).toBe('file-text');
    expect(backend.callsOf('favorite_rename')).toEqual([{ id, name: 'Tasks' }]);
    expect(backend.callsOf('launch_default')).toHaveLength(0);
    expect(useLibrary().favoriteAt(path, HOME)?.id).toBe(id);
    rowButton('Favorites', 'Tasks')!.click();
    await expect.poll(() => usePane('left').selectedPaths).toEqual([path]);
  });

  it('copies and moves labels independently and allows matching names in one group', async () => {
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    const library = useLibrary();
    await library.load();
    const path = HOME + '/docs';
    const id = library.favoriteAt(path, HOME)!.id;
    openMenu(rowButton('Favorites', 'docs'));
    await expect.poll(() => menuItem('Rename shortcut')).not.toBeNull();
    menuItem('Rename shortcut')!.click();
    await expect.poll(editor).not.toBeNull();
    await userEvent.keyboard('music{Enter}');
    await expect.poll(() => backend.favoriteNames()).toEqual(['music', 'music', 'notes']);
    await library.copyFavorite(id, 'work', 0);
    const copy = library.shortcutAt('work', path, HOME)!;
    expect(copy.name).toBe('music');
    expect(copy.id).not.toBe(id);
    rowButton('Work', 'music')!.focus();
    await userEvent.keyboard('{F2}');
    await expect.poll(editor).not.toBeNull();
    await userEvent.keyboard('Records');
    await userEvent.click(rowButton('Favorites', 'notes')!);
    await expect.poll(() => rowButton('Work', 'Records')?.title).toBe(path);
    await expect.poll(() => usePane('left').location).toBe(HOME + '/notes');
    await library.moveFavorite(id, 'work', 0);
    expect(library.favoriteAt(path, HOME)?.name).toBe('music');
    expect(backend.favoriteNames('work')).toEqual(['Records']);
    await library.removeFavorite(id);
    await library.moveFavorite(copy.id, 'favorites', 0);
    expect(backend.favoriteNames()).toEqual(['Records', 'music', 'notes']);
    expect(backend.favoriteNames('work')).toEqual([]);
  });

  it('does not open a sidebar menu or start a drag when editing shortcut text', async () => {
    rowButton('Favorites', 'docs')!.focus();
    await userEvent.keyboard('{F2}');
    await expect.poll(editor).not.toBeNull();
    const input = editor()!;
    openMenu(input);
    await nextTick();
    expect(menu()).toBeNull();
    input.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }));
    const select = new Event('selectstart', { bubbles: true, cancelable: true });
    input.dispatchEvent(select);
    input.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
    expect(select.defaultPrevented).toBe(false);
    await userEvent.keyboard('New name{Escape}');
    expect(backend.callsOf('favorite_rename')).toHaveLength(0);
    expect(document.activeElement).toBe(rowButton('Favorites', 'docs'));
  });

  it('keeps the saved name after an invalid edit or a failed write', async () => {
    rowButton('Favorites', 'docs')!.focus();
    await userEvent.keyboard('{F2}');
    await expect.poll(editor).not.toBeNull();
    await userEvent.keyboard('  {Enter}');
    expect(editor()?.getAttribute('aria-invalid')).toBe('true');
    rowButton('Favorites', 'notes')!.focus();
    await expect.poll(editor).toBeNull();
    expect(useNotices().current?.text).toContain('Enter a shortcut name');
    expect(backend.callsOf('favorite_rename')).toHaveLength(0);
    backend.failFavoriteChange = true;
    rowButton('Favorites', 'docs')!.focus();
    await userEvent.keyboard('{F2}');
    await expect.poll(editor).not.toBeNull();
    await userEvent.keyboard('Failed{Enter}');
    await expect.poll(() => useNotices().current?.text).toContain('Couldn’t rename the shortcut');
    expect(rowButton('Favorites', 'docs')).not.toBeNull();
    expect(backend.favoriteNames()).toEqual(['docs', 'music', 'notes']);
  });
});

describe('file and folder favourites', () => {
  const todo = `${HOME}/todo.txt`;
  const file = () => document.querySelector<HTMLElement>(`[data-pane=left] [data-path="${todo}"]`);
  const star = (label: string) => menu()?.querySelector<HTMLElement>(`[aria-label="${label}"]`);

  it('adds only missing shortcuts to a closed group and disables a complete destination', async () => {
    const docs = HOME + '/docs';
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    backend.favorite('~/docs', 'work');
    await useLibrary().load();
    useSession().setCollapsed(['group:work'], true);
    usePane('left').select((sel) => ({ ...sel, picked: new Set([docs, todo]) }));
    await nextTick();
    const destinations = async () => {
      openMenu(file());
      await expect.poll(() => menuItem('Add to group')).not.toBeNull();
      menuItem('Add to group')?.click();
      await expect.poll(() => menuItem('Work')).not.toBeNull();
      expect(menuItem('Favorites')).toBeNull();
    };
    await destinations();
    menuItem('Work')?.click();
    await expect.poll(() => backend.favoriteNames('work')).toEqual(['docs', 'todo.txt']);
    expect(backend.favoriteNames()).toEqual(['docs', 'music', 'notes']);
    expect(useSession().collapsedSections).toContain('group:work');
    expect(useNotices().current?.text).toContain('Work');
    await destinations();
    expect(menuItem('Work')?.getAttribute('aria-disabled')).toBe('true');
    expect(menuItem('Work')?.textContent).toContain('✓');
    menuItem('New group')?.click();
    await expect.poll(dialogField).not.toBeNull();
    await userEvent.keyboard('{Control>}a{/Control}wOrK{Enter}');
    await expect.poll(() => dialogField()?.getAttribute('aria-invalid')).toBe('true');
    expect(backend.callsOf('favorites_change')).toHaveLength(1);
    await userEvent.keyboard('{Control>}a{/Control}Personal{Enter}');
    await expect.poll(() => backend.favoriteNames(backend.groups.at(-1)!.id)).toEqual(['docs', 'todo.txt']);
    expect(backend.groups.at(-1)?.name).toBe('Personal');
  });

  it('copies a sidebar shortcut and removes just its custom group entry', async () => {
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await useLibrary().load();
    openMenu(rowButton('Favorites', 'docs'));
    await expect.poll(() => menuItem('Add to group')).not.toBeNull();
    expect(menuItem('Remove from Favorites')).not.toBeNull();
    menuItem('Add to group')?.click();
    await expect.poll(() => menuItem('Work')).not.toBeNull();
    menuItem('Work')?.click();
    await expect.poll(() => rowButton('Work', 'docs')).not.toBeNull();
    openMenu(rowButton('Work', 'docs'));
    await expect.poll(() => menuItem('Remove from group')).not.toBeNull();
    menuItem('Remove from group')?.click();
    await expect.poll(() => backend.favoriteNames('work')).toEqual([]);
    expect(backend.favoriteNames()).toContain('docs');
    expect(backend.has(HOME + '/docs')).toBe(true);
  });

  it('adds only missing items, then removes the selection from Favorites alone', async () => {
    const pane = usePane('left');
    const docs = `${HOME}/docs`;
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await useLibrary().dropFavorites([{ path: docs, kind: 'directory' }], 'work');
    await useLibrary().load();
    pane.select((sel) => ({ ...sel, picked: new Set([docs, todo]) }));
    await nextTick();
    openMenu(file());
    await expect.poll(() => star('Add to Favorites')).toBeTruthy();
    star('Add to Favorites')?.click();
    await expect.poll(() => backend.favoriteNames()).toEqual(['docs', 'music', 'notes', 'todo.txt']);
    expect(backend.favoriteNames('work')).toEqual(['docs']);
    expect(backend.callsOf('favorites_change').at(-1)?.change).toMatchObject({
      action: 'add', items: [{ path: todo, isFile: true }],
    });
    openMenu(file());
    await expect.poll(() => star('Remove from Favorites')).toBeTruthy();
    star('Remove from Favorites')?.click();
    await expect.poll(() => backend.favoriteNames()).toEqual(['music', 'notes']);
    expect(backend.favoriteNames('work')).toEqual(['docs']);
    expect(backend.has(todo)).toBe(true);
    expect(backend.has(docs)).toBe(true);
  });

  it('toggles the star independently of two custom shortcuts and matches home aliases', async () => {
    const library = useLibrary();
    for (const id of ['work', 'personal']) {
      backend.groups.push({ id, name: id, sortOrder: 1, createdAt: 0, updatedAt: 0 });
      backend.favorite('~/Projects', id);
    }
    await library.load();
    const path = HOME + '/Projects';
    expect(library.favoriteAt(path, HOME)).toBeNull();
    await library.toggleFavorite(path, HOME);
    expect(library.favoriteAt('~/Projects/', HOME)?.groupId).toBe('favorites');
    await library.toggleFavorite(path, HOME);
    expect(library.favoriteAt(path, HOME)).toBeNull();
    expect(backend.favoriteNames('work')).toEqual(['Projects']);
    expect(backend.favoriteNames('personal')).toEqual(['Projects']);
  });

  it('targets the pane under the background menu even with a selection elsewhere', async () => {
    const right = usePane('right');
    await right.open(`${HOME}/docs`);
    usePane('left').focusPath(todo);
    const area = document.querySelector('[role=listbox][data-pane=right]');
    openMenu(area);
    await expect.poll(() => menuItem('Remove from Favorites')).toBeTruthy();
    menuItem('Remove from Favorites')?.click();
    await expect.poll(() => backend.favoriteNames()).toEqual(['music', 'notes']);
    openMenu(area);
    await expect.poll(() => menuItem('Add to Favorites')).toBeTruthy();
    menuItem('Add to Favorites')?.click();
    await expect.poll(() => backend.favoriteNames()).toEqual(['music', 'notes', 'docs']);
    expect(usePane('left').selectedPaths).toEqual([todo]);
  });

  it('reveals the file in a filtered pane, supports both actions and hides only the label', async () => {
    backend.favorite(todo, 'favorites', true);
    await useLibrary().load();
    const button = () => rowButton('Favorites', 'todo.txt');
    await expect.poll(() => button()?.textContent).toContain('File');
    expect(rowIcon('Favorites', 'todo.txt')?.dataset.icon).toBe('file-text');
    const pane = usePane('left');
    pane.setQuery('music');
    button()?.click();
    await expect.poll(() => pane.selectedPaths).toEqual([todo]);
    expect(pane.query).toBe('');
    expect(backend.callsOf('launch_default')).toHaveLength(0);
    useSettings().update({ favoriteFileAction: 'open', showFavoriteFileLabel: false });
    await expect.poll(() => button()?.textContent?.trim()).toBe('todo.txt');
    expect(button()?.getAttribute('aria-description')).toBe('File');
    button()?.click();
    await expect.poll(() => backend.callsOf('launch_default')).toEqual([{ path: todo }]);
    await pane.open(`${HOME}/music`);
    openMenu(button());
    await expect.poll(() => menuItem('Show in containing folder')).not.toBeNull();
    expect(menuItem('Open in default application')).not.toBeNull();
    menuItem('Show in containing folder')?.click();
    await expect.poll(() => pane.selectedPaths).toEqual([todo]);
    expect(backend.callsOf('launch_default')).toHaveLength(1);
  });

  it('keeps the exact remote target through sign-in and a streamed listing', async () => {
    const folder = 'remote://nas/docs';
    const path = `${folder}/z.md`;
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'authRequired', code: '123456' }];
    backend.add(folder, { kind: 'directory' });
    backend.add(`${folder}/a.md`);
    backend.add(path);
    backend.listingBatch = 1;
    await useDrives().refresh();
    await useLibrary().dropFavorites([{ path, kind: 'file' }], 'favorites');
    await nextTick();
    const pane = usePane('left');
    rowButton('Favorites', 'z.md')?.click();
    await expect.poll(() => pane.signInNeeded).toBe(true);
    const login = pane.signIn();
    await expect.poll(() => dialog()?.querySelector('[data-sign-in-question] input')).toBeTruthy();
    await userEvent.keyboard('123456{Enter}');
    await login;
    await expect.poll(() => pane.selectedPaths).toEqual([path]);
    expect(backend.callsOf('launch_default')).toHaveLength(0);
  });

  it('reports a missing or hidden favourite instead of selecting the first row', async () => {
    backend.add(`${HOME}/.hidden`);
    for (const name of ['gone.txt', '.hidden']) {
      backend.favorite(`${HOME}/${name}`, 'favorites', true);
      await useLibrary().load();
      await nextTick();
      rowButton('Favorites', name)?.click();
      await expect.poll(() => useNotices().current?.text).toContain(name);
      expect(usePane('left').selectedPaths).toEqual([]);
      expect(rowButton('Favorites', name)).not.toBeNull();
    }
  });

  it('adds a file by dragging, but the centre of its row accepts no drop', async () => {
    const group = sidebar()?.querySelector<HTMLElement>('[data-favorite-group=favorites]');
    const item = file();
    if (!group || !item) {
      throw new Error('missing elements');
    }
    await userEvent.dragAndDrop(item, group, { targetPosition: { x: 20, y: 10 } });
    await expect.poll(() => rowButton('Favorites', 'todo.txt')).toBeTruthy();
    const box = row('Favorites', 'todo.txt')?.getBoundingClientRect();
    if (!box) {
      throw new Error('missing file row');
    }
    const x = box.left + 16;
    const y = box.top + box.height / 2;
    expect(groupTargetAt(x, y)).toBeNull();
    expect(dropTargetAt(x, y, [`${HOME}/docs`], () => HOME)).toBeNull();
    expect(groupTargetAt(x, box.top + 2)?.id).toBe('favorites');
  });

  it('keeps a mixed selection intact after a failed change and lets the user retry', async () => {
    const pane = usePane('left');
    const docs = `${HOME}/docs`;
    pane.select((sel) => ({ ...sel, picked: new Set([docs, todo]) }));
    backend.failFavoriteChange = true;
    await nextTick();
    openMenu(file());
    await expect.poll(() => star('Add to Favorites')).toBeTruthy();
    star('Add to Favorites')?.click();
    await expect.poll(() => useNotices().current?.tone).toBe('error');
    expect(rowButton('Favorites', 'todo.txt')).toBeNull();
    expect(pane.selectedPaths).toEqual([docs, todo]);
    backend.failFavoriteChange = false;
    openMenu(file());
    await expect.poll(() => star('Add to Favorites')).toBeTruthy();
    star('Add to Favorites')?.click();
    await expect.poll(() => rowButton('Favorites', 'todo.txt')).toBeTruthy();
  });

  it('adds a mixed selection to an empty group from a pane without touching either original', async () => {
    const pane = usePane('left');
    const docs = `${HOME}/docs`;
    backend.groups.push({ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 });
    await useLibrary().load();
    pane.select((sel) => ({ ...sel, picked: new Set([docs, todo]) }));
    await nextTick();
    const group = sidebar()?.querySelector<HTMLElement>('[data-favorite-group=work]');
    const item = file();
    if (!group || !item) {
      throw new Error('missing elements');
    }
    await userEvent.dragAndDrop(item, group, { targetPosition: { x: 25, y: 12 } });
    await expect.poll(() => backend.favoriteNames('work')).toEqual(['docs', 'todo.txt']);
    expect(backend.favoriteNames()).toEqual(['docs', 'music', 'notes']);
    expect(backend.has(todo) && backend.has(docs)).toBe(true);
    expect(backend.callsOf('favorites_change')).toHaveLength(1);
  });

  it('checks every external item before adding a mixed drop once', async () => {
    const library = useLibrary();
    backend.add(`${HOME}/photos`, { kind: 'directory' });
    await library.dropExternalFavorites([todo, '/missing'], 'favorites');
    expect(useNotices().current?.tone).toBe('error');
    expect(backend.callsOf('favorites_change')).toHaveLength(0);
    await library.dropExternalFavorites([todo, `${HOME}/photos`], 'favorites');
    expect(backend.callsOf('favorites_change')).toHaveLength(1);
    expect(backend.favoriteNames()).toEqual(['docs', 'music', 'notes', 'todo.txt', 'photos']);
    expect(library.menuChange([{ path: 'archive:///tmp/test.zip!/todo.txt', kind: 'file' }], HOME)).toBeNull();
  });
});

describe('tags', () => {
  it('tags the selection from the file menu, and its row shows the colour', async () => {
    usePane('left').focusPath(`${HOME}/todo.txt`);
    await nextTick();
    openMenu(document.querySelector(`[data-pane=left] [data-path="${HOME}/todo.txt"]`));
    await expect.poll(() => menu()?.querySelector('[aria-label="Tag Red"]')).toBeTruthy();
    menu()?.querySelector<HTMLElement>('[aria-label="Tag Red"]')?.click();
    await expect.poll(() => backend.tags.get(`${HOME}/todo.txt`)).toBe('red');
    await expect.poll(() => document.querySelector(`[data-pane=left] [data-path="${HOME}/todo.txt"] .bg-tag-red`)).not.toBeNull();
  });
});

describe('drives', () => {
  it('mounts the drive a missing folder is on, and opens the folder', async () => {
    backend.drives = [
      {
        name: 'BACKUP',
        path: '',
        devicePath: '/dev/sdb1',
        isRemovable: true,
        isMounted: false,
        needsUnlock: false,
        mountsAt: '/run/media/test/BACKUP',
        contents: { '/run/media/test/BACKUP/photos': { kind: 'directory' } },
      },
    ];
    await usePane('left').open('/run/media/test/BACKUP/photos');
    expect(usePane('left').location).toBe('/run/media/test/BACKUP/photos');
    expect(usePane('left').error).toBeNull();
    expect(backend.callsOf('drive_mount')).toEqual([{ devicePath: '/dev/sdb1' }]);
  });

  it('asks a locked drive for its passphrase, once more after a wrong one, then opens it', async () => {
    backend.drives = [
      {
        name: 'Vault',
        path: '',
        devicePath: '/dev/sdc1',
        isRemovable: true,
        isMounted: false,
        needsUnlock: true,
        passphrase: 'open sesame',
        mountsAt: '/run/media/test/Vault',
      },
    ];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Devices', 'Vault')?.textContent ?? '').toContain('Locked');
    rowButton('Devices', 'Vault')?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Unlock “Vault”');
    await userEvent.keyboard('wrong{Enter}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('didn’t unlock');
    await userEvent.keyboard('open sesame{Enter}');
    await expect.poll(() => usePane('left').location).toBe('/run/media/test/Vault');
  });

  it('ejects a drive and sends the pane showing it home', async () => {
    backend.drives = [
      { name: 'USB', path: '/run/media/test/USB', devicePath: '/dev/sdd1', isRemovable: true, isMounted: true, needsUnlock: false },
    ];
    backend.add('/run/media/test/USB', { kind: 'directory' });
    await useDrives().refresh();
    await usePane('left').open('/run/media/test/USB');
    await expect.poll(() => row('Devices', 'USB')).not.toBeNull();
    row('Devices', 'USB')?.querySelector<HTMLButtonElement>('button[aria-label="Eject USB"]')?.click();
    await expect.poll(() => usePane('left').location).toBe(HOME);
    await expect.poll(() => strip()?.textContent ?? '').toContain('“USB” can be removed now.');
  });
});

describe('remotes', () => {
  it('shows what a connection check found, without checking itself', async () => {
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'error', message: 'Host unreachable' }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'NAS')?.textContent ?? '').toContain('Can’t connect');
    expect(rowIcon('Remote Storage', 'NAS')?.getAttribute('data-icon')).toBe('server');
    expect(rowIcon('Remote Storage', 'NAS')?.classList).toContain('text-danger');
    expect(backend.callsOf('remote_test')).toEqual([]);
  });

  it('shows a remote’s health as soon as the backend says it changed', async () => {
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'connected' }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'NAS')).not.toBeNull();
    expect(rowButton('Remote Storage', 'NAS')?.textContent).not.toContain('Offline');

    await backend.reportHealth('nas', { status: 'offline', message: 'No route to host', checkedAt: 2 });
    await expect.poll(() => rowButton('Remote Storage', 'NAS')?.textContent ?? '').toContain('Offline');
    expect(rowIcon('Remote Storage', 'NAS')?.classList).toContain('text-fg-faint');
  });

  it('keeps what the backend said over an older listing of the drives', () => {
    const said = { status: 'offline', message: null, checkedAt: 20 } as const;
    const older = { status: 'connected', message: null, checkedAt: 10 } as const;
    const newer = { status: 'connected', message: null, checkedAt: 30 } as const;
    expect(newerHealth(said, older)).toBe(said);
    expect(newerHealth(said, newer)).toBe(newer);
    expect(newerHealth(said, { ...said })).toBe(said);
    expect(newerHealth(undefined, older)).toBe(older);
    expect(newerHealth(said, null)).toBe(said);
  });

  const KEY = { host: 'box', port: 22, algorithm: 'ssh-ed25519', fingerprint: 'SHA256:7xq2pL0mVd9fYc3kR4sT8uWbN1eHgJ6aZoQiXyMvC5E' };

  /** Answers the trust dialog, after checking it shows the key. */
  async function trustInDialog(): Promise<void> {
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Trust this server?');
    expect(dialog()?.textContent).toContain('Phyle hasn’t connected to box before. Its ED25519 key is:');
    expect(dialog()?.querySelector('[data-host-key-fingerprint]')?.textContent?.trim()).toBe(KEY.fingerprint);
    const trust = [...(dialog()?.querySelectorAll('button') ?? [])].find((button) => button.textContent?.trim() === 'Trust and connect');
    await userEvent.click(trust as HTMLElement);
  }

  it('says when a server’s key isn’t trusted, and trusts it from the menu', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', status: 'idle', hostKey: { ...KEY } }];
    backend.add('remote://box/', { kind: 'directory' });
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'Box')?.textContent ?? '').toContain('Server key not trusted');
    expect(rowIcon('Remote Storage', 'Box')?.classList).toContain('text-warning');

    openMenu(rowButton('Remote Storage', 'Box'));
    await expect.poll(() => menuItem('Trust server key…')).not.toBeNull();
    await userEvent.click(menuItem('Trust server key…') as HTMLElement);
    await trustInDialog();
    await expect.poll(() => backend.callsOf('remote_trust_host_key')).toEqual([{ id: 'box', fingerprint: KEY.fingerprint }]);
    await expect.poll(() => rowButton('Remote Storage', 'Box')?.textContent ?? '').not.toContain('Server key not trusted');
    expect(backend.callsOf('remote_test')).toEqual([{ id: 'box' }]);
  });

  const SERVER_KEY = { ...KEY, host: 'agents', fingerprint: 'SHA256:server0Key1Fingerprint2For3The4Server5AfterJump' };

  it('trusts a jump host’s key and then the server’s, in turn, from the menu', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', status: 'idle', hostKey: { ...KEY }, laterHostKeys: [{ ...SERVER_KEY }] }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'Box')?.textContent ?? '').toContain('Server key not trusted');

    openMenu(rowButton('Remote Storage', 'Box'));
    await expect.poll(() => menuItem('Trust server key…')).not.toBeNull();
    await userEvent.click(menuItem('Trust server key…') as HTMLElement);
    await trustInDialog();
    await expect.poll(() => dialog()?.querySelector('[data-host-key-fingerprint]')?.textContent?.trim()).toBe(SERVER_KEY.fingerprint);
    expect(dialog()?.textContent).toContain('Phyle hasn’t connected to agents before.');
    const trust = [...(dialog()?.querySelectorAll('button') ?? [])].find((button) => button.textContent?.trim() === 'Trust and connect');
    await userEvent.click(trust as HTMLElement);

    await expect.poll(() => rowButton('Remote Storage', 'Box')?.textContent ?? '').not.toContain('Server key not trusted');
    expect(backend.callsOf('remote_trust_host_key').map((call) => call.fingerprint)).toEqual([KEY.fingerprint, SERVER_KEY.fingerprint]);
  });

  it('cancelling the trust dialog trusts nothing', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', status: 'idle', hostKey: { ...KEY } }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'Box')?.textContent ?? '').toContain('Server key not trusted');
    openMenu(rowButton('Remote Storage', 'Box'));
    await expect.poll(() => menuItem('Trust server key…')).not.toBeNull();
    await userEvent.click(menuItem('Trust server key…') as HTMLElement);
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Trust this server?');
    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();
    expect(backend.callsOf('remote_trust_host_key')).toEqual([]);
  });

  /** Removes the remote `name` from its menu, confirming. */
  async function removeRemote(name: string): Promise<void> {
    openMenu(rowButton('Remote Storage', name));
    await expect.poll(() => menuItem('Remove remote…')).not.toBeNull();
    await userEvent.click(menuItem('Remove remote…') as HTMLElement);
    await expect.poll(() => buttonIn(dialog(), 'Remove Remote')).not.toBeNull();
    await userEvent.click(buttonIn(dialog(), 'Remove Remote') as HTMLElement);
  }

  const buttonIn = (holder: HTMLElement | null, label: string) =>
    [...(holder?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((button) => button.textContent?.trim() === label) ?? null;

  it('removing a remote takes its favourites and recent places with it', async () => {
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'connected' }];
    backend.favorite('remote://nas/films');
    backend.recents = [...backend.recents, { path: 'remote://nas/films', name: 'films', visitedAt: 2 }];
    await useLibrary().load();
    await useDrives().refresh();
    await expect.poll(() => rowButton('Favorites', 'films')).not.toBeNull();

    await removeRemote('NAS');

    await expect.poll(() => rowButton('Remote Storage', 'NAS')).toBeNull();
    await expect.poll(() => rowButton('Favorites', 'films')).toBeNull();
    expect(useLibrary().recents.map((recent) => recent.path)).toEqual([`${HOME}/music`]);
    expect(rowButton('Favorites', 'docs')).not.toBeNull();
  });

  it('says why a remote a job is using can’t be removed yet', async () => {
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'connected', busy: 'Wait for “Copying 3 items” to finish first.' }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'NAS')).not.toBeNull();

    await removeRemote('NAS');

    await expect.poll(() => document.body.textContent ?? '').toContain('Wait for “Copying 3 items” to finish first.');
    expect(rowButton('Remote Storage', 'NAS')).not.toBeNull();
  });

  it('edits a remote from its menu: the sidebar shows its new name and its tab lists again', async () => {
    backend.remotes = [
      { id: 'nas', name: 'NAS', status: 'connected', scheme: 'smb', root: null, options: { endpoint: 'smb://nas/media', username: 'justin', password: 'pw' } },
    ];
    backend.add('remote://nas/old.mkv', {});
    await useDrives().refresh();
    await usePane('left').open('remote://nas/');
    await expect.poll(() => usePane('left').entries.map((entry) => entry.name)).toEqual(['old.mkv']);

    openMenu(rowButton('Remote Storage', 'NAS'));
    await expect.poll(() => menuItem('Edit…')).not.toBeNull();
    await userEvent.click(menuItem('Edit…') as HTMLElement);
    const remoteDialog = useRemoteDialog();
    await expect.poll(() => remoteDialog.isOpen).toBe(true);
    const edited = remoteDialog.editing;
    expect(edited?.values).toMatchObject({ host: 'nas', share: 'media', username: 'justin', password: '' });
    expect(edited?.saved).toEqual(new Set(['password']));

    backend.add('remote://nas/new.mkv', {});
    await remoteDialog.connect('smb', { ...edited!.values }, 'Films');

    expect(remoteDialog.isOpen).toBe(false);
    expect(backend.callsOf('remote_update')).toEqual([
      { id: 'nas', changes: { name: 'Films', root: null, options: { endpoint: 'smb://nas/media', username: 'justin' }, clear: [] } },
    ]);
    expect(backend.remotes[0]?.options?.password).toBe('pw');
    await expect.poll(() => rowButton('Remote Storage', 'Films')).not.toBeNull();
    await expect.poll(() => usePane('left').entries.map((entry) => entry.name).sort()).toEqual(['new.mkv', 'old.mkv']);
    expect(usePane('left').tabList.find((tab) => tab.active)?.title).toBe('Films');
  });

  it('says what goes with a remote before removing it, and its tabs go home', async () => {
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'connected' }];
    backend.add('remote://nas/films/a.mkv', {});
    backend.favorite('remote://nas/films');
    backend.recents = [...backend.recents, { path: 'remote://nas/films', name: 'films', visitedAt: 2 }];
    backend.tags.set('remote://nas/films/a.mkv', 'red');
    await useLibrary().load();
    await useDrives().refresh();
    await usePane('left').open('remote://nas/films');

    openMenu(rowButton('Remote Storage', 'NAS'));
    await expect.poll(() => menuItem('Remove remote…')).not.toBeNull();
    await userEvent.click(menuItem('Remove remote…') as HTMLElement);
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Its 1 shortcut, 1 recent place and 1 tag go too.');
    await userEvent.click(buttonIn(dialog(), 'Remove Remote') as HTMLElement);

    await expect.poll(() => usePane('left').location).toBe(HOME);
    await expect.poll(() => useLibrary().tags.size).toBe(0);
  });

  it('counts what goes with a remote in words', () => {
    expect(goingWith({ favorites: 0, recents: 0, tags: 0 })).toBe('');
    expect(goingWith({ favorites: 1, recents: 0, tags: 0 })).toBe('Its 1 shortcut goes too.');
    expect(goingWith({ favorites: 3, recents: 0, tags: 0 })).toBe('Its 3 shortcuts go too.');
    expect(goingWith({ favorites: 3, recents: 12, tags: 0 })).toBe('Its 3 shortcuts and 12 recent places go too.');
    expect(goingWith({ favorites: 3, recents: 12, tags: 2 })).toBe('Its 3 shortcuts, 12 recent places and 2 tags go too.');
  });

  it('opens a remote at its login folder', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', status: 'idle', home: 'home/tester' }];
    backend.add('remote://box/home/tester/notes.txt', {});
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'Box')).not.toBeNull();
    rowButton('Remote Storage', 'Box')?.click();
    await expect.poll(() => usePane('left').location).toBe('remote://box/home/tester');
  });

  it('offers to trust the server’s key when a folder on it won’t list, then lists it', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', status: 'idle', hostKey: { ...KEY } }];
    backend.add('remote://box/srv/notes.txt', {});
    await usePane('left').open('remote://box/srv');
    const trustButton = () =>
      [...document.querySelectorAll<HTMLButtonElement>('button')].find((button) => button.textContent?.trim() === 'Trust server key…') ?? null;
    await expect.poll(trustButton).not.toBeNull();
    expect(document.body.textContent).not.toContain('Open with sudo');
    await userEvent.click(trustButton() as HTMLElement);
    await trustInDialog();
    await expect.poll(() => usePane('left').entries.map((entry) => entry.name)).toEqual(['notes.txt']);
    expect(trustButton()).toBeNull();
  });

  it('lists a folder reached through a jump host once each key on the way is trusted', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', status: 'idle', hostKey: { ...KEY }, laterHostKeys: [{ ...SERVER_KEY }] }];
    backend.add('remote://box/srv/notes.txt', {});
    await usePane('left').open('remote://box/srv');
    const trustButton = () =>
      [...document.querySelectorAll<HTMLButtonElement>('button')].find((button) => button.textContent?.trim() === 'Trust server key…') ?? null;
    await expect.poll(trustButton).not.toBeNull();
    await userEvent.click(trustButton() as HTMLElement);
    await trustInDialog();
    await expect.poll(() => dialog()?.querySelector('[data-host-key-fingerprint]')?.textContent?.trim()).toBe(SERVER_KEY.fingerprint);
    const trust = [...(dialog()?.querySelectorAll('button') ?? [])].find((button) => button.textContent?.trim() === 'Trust and connect');
    await userEvent.click(trust as HTMLElement);
    await expect.poll(() => usePane('left').entries.map((entry) => entry.name)).toEqual(['notes.txt']);
    expect(trustButton()).toBeNull();
  });

  const signInField = () => dialog()?.querySelector<HTMLInputElement>('[data-sign-in-question] input') ?? null;

  it('signs in from the menu when a server wants a code, answering it in a dialog', async () => {
    backend.remotes = [{ id: 'agents', name: 'Agents', status: 'authRequired', message: 'Sign in to check', code: '123456' }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'Agents')).not.toBeNull();

    openMenu(rowButton('Remote Storage', 'Agents'));
    await expect.poll(() => menuItem('Sign in…')).not.toBeNull();
    await userEvent.click(menuItem('Sign in…') as HTMLElement);

    await expect.poll(() => dialog()?.textContent ?? '').toContain('Sign in to Agents');
    expect(dialog()?.textContent).toContain('Open your authenticator.');
    expect(dialog()?.querySelector('[data-sign-in-question]')?.textContent).toContain('Verification code:');
    expect(signInField()?.type).toBe('password');
    await expect.poll(() => document.activeElement).toBe(signInField());
    await userEvent.keyboard('123456{Enter}');

    await expect.poll(dialog).toBeNull();
    expect(backend.callsOf('remote_answer')).toEqual([{ request: 1, answers: ['123456'] }]);
    await expect.poll(() => useDrives().remotes.find((each) => each.id === 'agents')?.status).toBe('connected');
  });

  it('a wrong code says the server refused, and cancelling sends no answers', async () => {
    backend.remotes = [{ id: 'agents', name: 'Agents', status: 'authRequired', code: '123456' }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'Agents')).not.toBeNull();

    openMenu(rowButton('Remote Storage', 'Agents'));
    await expect.poll(() => menuItem('Sign in…')).not.toBeNull();
    await userEvent.click(menuItem('Sign in…') as HTMLElement);
    await expect.poll(signInField).not.toBeNull();
    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();
    await expect.poll(() => backend.callsOf('remote_answer')).toEqual([{ request: 1, answers: null }]);
    await expect.poll(() => document.body.textContent ?? '').toContain('Couldn’t sign in to Agents: Signing in to Agents was cancelled.');

    openMenu(rowButton('Remote Storage', 'Agents'));
    await expect.poll(() => menuItem('Sign in…')).not.toBeNull();
    await userEvent.click(menuItem('Sign in…') as HTMLElement);
    await expect.poll(signInField).not.toBeNull();
    await expect.poll(() => document.activeElement).toBe(signInField());
    await userEvent.keyboard('000000{Enter}');
    await expect.poll(() => document.body.textContent ?? '').toContain('The server refused the sign-in for Agents.');
  });

  it('a question the server stopped waiting for goes away unanswered', async () => {
    backend.remotes = [{ id: 'agents', name: 'Agents', status: 'idle' }];
    await useDrives().refresh();
    const { request, answers } = await backend.ask({
      id: 'agents',
      name: 'Two-step',
      instruction: '',
      prompts: [
        { text: 'Who are you? ', echo: true },
        { text: 'Code: ', echo: false },
      ],
    });
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Sign in to Agents');
    expect(dialog()?.textContent).toContain('Two-step');
    const fields = [...(dialog()?.querySelectorAll<HTMLInputElement>('[data-sign-in-question] input') ?? [])];
    expect(fields.map((field) => field.type)).toEqual(['text', 'password']);

    await backend.withdraw(request);
    await expect.poll(dialog).toBeNull();
    expect(await answers).toBeNull();
    expect(backend.callsOf('remote_answer')).toEqual([{ request, answers: null }]);
  });

  it('offers to sign in when a folder’s server asked and nobody answered, then lists it', async () => {
    backend.remotes = [{ id: 'agents', name: 'Agents', status: 'authRequired', code: '123456' }];
    backend.add('remote://agents/srv/notes.txt', {});
    await usePane('left').open('remote://agents/srv');
    const signInButton = () =>
      [...document.querySelectorAll<HTMLButtonElement>('button')].find((button) => button.textContent?.trim() === 'Sign in…') ?? null;
    await expect.poll(signInButton).not.toBeNull();
    expect(document.body.textContent).toContain('Nobody answered Agents’s server in time.');
    await userEvent.click(signInButton() as HTMLElement);
    await expect.poll(signInField).not.toBeNull();
    await expect.poll(() => document.activeElement).toBe(signInField());
    await userEvent.keyboard('123456{Enter}');
    await expect.poll(() => usePane('left').entries.map((entry) => entry.name)).toEqual(['notes.txt']);
    expect(signInButton()).toBeNull();
  });
});

describe('network', () => {
  const NAS: NetworkServer_Serialize = {
    id: 'truenas.local',
    name: 'truenas',
    host: 'truenas.local',
    addresses: ['10.0.0.20', 'fd07::20'],
    services: [{ kind: 'smb', port: 445, address: 'smb://10.0.0.20', remote: null }],
  };
  const BOX: NetworkServer_Serialize = {
    id: 'box.local',
    name: 'box',
    host: 'box.local',
    addresses: ['10.0.0.30'],
    services: [
      { kind: 'smb', port: 445, address: 'smb://10.0.0.30', remote: null },
      { kind: 'sftp', port: 2222, address: 'sftp://10.0.0.30:2222', remote: null },
    ],
  };
  const section = () => sidebar()?.querySelector('[aria-label="Network"]') ?? null;
  const turn = (network: boolean) => useSettings().update({ features: { ...useSettings().settings.features, network } });

  beforeEach(() => {
    // Network is on by default. Each test turns it on itself, to look afresh.
    turn(false);
    useNetwork().start();
  });

  it('sits below File System and stops looking when turned off', async () => {
    backend.networkServers = [NAS];
    turn(true);
    await expect.poll(() => rowButton('Network', 'truenas')?.textContent ?? '').toContain('SMB');
    expect(backend.callsOf('network_browse')).toEqual([{ on: true }]);
    expect(rowIcon('Network', 'truenas')?.getAttribute('data-icon')).toBe('server');
    expect(rowButton('Network', 'truenas')?.title).toBe('truenas.local · 10.0.0.20 · fd07::20');
    expect(fileSystem()?.nextElementSibling).toBe(section());

    turn(false);
    await expect.poll(section).toBeNull();
    expect(backend.callsOf('network_browse')).toEqual([{ on: true }, { on: false }]);
  });

  it('says it’s looking, then that it found nothing, then what it finds', async () => {
    turn(true);
    await expect.poll(() => section()?.textContent ?? '').toContain('Looking…');
    await expect.poll(() => section()?.textContent ?? '', { timeout: LOOKING_MS + 2_000 }).toContain('No servers found');

    await backend.announceNetwork([NAS, BOX]);
    await expect.poll(() => rowButton('Network', 'box')?.textContent ?? '').toContain('SMB, SFTP');
    expect(rowButton('Network', 'truenas')).not.toBeNull();
    expect(section()?.textContent).not.toContain('No servers found');

    await backend.announceNetwork([BOX]);
    await expect.poll(() => rowButton('Network', 'truenas')).toBeNull();
  });

  it('says why it can’t look', async () => {
    backend.networkFailure = 'Phyle can’t look for servers on the network: no sockets';
    turn(true);
    await expect.poll(() => section()?.textContent ?? '').toContain('no sockets');
  });

  it('fills in Connect to Server for a server not added yet', async () => {
    backend.networkServers = [NAS];
    turn(true);
    await expect.poll(() => rowButton('Network', 'truenas')).not.toBeNull();
    await userEvent.click(rowButton('Network', 'truenas') as HTMLElement);
    const remoteDialog = useRemoteDialog();
    await expect.poll(() => remoteDialog.isOpen).toBe(true);
    expect(remoteDialog.address).toBe('smb://10.0.0.20');
    expect(remoteDialog.name).toBe('truenas');
  });

  it('fills in a found server by its .local name where that name resolves', async () => {
    backend.networkServers = [NAS];
    backend.localNames.set(NAS.id, 'smb://truenas.local');
    turn(true);
    await expect.poll(() => rowButton('Network', 'truenas')).not.toBeNull();
    await userEvent.click(rowButton('Network', 'truenas') as HTMLElement);
    const remoteDialog = useRemoteDialog();
    await expect.poll(() => remoteDialog.isOpen).toBe(true);
    expect(remoteDialog.address).toBe('smb://truenas.local');
    expect(backend.callsOf('network_connect_address')).toEqual([{ id: NAS.id, kind: 'smb', port: 445 }]);
  });

  it('opens a server that’s already added, and says so', async () => {
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'connected' }];
    backend.add('remote://nas/', { kind: 'directory' });
    await useDrives().refresh();
    backend.networkServers = [{ ...NAS, services: [{ ...NAS.services[0]!, remote: 'nas' }] }];
    turn(true);
    await expect.poll(() => rowButton('Network', 'truenas')?.textContent ?? '').toContain('Added');
    await userEvent.click(rowButton('Network', 'truenas') as HTMLElement);
    await expect.poll(() => usePane('left').location).toBe('remote://nas/');
    expect(useRemoteDialog().isOpen).toBe(false);
  });

  it('reads the servers again when a remote is added', async () => {
    backend.networkServers = [NAS];
    turn(true);
    await expect.poll(() => rowButton('Network', 'truenas')?.textContent ?? '').toContain('SMB');
    backend.networkServers = [{ ...NAS, services: [{ ...NAS.services[0]!, remote: 'nas' }] }];
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'connected' }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Network', 'truenas')?.textContent ?? '').toContain('Added');
  });

  it('offers each way in from its menu, and its address to copy', async () => {
    backend.networkServers = [BOX];
    turn(true);
    await expect.poll(() => rowButton('Network', 'box')).not.toBeNull();
    openMenu(rowButton('Network', 'box'));
    await expect.poll(() => menuItem('Connect over SMB…')).not.toBeNull();
    expect(menuItem('Connect over SFTP…')).not.toBeNull();
    expect(menuItem('Open')).toBeNull();
    expect(menuItem('Copy address')).not.toBeNull();
    await userEvent.click(menuItem('Connect over SFTP…') as HTMLElement);
    const remoteDialog = useRemoteDialog();
    await expect.poll(() => remoteDialog.isOpen).toBe(true);
    expect(remoteDialog.address).toBe('sftp://10.0.0.30:2222');
    expect(remoteDialog.name).toBe('box');
  });

  it('offers to open an added server from its menu, and to add its other way in', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', status: 'connected' }];
    backend.add('remote://box/', { kind: 'directory' });
    await useDrives().refresh();
    backend.networkServers = [{ ...BOX, services: [{ ...BOX.services[0]!, remote: 'box' }, BOX.services[1]!] }];
    turn(true);
    await expect.poll(() => rowButton('Network', 'box')?.textContent ?? '').toContain('Added');
    openMenu(rowButton('Network', 'box'));
    await expect.poll(() => menuItem('Open')).not.toBeNull();
    expect(menuItem('Open in new tab')).not.toBeNull();
    expect(menuItem('Connect over SMB…')).toBeNull();
    expect(menuItem('Connect over SFTP…')).not.toBeNull();
  });
});

describe('creating from sidebar folders', () => {
  async function choose(section: string, label: string, command: string) {
    await expect.poll(() => rowButton(section, label)).not.toBeNull();
    openMenu(rowButton(section, label));
    await expect.poll(() => menuItem(command)).not.toBeNull();
    await userEvent.click(menuItem(command)!);
  }

  it('creates inside a folder favourite and reveals in the pane that was active', async () => {
    useWorkspace().focusPane('right');
    await choose('Favorites', 'docs', 'New folder…');
    await expect.poll(() => dialog()?.textContent).toContain('New folder in docs');
    await expect.poll(() => document.activeElement).toBe(dialogField());
    await userEvent.keyboard('plans{Enter}');
    const path = `${HOME}/docs/plans`;
    await expect.poll(() => backend.has(path)).toBe(true);
    expect(usePane('right').location).toBe(HOME);
    useWorkspace().focusPane('left');
    const reveal = () => [...strip()!.querySelectorAll('button')].find((button) => button.textContent?.includes('Show in Folder'));
    await expect.poll(reveal).toBeDefined();
    await userEvent.click(reveal()!);
    await expect.poll(() => usePane('right').focused?.path).toBe(path);
    expect(usePane('left').location).toBe(HOME);
  });

  it('omits creation on a file favourite and on the top of an SMB server', async () => {
    backend.favorite(`${HOME}/todo.txt`, 'favorites', true);
    await useLibrary().load();
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'connected', rootListsShares: true }];
    await useDrives().refresh();
    for (const [section, label] of [['Favorites', 'todo.txt'], ['Remote Storage', 'NAS']] as const) {
      await expect.poll(() => rowButton(section, label)).not.toBeNull();
      openMenu(rowButton(section, label));
      await expect.poll(menu).not.toBeNull();
      expect(menuItem('New folder…')).toBeNull();
      expect(menuItem('New file…')).toBeNull();
      await userEvent.keyboard('{Escape}');
      await expect.poll(menu).toBeNull();
    }
    backend.favorite('remote://nas/media');
    await useLibrary().load();
    await choose('Favorites', 'media', 'New file…');
    await expect.poll(() => dialog()?.textContent).toContain('New file in media');
    await userEvent.keyboard('{Escape}');
    expect(backend.callsOf('file_create')).toHaveLength(0);
  });

  it('authenticates before naming, then writes in the SFTP login folder', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', scheme: 'sftp', home: 'home/lee', status: 'authRequired', code: '123456' }];
    await useDrives().refresh();
    await choose('Remote Storage', 'Box', 'New file…');
    await expect.poll(() => dialog()?.textContent).toContain('Sign in to Box');
    expect(backend.callsOf('entry_exists')).toHaveLength(0);
    await userEvent.keyboard('123456{Enter}');
    await expect.poll(() => dialog()?.textContent).toContain('New file in lee');
    await expect.poll(() => document.activeElement).toBe(dialogField());
    await userEvent.keyboard('readme{Enter}');
    await expect.poll(() => backend.has('remote://box/home/lee/readme')).toBe(true);
    expect(backend.has('remote://box/readme')).toBe(false);
  });

  it('stops on cancelled sign-in and on a failed home lookup', async () => {
    backend.remotes = [{ id: 'box', name: 'Box', scheme: 'sftp', status: 'authRequired', code: '123456' }];
    await useDrives().refresh();
    await choose('Remote Storage', 'Box', 'New folder…');
    await expect.poll(() => dialog()?.textContent).toContain('Sign in to Box');
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => strip()?.textContent).toContain('cancelled');
    expect(backend.callsOf('remote_home')).toHaveLength(0);
    backend.remotes = [{ id: 'box', name: 'Box', scheme: 'sftp', status: 'connected' }];
    await useDrives().refresh();
    // The connection disappears before the destination can be resolved.
    backend.remotes = [];
    await choose('Remote Storage', 'Box', 'New folder…');
    await expect.poll(() => strip()?.textContent).toContain('No such remote');
    expect(dialog()).toBeNull();
    expect(backend.callsOf('folder_create')).toHaveLength(0);
  });
});
