import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { Entry } from '@/model/entry';
import { useDrives } from '@/stores/drives';
import { useNotices } from '@/stores/notices';
import { usePermissions } from '@/stores/permissions';
import '@/theme/app.css';
import DialogHost from './DialogHost.vue';
import PermissionsDialog from './PermissionsDialog.vue';
import { answerListing } from '@/testing/listing';

interface Call {
  readonly cmd: string;
  readonly args: Record<string, unknown>;
}

const DOCS = '/home/test/docs';
const LOCKED = '/root/notes.txt';
const SUDO_PASSWORD = 'secret';
/** A folder on a remote that's a folder on this machine. */
const SHARED = 'remote://share/photos';

let calls: Call[];
/** Each item's mode, by path. */
let modes: Map<string, number>;
/** Items changing needs sudo for. */
let denied: Set<string>;
/** What `drives_list` answers. */
let drives: unknown[];
let unmount: () => void;

const rwx = (bits: number) => ({ read: (bits & 4) !== 0, write: (bits & 2) !== 0, execute: (bits & 1) !== 0 });

const entryAt = (path: string, kind: Entry['kind']): Entry => ({
  name: path.split('/').at(-1) ?? path,
  path,
  kind,
  size: null,
  modifiedAt: null,
  isHidden: false,
  isSymlink: false,
  isReadonly: false,
  tagColor: null,
});

const callsOf = (cmd: string) => calls.filter((call) => call.cmd === cmd).map((call) => call.args);
const dialogTitled = (title: string) =>
  [...document.querySelectorAll<HTMLElement>('[role=dialog]')].find((each) => each.textContent?.includes(title)) ?? null;
const permissionsDialog = () => dialogTitled('Permissions of');
const octal = () => document.getElementById('permissions-octal') as HTMLInputElement | null;
const symbolic = () => permissionsDialog()?.querySelector('[data-symbolic]')?.textContent?.trim();
const box = (name: string) => permissionsDialog()?.querySelector<HTMLInputElement>(`input[aria-label="${name}"]`) ?? null;
const specialBox = (label: string) =>
  [...(permissionsDialog()?.querySelectorAll('label') ?? [])].find((each) => each.textContent?.trim().startsWith(label))?.querySelector('input') ?? null;
const buttonNamed = (name: string) =>
  [...(permissionsDialog()?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((button) => button.textContent?.trim() === name) ?? null;
/** Which of the nine boxes are ticked, as `ls -l` letters. */
const ticked = () =>
  ['Owner', 'Group', 'Others']
    .flatMap((who) => ['read', 'write', 'execute'].map((right) => (box(`${who} can ${right}`)?.checked ? right[0] : '-')))
    .join('')
    .replace(/e/g, 'x');

async function click(element: HTMLElement | null | undefined): Promise<void> {
  expect(element).toBeTruthy();
  await userEvent.click(element as HTMLElement);
}

function mount(component: Parameters<typeof createVaporApp>[0], pinia: ReturnType<typeof createPinia>): () => void {
  const host = document.createElement('div');
  document.body.append(host);
  const app = createVaporApp(component);
  app.use(pinia);
  app.mount(host);
  return () => {
    app.unmount();
    host.remove();
  };
}

beforeEach(() => {
  calls = [];
  modes = new Map([
    [DOCS, 0o755],
    [LOCKED, 0o644],
    ['remote://nas/song.flac', 0o644],
    [SHARED, 0o755],
  ]);
  denied = new Set([LOCKED]);
  drives = [];
  mockIPC((cmd, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    calls.push({ cmd, args });
    switch (cmd) {
      case 'entry_details': {
        const path = args.path as string;
        const mode = modes.get(path) ?? 0o644;
        return {
          path,
          kind: path === DOCS || path === SHARED ? 'directory' : 'file',
          size: null,
          modifiedAt: null,
          createdAt: null,
          accessedAt: null,
          isHidden: false,
          isSymlink: false,
          isReadonly: false,
          permissions: {
            owner: rwx(mode >> 6),
            group: rwx(mode >> 3),
            others: rwx(mode),
            symbolic: '',
            octal: '',
            mode: 0o100000 | mode,
            ownerName: 'test',
            groupName: 'users',
            uid: 1000,
            gid: 100,
          },
        };
      }
      case 'entry_chmod': {
        const path = args.path as string;
        if (denied.has(path)) {
          if (args.sudoPassword === null || args.sudoPassword === undefined) {
            throw { code: 'denied', message: 'Operation not permitted (os error 1)', path };
          }
          if (args.sudoPassword !== SUDO_PASSWORD) {
            throw { code: 'sudo_rejected', message: 'sudo did not accept the password.', path: null };
          }
        }
        modes.set(path, args.mode as number);
        return null;
      }
      case 'drives_list':
        return drives;
      case 'folder_list':
        return answerListing(args, []);
      default:
        return null;
    }
  });
  const pinia = createPinia();
  setActivePinia(pinia);
  // DialogHost mounts first, as in App.vue.
  const unmounts = [mount(DialogHost, pinia), mount(PermissionsDialog, pinia)];
  unmount = () => unmounts.forEach((each) => each());
});

afterEach(() => {
  unmount();
  clearMocks();
});

describe('the Permissions dialog', () => {
  it('shows the mode, its owner and group', async () => {
    void usePermissions().open(entryAt(DOCS, 'directory'));
    await expect.poll(() => octal()?.value).toBe('755');
    expect(ticked()).toBe('rwxr-xr-x');
    expect(symbolic()).toBe('rwxr-xr-x');
    expect(permissionsDialog()?.querySelector('[data-owner]')?.textContent?.trim()).toBe('test (1000)');
    expect(permissionsDialog()?.querySelector('[data-group]')?.textContent?.trim()).toBe('users (100)');
    expect(callsOf('entry_details')).toEqual([{ path: DOCS, sudoPassword: null }]);
    await expect.poll(() => document.activeElement?.id).toBe('permissions-octal');
  });

  it('keeps the boxes and the octal field in step, and applies the mode', async () => {
    void usePermissions().open(entryAt(DOCS, 'directory'));
    await expect.poll(() => octal()?.value).toBe('755');

    await click(box('Group can write'));
    expect(octal()?.value).toBe('775');
    expect(symbolic()).toBe('rwxrwxr-x');

    await userEvent.fill(octal() as HTMLInputElement, '640');
    await expect.poll(ticked).toBe('rw-r-----');
    expect(symbolic()).toBe('rw-r-----');
    // The folder's owner loses execute, so it couldn't be opened.
    expect(permissionsDialog()?.textContent).toContain('can’t be opened');

    await userEvent.fill(octal() as HTMLInputElement, '4750');
    await expect.poll(() => specialBox('Set user ID')?.checked).toBe(true);
    expect(symbolic()).toBe('rwsr-x---');
    expect(permissionsDialog()?.textContent).not.toContain('can’t be opened');

    await click(specialBox('Sticky'));
    expect(octal()?.value).toBe('5750');

    await click(buttonNamed('Apply'));
    await expect.poll(permissionsDialog).toBeNull();
    expect(callsOf('entry_chmod')).toEqual([{ path: DOCS, mode: 0o5750, recursive: false, sudoPassword: null }]);
    expect(useNotices().current?.text).toBe('Changed the permissions of “docs” to 5750.');
  });

  it('says why half-typed octal can’t be applied', async () => {
    void usePermissions().open(entryAt(DOCS, 'directory'));
    await expect.poll(() => octal()?.value).toBe('755');
    await userEvent.fill(octal() as HTMLInputElement, '79');
    expect(ticked()).toBe('rwxr-xr-x');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => permissionsDialog()?.textContent ?? '').toContain('Octal digits go from 0 to 7.');
    expect(callsOf('entry_chmod')).toEqual([]);
  });

  it('changes everything inside a local folder when asked', async () => {
    void usePermissions().open(entryAt(DOCS, 'directory'));
    await expect.poll(() => octal()?.value).toBe('755');
    const inside = [...(permissionsDialog()?.querySelectorAll('label') ?? [])].find((each) => each.textContent?.includes('Change everything inside too'));
    await click(inside?.querySelector('input'));
    await click(buttonNamed('Apply'));
    await expect.poll(() => callsOf('entry_chmod')).toEqual([{ path: DOCS, mode: 0o755, recursive: true, sudoPassword: null }]);
    expect(useNotices().current?.text).toBe('Changed the permissions of “docs” and everything inside to 755.');
  });

  it('asks for the password when the change is denied, and tries again with it', async () => {
    void usePermissions().open(entryAt(LOCKED, 'file'));
    await expect.poll(() => octal()?.value).toBe('644');
    expect(permissionsDialog()?.textContent).not.toContain('Change everything inside too');
    await click(box('Others can read'));
    expect(octal()?.value).toBe('640');
    await click(buttonNamed('Apply'));

    await expect.poll(() => dialogTitled('Administrator password')).not.toBeNull();
    expect(dialogTitled('Administrator password')?.textContent).toContain('Changing the permissions of “notes.txt”');
    await expect.poll(() => (document.activeElement as HTMLInputElement | null)?.type).toBe('password');
    await userEvent.keyboard(`${SUDO_PASSWORD}{Enter}`);

    await expect.poll(permissionsDialog).toBeNull();
    expect(callsOf('entry_chmod').map((args) => args.sudoPassword)).toEqual([null, SUDO_PASSWORD]);
    expect(modes.get(LOCKED)).toBe(0o640);
  });

  it('keeps the dialog open with the reason when the password is cancelled', async () => {
    void usePermissions().open(entryAt(LOCKED, 'file'));
    await expect.poll(() => octal()?.value).toBe('644');
    await click(box('Others can read'));
    await click(buttonNamed('Apply'));
    await expect.poll(() => dialogTitled('Administrator password')).not.toBeNull();
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => permissionsDialog()?.querySelector('[role=alert]')?.textContent?.trim()).toBe('Operation not permitted (os error 1)');
    expect(buttonNamed('Apply')?.disabled).toBe(false);
  });

  it('offers no Apply on a remote without Unix permissions', async () => {
    drives = [
      {
        name: 'NAS',
        path: 'remote://nas/',
        devicePath: null,
        detail: 'WEBDAV',
        isRemovable: false,
        isMounted: true,
        isEncrypted: false,
        needsUnlock: false,
        capabilities: { hasPosixPermissions: false },
        health: { status: 'connected', message: null, checkedAt: 1 },
      },
    ];
    await useDrives().refresh();
    void usePermissions().open(entryAt('remote://nas/song.flac', 'file'));
    await expect.poll(() => permissionsDialog()?.textContent ?? '').toContain('Phyle can’t change permissions on “NAS”');
    expect(buttonNamed('Apply')).toBeNull();
    expect(octal()).toBeNull();
    expect(callsOf('entry_details')).toEqual([]);
  });

  it('works on a remote that reports Unix permissions', async () => {
    drives = [
      {
        name: 'NAS',
        path: 'remote://nas/',
        devicePath: null,
        detail: 'SFTP',
        isRemovable: false,
        isMounted: true,
        isEncrypted: false,
        needsUnlock: false,
        capabilities: { hasPosixPermissions: true },
        health: { status: 'connected', message: null, checkedAt: 1 },
      },
    ];
    await useDrives().refresh();
    void usePermissions().open(entryAt('remote://nas/song.flac', 'file'));
    await expect.poll(() => octal()?.value).toBe('644');
    await click(box('Group can write'));
    await click(buttonNamed('Apply'));
    await expect.poll(() => callsOf('entry_chmod')).toEqual([{ path: 'remote://nas/song.flac', mode: 0o664, recursive: false, sudoPassword: null }]);
  });

  it('offers everything inside and sudo on a remote that is a folder on this machine', async () => {
    drives = [
      {
        name: 'Share',
        path: 'remote://share/',
        devicePath: null,
        detail: 'Folder',
        isRemovable: false,
        isMounted: true,
        isEncrypted: false,
        needsUnlock: false,
        capabilities: { hasPosixPermissions: true, isMountBacked: true },
        health: { status: 'connected', message: null, checkedAt: 1 },
      },
    ];
    denied.add(SHARED);
    await useDrives().refresh();
    void usePermissions().open(entryAt(SHARED, 'directory'));
    await expect.poll(() => octal()?.value).toBe('755');
    const inside = [...(permissionsDialog()?.querySelectorAll('label') ?? [])].find((each) => each.textContent?.includes('Change everything inside too'));
    await click(inside?.querySelector('input'));
    await click(buttonNamed('Apply'));

    await expect.poll(() => dialogTitled('Administrator password')).not.toBeNull();
    await expect.poll(() => (document.activeElement as HTMLInputElement | null)?.type).toBe('password');
    await userEvent.keyboard(`${SUDO_PASSWORD}{Enter}`);
    await expect.poll(permissionsDialog).toBeNull();
    expect(callsOf('entry_chmod')).toEqual([
      { path: SHARED, mode: 0o755, recursive: true, sudoPassword: null },
      { path: SHARED, mode: 0o755, recursive: true, sudoPassword: SUDO_PASSWORD },
    ]);
  });

  it('offers neither on a remote with Unix permissions that is elsewhere', async () => {
    drives = [
      {
        name: 'NAS',
        path: 'remote://nas/',
        devicePath: null,
        detail: 'SFTP',
        isRemovable: false,
        isMounted: true,
        isEncrypted: false,
        needsUnlock: false,
        capabilities: { hasPosixPermissions: true, isMountBacked: false },
        health: { status: 'connected', message: null, checkedAt: 1 },
      },
    ];
    denied.add('remote://nas/song.flac');
    await useDrives().refresh();
    void usePermissions().open(entryAt('remote://nas/song.flac', 'file'));
    await expect.poll(() => octal()?.value).toBe('644');
    await click(box('Group can write'));
    await click(buttonNamed('Apply'));
    await expect.poll(() => permissionsDialog()?.querySelector('[role=alert]')?.textContent?.trim()).toBe('Operation not permitted (os error 1)');
    expect(dialogTitled('Administrator password')).toBeNull();
    expect(callsOf('entry_chmod')).toHaveLength(1);
  });
});
