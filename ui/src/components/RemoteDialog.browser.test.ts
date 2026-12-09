import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { RemoteCaps, RemoteConfig_Deserialize } from '@/api/bindings';
import { usePane } from '@/stores/pane';
import { useRemoteDialog } from '@/stores/remoteDialog';
import '@/theme/app.css';
import RemoteDialog from './RemoteDialog.vue';
import { answerListing } from '@/testing/listing';

interface Call {
  readonly cmd: string;
  readonly args: Record<string, unknown>;
}

const CAPS: RemoteCaps = {
  canRead: true,
  canWrite: true,
  canCreateFolders: true,
  canRename: true,
  canDelete: true,
  canRecursiveDelete: true,
  canServerSideCopy: true,
  canStreamMedia: true,
  canSearchFilenames: true,
  canSearchContent: true,
  hasPosixPermissions: true,
  hasOwnerGroup: true,
  hasSymlinks: true,
  isMountBacked: true,
  needsMount: true,
};

let calls: Call[];
/** What `remote_save` does with a config; by default it saves it. */
let save: (config: RemoteConfig_Deserialize) => Promise<unknown>;
let unmount: () => void;

const saved = (config: RemoteConfig_Deserialize) => ({
  id: config.id,
  name: config.name,
  scheme: config.scheme,
  path: `remote://${config.id}/`,
  root: config.root ?? null,
  capabilities: CAPS,
  health: { status: 'idle', message: null, checkedAt: 1 },
});

const callsOf = (cmd: string) => calls.filter((call) => call.cmd === cmd).map((call) => call.args);
const dialog = () => document.querySelector<HTMLElement>('[role=dialog]');
const field = (id: string) => document.getElementById(id) as HTMLInputElement | null;
const buttonNamed = (name: string) =>
  [...(dialog()?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((button) => button.textContent?.trim() === name) ?? null;
const tabNamed = (name: string) =>
  [...document.querySelectorAll<HTMLElement>('[role=tab]')].find((tab) => tab.textContent?.trim().startsWith(name)) ?? null;

/** Types into a field of the dialog, failing when it isn't there. */
async function fill(id: string, text: string): Promise<void> {
  await expect.poll(() => field(id)).not.toBeNull();
  await userEvent.fill(field(id) as HTMLInputElement, text);
}

async function click(element: HTMLElement | null): Promise<void> {
  expect(element).not.toBeNull();
  await userEvent.click(element as HTMLElement);
}

/** Picks a provider in the list. */
async function pick(name: string): Promise<void> {
  await expect.poll(() => tabNamed(name)).not.toBeNull();
  await click(tabNamed(name));
}

beforeEach(() => {
  calls = [];
  save = async (config) => saved(config);
  mockIPC(async (cmd, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    calls.push({ cmd, args });
    switch (cmd) {
      case 'remote_save':
        return save(args.config as RemoteConfig_Deserialize);
      case 'drives_list':
        return [];
      case 'folder_list':
        return answerListing(args, []);
      case 'watch_folders':
        return args.paths ?? [];
      default:
        return null;
    }
  });
  const pinia = createPinia();
  setActivePinia(pinia);
  const host = document.createElement('div');
  document.body.append(host);
  const app = createVaporApp(RemoteDialog);
  app.use(pinia);
  app.mount(host);
  unmount = () => {
    app.unmount();
    host.remove();
  };
});

afterEach(() => {
  unmount();
  clearMocks();
});

describe('Connect to Server', () => {
  it('starts on Server Address, with its field focused', async () => {
    useRemoteDialog().open();
    await expect.poll(() => document.activeElement?.id).toBe('remote-address-address');
    expect(dialog()?.textContent).toContain('Connect to Server');
  });

  it('connects to an SMB share, then opens it in the active pane', async () => {
    useRemoteDialog().open();
    await pick('SMB');
    await fill('remote-smb-host', 'nas');
    await fill('remote-smb-share', 'media');
    await fill('remote-smb-username', 'justin');
    await fill('remote-smb-password', 'hunter2');
    expect(field('remote-smb-password')?.type).toBe('password');
    expect(field('remote-smb-password')?.autocomplete).toBe('off');
    expect(field('remote-name')?.placeholder).toBe('media on nas');

    await click(buttonNamed('Connect'));
    await expect.poll(() => callsOf('remote_save').length).toBe(1);
    expect(callsOf('remote_save')[0]?.config).toEqual({
      id: 'media-on-nas',
      name: 'media on nas',
      scheme: 'smb',
      root: null,
      options: { endpoint: 'smb://nas/media', username: 'justin', password: 'hunter2' },
    });
    await expect.poll(dialog).toBeNull();
    await expect.poll(() => usePane('left').location).toBe('remote://media-on-nas/');
    // The sidebar reads the remotes again after the save.
    const order = calls.map((call) => call.cmd);
    expect(order.lastIndexOf('drives_list')).toBeGreaterThan(order.indexOf('remote_save'));
  });

  it('reads a typed address into its provider', async () => {
    useRemoteDialog().open();
    await fill('remote-address-address', 'smb://justin@nas/media/photos');
    await fill('remote-address-password', 'hunter2');
    await fill('remote-name', 'Photos');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => callsOf('remote_save').length).toBe(1);
    expect(callsOf('remote_save')[0]?.config).toEqual({
      id: 'photos',
      name: 'Photos',
      scheme: 'smb',
      root: 'photos',
      options: { endpoint: 'smb://nas/media', username: 'justin', password: 'hunter2' },
    });
    await expect.poll(() => usePane('left').location).toBe('remote://photos/');
  });

  it('fills a provider’s fields from the address when it’s picked', async () => {
    useRemoteDialog().open('sftp://me@host:2222/srv');
    await expect.poll(() => field('remote-address-address')?.value).toBe('sftp://me@host:2222/srv');
    await pick('SFTP');
    await expect.poll(() => field('remote-sftp-host')?.value).toBe('host');
    expect([field('remote-sftp-username')?.value, field('remote-sftp-port')?.value, field('remote-sftp-folder')?.value]).toEqual(['me', '2222', '/srv']);
  });

  it('says what’s missing before connecting', async () => {
    useRemoteDialog().open();
    await pick('SMB');
    await fill('remote-smb-host', 'nas');
    await click(buttonNamed('Connect'));
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Share is needed.');
    expect(document.activeElement?.id).toBe('remote-smb-share');
    expect(field('remote-smb-share')?.getAttribute('aria-invalid')).toBe('true');
    expect(callsOf('remote_save')).toEqual([]);
  });

  it('says “Connecting…” while the connection is checked', async () => {
    let finish: () => void = () => {};
    save = (config) => new Promise((resolve) => (finish = () => resolve(saved(config))));
    useRemoteDialog().open('ftp://ftp.example.com');
    await expect.poll(() => field('remote-address-address')?.value).toBe('ftp://ftp.example.com');
    await click(buttonNamed('Connect'));
    await expect.poll(() => buttonNamed('Connecting…')?.disabled).toBe(true);
    finish();
    await expect.poll(dialog).toBeNull();
    expect(callsOf('remote_save')[0]?.config).toMatchObject({ scheme: 'ftp', options: { endpoint: 'ftp://ftp.example.com' } });
  });

  it('shows a failed connection in the backend’s words, and stays open', async () => {
    const reason = 'nas refused the login for justin on share “media”. Either the password or domain is wrong, or justin has no access to this share.';
    save = async () => {
      throw { code: 'remote_login_refused', message: reason, path: 'remote://media-on-nas/' };
    };
    useRemoteDialog().open('smb://justin@nas/media');
    await expect.poll(() => field('remote-address-address')?.value).not.toBe('');
    await click(buttonNamed('Connect'));
    await expect.poll(() => dialog()?.querySelector('[role=alert]')?.textContent?.trim()).toBe(reason);
    expect(dialog()).not.toBeNull();
    expect(buttonNamed('Connect')?.disabled).toBe(false);
    expect(usePane('left').location).not.toBe('remote://media-on-nas/');
  });
});
