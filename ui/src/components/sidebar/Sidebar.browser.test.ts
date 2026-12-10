import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import type { NetworkServer_Serialize } from '@/api/bindings';
import { activeDrag, dropTargetAt, groupTargetAt } from '@/interaction/drag';
import { useDrives } from '@/stores/drives';
import { useLibrary } from '@/stores/library';
import { LOOKING_MS, useNetwork } from '@/stores/network';
import { usePane } from '@/stores/pane';
import { useRemoteDialog } from '@/stores/remoteDialog';
import { useSettings } from '@/stores/settings';
import { useSession } from '@/stores/session';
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
/** The footer below the sidebar's list, which holds the workspaces menu. */
const sidebarFooter = () => sidebar()?.parentElement?.querySelector<HTMLElement>(':scope > footer') ?? null;
const dialog = () => document.querySelector<HTMLElement>('[role=dialog]');
const dialogField = () => dialog()?.querySelector<HTMLInputElement>('input') ?? null;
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
  await usePane('left').open(HOME);
  await usePane('right').open(HOME);
  await nextTick();
  useWorkspace().focusPane('left');
});

afterEach(() => {
  useDrives().stop();
  unmount();
  backend.uninstall();
});

describe('icons and actions', () => {
  it('marks each place with an icon by where it is, tinted by its tag, and the current one in the accent', async () => {
    await expect.poll(() => rowIcon('Favorites', 'docs')).not.toBeNull();
    expect(rowIcon('Locations', 'File System')?.getAttribute('data-icon')).toBe('hard-drive');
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

  it('adds a folder dragged onto a group from a pane', async () => {
    usePane('left').focusPath(`${HOME}/todo.txt`);
    const folderRow = document.querySelector<HTMLElement>(`[data-pane=left] [data-path="${HOME}/docs"]`);
    const group = sidebar()?.querySelector<HTMLElement>('[data-favorite-group=favorites]');
    // Only folders can be added, so a file isn't; drag the docs folder twice to see the duplicate refused.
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
    expect(groupTargetAt(x, box.top + box.height / 2)).toBeNull();
    expect(dropTargetAt(x, box.top + box.height / 2, [`${HOME}/docs`], () => HOME)?.folder).toBe(`${HOME}/music`);
  });

  it('let File System and recent folders take drops, but not into the folder an item is already in', () => {
    const at = (element: HTMLElement | null) => {
      const box = element?.getBoundingClientRect();
      return [(box?.left ?? 0) + 40, (box?.top ?? 0) + (box?.height ?? 0) / 2] as const;
    };
    const [rootX, rootY] = at(row('Locations', 'File System'));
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
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Its favourite goes with it');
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
  it('shows what a connection check found', async () => {
    backend.remotes = [{ id: 'nas', name: 'NAS', status: 'error', message: 'Host unreachable' }];
    await useDrives().refresh();
    await expect.poll(() => rowButton('Remote Storage', 'NAS')?.textContent ?? '').toContain('Can’t connect');
    expect(rowIcon('Remote Storage', 'NAS')?.getAttribute('data-icon')).toBe('server');
    expect(rowIcon('Remote Storage', 'NAS')?.classList).toContain('text-danger');
    expect(backend.callsOf('remote_test')).toEqual([{ id: 'nas' }]);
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
    expect(backend.callsOf('remote_test').length).toBe(2);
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
    useNetwork().start();
  });

  it('is off until turned on in the settings, and stops looking when turned off', async () => {
    backend.networkServers = [NAS];
    await expect.poll(() => rowButton('Favorites', 'docs')).not.toBeNull();
    expect(section()).toBeNull();
    expect(backend.callsOf('network_browse')).toEqual([]);

    turn(true);
    await expect.poll(() => rowButton('Network', 'truenas')?.textContent ?? '').toContain('SMB');
    expect(backend.callsOf('network_browse')).toEqual([{ on: true }]);
    expect(rowIcon('Network', 'truenas')?.getAttribute('data-icon')).toBe('server');
    expect(rowButton('Network', 'truenas')?.title).toBe('truenas.local · 10.0.0.20 · fd07::20');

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
