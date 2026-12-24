import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { HostKey, Identities_Serialize, RemoteCaps, RemoteChanges_Deserialize, RemoteConfig_Deserialize, RemoteSettings_Serialize } from '@/api/bindings';
import { usePane } from '@/stores/pane';
import { useRemoteDialog } from '@/stores/remoteDialog';
import '@/theme/app.css';
import DialogHost from './DialogHost.vue';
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
  rootListsShares: false,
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
};

let calls: Call[];
/** The saved remotes' settings `remote_get` gives, by id. */
let settings: Record<string, RemoteSettings_Serialize>;
/** What `remote_update` does with an edit; by default it saves it. */
let update: (id: string, changes: RemoteChanges_Deserialize) => Promise<unknown>;
/** What `remote_add` does with a config; by default it saves it. */
let save: (config: RemoteConfig_Deserialize) => Promise<unknown>;
/** The server key waiting to be trusted, and where a remote opens, by id. */
let hostKey: HostKey | null;
let homes: Record<string, string>;
let sshKeys: Identities_Serialize;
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
  settings = {};
  update = async (id, changes) => saved({ id, name: changes.name, scheme: settings[id]?.scheme ?? 'smb', root: changes.root ?? null });
  hostKey = null;
  homes = {};
  sshKeys = { agent: [], agentError: null, files: [] };
  mockIPC(async (cmd, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    calls.push({ cmd, args });
    switch (cmd) {
      case 'remote_add':
        return save(args.config as RemoteConfig_Deserialize);
      case 'remote_get':
        return settings[args.id as string] ?? Promise.reject({ code: 'remote_config', message: 'No such remote.', path: null });
      case 'remote_update':
        return update(args.id as string, args.changes as RemoteChanges_Deserialize);
      case 'remote_home':
        return homes[args.id as string] ?? `remote://${args.id as string}/`;
      case 'remote_host_key':
        return hostKey;
      case 'remote_trust_host_key':
        hostKey = null;
        return null;
      case 'ssh_identities':
        return sshKeys;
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
  // DialogHost mounts first, as in App.vue.
  const dialogsHost = document.createElement('div');
  document.body.append(dialogsHost);
  const dialogs = createVaporApp(DialogHost);
  dialogs.use(pinia);
  dialogs.mount(dialogsHost);
  const host = document.createElement('div');
  document.body.append(host);
  const app = createVaporApp(RemoteDialog);
  app.use(pinia);
  app.mount(host);
  unmount = () => {
    app.unmount();
    dialogs.unmount();
    host.remove();
    dialogsHost.remove();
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
    await expect.poll(() => callsOf('remote_add').length).toBe(1);
    expect(callsOf('remote_add')[0]?.config).toEqual({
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
    expect(order.lastIndexOf('drives_list')).toBeGreaterThan(order.indexOf('remote_add'));
  });

  it('connects to an SMB server alone, named after it', async () => {
    useRemoteDialog().open();
    await pick('SMB');
    await fill('remote-smb-host', '10.0.0.20');
    await fill('remote-smb-username', 'justin');
    await fill('remote-smb-password', 'hunter2');
    expect(field('remote-name')?.placeholder).toBe('10.0.0.20');
    expect(dialog()?.textContent).toContain('Leave empty for all the server’s shares.');

    await click(buttonNamed('Connect'));
    await expect.poll(() => callsOf('remote_add').length).toBe(1);
    expect(callsOf('remote_add')[0]?.config).toEqual({
      id: '10-0-0-20',
      name: '10.0.0.20',
      scheme: 'smb',
      root: null,
      options: { endpoint: 'smb://10.0.0.20', username: 'justin', password: 'hunter2' },
    });
    await expect.poll(() => usePane('left').location).toBe('remote://10-0-0-20/');
  });

  it('starts with the address and name it was opened with, as for a server found on the network', async () => {
    useRemoteDialog().open('smb://10.0.0.20', 'truenas');
    await expect.poll(() => field('remote-address-address')?.value).toBe('smb://10.0.0.20');
    expect(field('remote-name')?.value).toBe('truenas');
    await fill('remote-address-username', 'justin');
    await fill('remote-address-password', 'hunter2');
    await click(buttonNamed('Connect'));
    await expect.poll(() => callsOf('remote_add').length).toBe(1);
    expect(callsOf('remote_add')[0]?.config).toMatchObject({
      name: 'truenas',
      scheme: 'smb',
      options: { endpoint: 'smb://10.0.0.20', username: 'justin', password: 'hunter2' },
    });

    // Opened again without them, it starts empty.
    useRemoteDialog().open();
    await expect.poll(() => field('remote-address-address')?.value).toBe('');
    expect(field('remote-name')?.value).toBe('');
  });

  it('reads a typed address into its provider', async () => {
    useRemoteDialog().open();
    await fill('remote-address-address', 'smb://justin@nas/media/photos');
    await fill('remote-address-password', 'hunter2');
    await fill('remote-name', 'Photos');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => callsOf('remote_add').length).toBe(1);
    expect(callsOf('remote_add')[0]?.config).toEqual({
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
    await fill('remote-smb-folder', 'photos');
    await click(buttonNamed('Connect'));
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Choose a share for the folder.');
    expect(document.activeElement?.id).toBe('remote-smb-share');
    expect(field('remote-smb-share')?.getAttribute('aria-invalid')).toBe('true');
    expect(callsOf('remote_add')).toEqual([]);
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
    expect(callsOf('remote_add')[0]?.config).toMatchObject({ scheme: 'ftp', options: { endpoint: 'ftp://ftp.example.com' } });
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

describe('Connect to Server, SFTP', () => {
  const KEY: HostKey = { host: 'box', port: 2222, algorithm: 'ssh-ed25519', fingerprint: 'SHA256:7xq2pL0mVd9fYc3kR4sT8uWbN1eHgJ6aZoQiXyMvC5E' };
  const select = (id: string) => document.getElementById(id) as HTMLSelectElement | null;
  /** The dialog asking to trust a server's key, once it's open. */
  const trustDialog = () => [...document.querySelectorAll<HTMLElement>('[role=dialog]')].find((each) => each.textContent?.includes('Trust this server?')) ?? null;
  const trustButton = (name: string) =>
    [...(trustDialog()?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((button) => button.textContent?.trim() === name) ?? null;

  async function signIn(how: string): Promise<void> {
    await expect.poll(() => select('remote-sftp-signIn')).not.toBeNull();
    await userEvent.selectOptions(select('remote-sftp-signIn') as HTMLSelectElement, how);
  }

  it('signs in with the SSH settings unless told otherwise, showing only what each way needs', async () => {
    useRemoteDialog().open();
    await pick('SFTP');
    await fill('remote-sftp-host', 'agents');
    expect(select('remote-sftp-signIn')?.value).toBe('ssh');
    // A choice always has a value, so it's never marked optional.
    expect(document.querySelector('label[for=remote-sftp-signIn]')?.textContent?.trim()).toBe('Sign in with');
    expect(field('remote-sftp-password')).toBeNull();
    await signIn('password');
    await expect.poll(() => field('remote-sftp-password')).not.toBeNull();
    expect(field('remote-sftp-password')?.type).toBe('password');
    await signIn('ssh');
    await expect.poll(() => field('remote-sftp-password')).toBeNull();
    await click(buttonNamed('Connect'));
    await expect.poll(() => callsOf('remote_add').length).toBe(1);
    expect(callsOf('remote_add')[0]?.config).toMatchObject({ scheme: 'sftp', root: null, options: { endpoint: 'ssh://agents', auth: 'ssh' } });
  });

  it('lists the agent’s keys and signs in with the one chosen', async () => {
    sshKeys = {
      agent: [
        { fingerprint: 'SHA256:aaaaaaaaaaaaaaaaaaaa', algorithm: 'ssh-ed25519', comment: 'Work' },
        { fingerprint: 'SHA256:bbbbbbbbbbbbbbbbbbbb', algorithm: 'ssh-rsa', comment: 'Home' },
      ],
      agentError: null,
      files: [],
    };
    useRemoteDialog().open();
    await pick('SFTP');
    await fill('remote-sftp-host', 'box:2222');
    await signIn('agent');
    await expect.poll(() => [...(select('remote-sftp-agentKey')?.options ?? [])].map((option) => option.textContent?.trim())).toEqual([
      'Choose a key',
      'Work · ED25519 · aaaaaaaaaaaa',
      'Home · RSA · bbbbbbbbbbbb',
    ]);
    expect(callsOf('ssh_identities').at(-1)).toEqual({ server: 'box' });
    await userEvent.selectOptions(select('remote-sftp-agentKey') as HTMLSelectElement, 'SHA256:bbbbbbbbbbbbbbbbbbbb');
    await click(buttonNamed('Connect'));
    await expect.poll(() => callsOf('remote_add').length).toBe(1);
    expect(callsOf('remote_add')[0]?.config).toMatchObject({
      options: { endpoint: 'ssh://box', port: '2222', auth: 'agent', identity: 'SHA256:bbbbbbbbbbbbbbbbbbbb' },
    });
  });

  it('says why there are no agent keys', async () => {
    sshKeys = { agent: [], agentError: 'No SSH agent is running.', files: [] };
    useRemoteDialog().open();
    await pick('SFTP');
    await signIn('agent');
    await expect.poll(() => document.getElementById('remote-sftp-agentKey-hint')?.textContent?.trim()).toBe('No SSH agent is running.');
  });

  it('offers the key files found, and asks for the passphrase of an encrypted one', async () => {
    sshKeys = {
      agent: [],
      agentError: null,
      files: [
        { path: '~/.ssh/id_ed25519', fingerprint: 'SHA256:cc', algorithm: 'ssh-ed25519', comment: 'me@desk', encrypted: false, publicOnly: false },
        { path: '~/.ssh/id_locked', fingerprint: 'SHA256:dd', algorithm: 'ssh-ed25519', comment: '', encrypted: true, publicOnly: false },
      ],
    };
    useRemoteDialog().open();
    await pick('SFTP');
    await fill('remote-sftp-host', 'box');
    await signIn('key');
    await expect.poll(() => [...(document.getElementById('remote-sftp-keyFile-found')?.querySelectorAll('option') ?? [])].map((option) => option.value)).toEqual([
      '~/.ssh/id_ed25519',
      '~/.ssh/id_locked',
    ]);
    await fill('remote-sftp-keyFile', '~/.ssh/id_ed25519');
    expect(field('remote-sftp-passphrase')).toBeNull();
    await fill('remote-sftp-keyFile', '~/.ssh/id_locked');
    await fill('remote-sftp-passphrase', 'open sesame');
    expect(field('remote-sftp-passphrase')?.type).toBe('password');
    await click(buttonNamed('Connect'));
    await expect.poll(() => callsOf('remote_add').length).toBe(1);
    expect(callsOf('remote_add')[0]?.config).toMatchObject({ options: { auth: 'key', key: '~/.ssh/id_locked', passphrase: 'open sesame' } });
  });

  it('asks to trust a new server’s key, then saves it and opens the login folder', async () => {
    let tries = 0;
    save = async (config) => {
      tries += 1;
      if (hostKey) {
        throw { code: 'remote_host_key_unknown', message: 'Phyle hasn’t connected to box before.', path: null };
      }
      return saved(config);
    };
    hostKey = { ...KEY };
    homes = { box: 'remote://box/home/me' };
    useRemoteDialog().open('sftp://box:2222');
    await expect.poll(() => field('remote-address-address')?.value).not.toBe('');
    await fill('remote-name', 'Box');
    await click(buttonNamed('Connect'));
    await expect.poll(trustDialog).not.toBeNull();
    expect(trustDialog()?.textContent).toContain('Phyle hasn’t connected to box:2222 before. Its ED25519 key is:');
    expect(trustDialog()?.textContent).toContain(KEY.fingerprint);
    await click(trustButton('Trust and connect'));
    await expect.poll(() => callsOf('remote_trust_host_key')).toEqual([{ id: 'box', fingerprint: KEY.fingerprint }]);
    await expect.poll(() => usePane('left').location).toBe('remote://box/home/me');
    expect(tries).toBe(2);
    expect(dialog()).toBeNull();
  });

  it('draws the trust prompt over Connect to Server, where it can be clicked', async () => {
    save = async () => {
      throw { code: 'remote_host_key_unknown', message: 'Phyle hasn’t connected to box before.', path: null };
    };
    hostKey = { ...KEY };
    useRemoteDialog().open('sftp://box');
    await expect.poll(() => field('remote-address-address')?.value).not.toBe('');
    await click(buttonNamed('Connect'));
    await expect.poll(trustDialog).not.toBeNull();
    // What's drawn at the prompt's centre is the prompt.
    const atCentre = () => {
      const box = (trustDialog() as HTMLElement).getBoundingClientRect();
      return document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2)?.closest('[role=dialog]');
    };
    await expect.poll(atCentre).toBe(trustDialog());
    await click(trustButton('Trust and connect'));
    await expect.poll(() => callsOf('remote_trust_host_key').length).toBe(1);
  });

  it('leaves the failure showing when the key isn’t trusted', async () => {
    save = async () => {
      throw { code: 'remote_host_key_unknown', message: 'Phyle hasn’t connected to box before.', path: null };
    };
    hostKey = { ...KEY };
    useRemoteDialog().open('sftp://box');
    await expect.poll(() => field('remote-address-address')?.value).not.toBe('');
    await click(buttonNamed('Connect'));
    await expect.poll(trustDialog).not.toBeNull();
    await click(trustButton('Cancel'));
    await expect.poll(() => dialog()?.querySelector('[role=alert]')?.textContent?.trim()).toBe('Phyle hasn’t connected to box before.');
    expect(callsOf('remote_trust_host_key')).toEqual([]);
    expect(callsOf('remote_add').length).toBe(1);
  });
});

describe('Editing a saved remote', () => {
  const NAS: RemoteSettings_Serialize = {
    id: 'nas',
    name: 'NAS',
    scheme: 'smb',
    root: 'photos',
    options: { endpoint: 'smb://nas/media', username: 'justin' },
    secrets: ['password'],
  };
  const KEY: HostKey = { host: 'box', port: 22, algorithm: 'ssh-ed25519', fingerprint: 'SHA256:7xq2pL0mVd9fYc3kR4sT8uWbN1eHgJ6aZoQiXyMvC5E' };
  const trustDialog = () => [...document.querySelectorAll<HTMLElement>('[role=dialog]')].find((each) => each.textContent?.includes('Trust this server?')) ?? null;
  const trustButton = (name: string) =>
    [...(trustDialog()?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((button) => button.textContent?.trim() === name) ?? null;

  it('fills the form from the saved settings, keeps the saved password, and saves the change', async () => {
    settings = { nas: NAS };
    await useRemoteDialog().edit('nas');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Edit “NAS”');
    expect([...document.querySelectorAll('[role=tab]')].map((tab) => tab.textContent?.trim())).toEqual(['SMBWindows and NAS shares']);
    expect(field('remote-smb-host')?.value).toBe('nas');
    expect(field('remote-smb-share')?.value).toBe('media');
    expect(field('remote-smb-folder')?.value).toBe('photos');
    expect(field('remote-smb-username')?.value).toBe('justin');
    expect(field('remote-smb-password')?.value).toBe('');
    expect(field('remote-smb-password')?.placeholder).toBe('Saved, leave blank to keep');
    expect(field('remote-name')?.value).toBe('NAS');

    await fill('remote-smb-share', 'films');
    await click(buttonNamed('Save'));

    await expect.poll(() => callsOf('remote_update').length).toBe(1);
    expect(callsOf('remote_update')[0]).toEqual({
      id: 'nas',
      changes: { name: 'NAS', root: 'photos', options: { endpoint: 'smb://nas/films', username: 'justin' }, clear: [] },
    });
    await expect.poll(dialog).toBeNull();
    expect(callsOf('remote_add')).toEqual([]);
  });

  it('stays open with the backend’s reason when a job holds the remote', async () => {
    settings = { nas: NAS };
    update = async () => {
      throw { code: 'remote_busy', message: 'Wait for “Copying 3 items” to finish first.', path: null };
    };
    await useRemoteDialog().edit('nas');
    await fill('remote-smb-host', 'nas2');
    await click(buttonNamed('Save'));
    await expect.poll(() => dialog()?.querySelector('[role=alert]')?.textContent?.trim()).toBe('Wait for “Copying 3 items” to finish first.');
    expect(buttonNamed('Save')?.disabled).toBe(false);
  });

  it('asks to trust a jump host’s key, then the server’s', async () => {
    settings = { box: { id: 'box', name: 'Box', scheme: 'sftp', root: null, options: { endpoint: 'ssh://box', auth: 'ssh' }, secrets: [] } };
    let tries = 0;
    update = async (id, changes) => {
      tries += 1;
      if (tries <= 2) {
        hostKey = { ...KEY, host: tries === 1 ? 'jump' : 'box' };
        throw { code: 'remote_host_key_unknown', message: 'Phyle hasn’t connected to this server before.', path: null };
      }
      return saved({ id, name: changes.name, scheme: 'sftp', root: null });
    };
    await useRemoteDialog().edit('box');
    await fill('remote-sftp-port', '2222');
    await click(buttonNamed('Save'));
    await expect.poll(() => trustDialog()?.textContent ?? '').toContain('jump');
    await click(trustButton('Trust and connect'));
    await expect.poll(() => callsOf('remote_trust_host_key').length).toBe(1);
    await expect.poll(() => trustDialog()?.textContent ?? '').toContain('box');
    await click(trustButton('Trust and connect'));
    await expect.poll(dialog).toBeNull();
    expect(tries).toBe(3);
    expect(callsOf('remote_trust_host_key').length).toBe(2);
  });

  it('won’t open on settings the form can’t show', async () => {
    settings = { dav: { id: 'dav', name: 'Dav', scheme: 'webdav', root: null, options: {}, secrets: ['endpoint'] } };
    await useRemoteDialog().edit('dav');
    expect(useRemoteDialog().isOpen).toBe(false);
    expect(callsOf('remote_get')).toEqual([{ id: 'dav' }]);
  });
});
