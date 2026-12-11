import { defineStore } from 'pinia';
import { computed, ref, shallowRef } from 'vue';
import { commands, type Perms_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import { withSudo } from '@/api/sudo';
import type { Entry } from '@/model/entry';
import { parentOf, parseLocation } from '@/model/paths';
import { formatOctal, MODE_BITS } from '@/model/permissions';
import { useDrives } from './drives';
import { useNotices } from './notices';
import { canChange, useOperations } from './operations';

/** What the Permissions dialog shows. */
export type PermissionsView =
  | { readonly kind: 'loading' }
  /** Permissions can't be changed here, and why. */
  | { readonly kind: 'unsupported'; readonly reason: string }
  /** Reading the permissions failed, and why. */
  | { readonly kind: 'failed'; readonly reason: string }
  | {
      readonly kind: 'ready';
      readonly perms: Perms_Serialize;
      /** The mode as read, with only the permission and special bits. */
      readonly mode: number;
      readonly isFolder: boolean;
      /** Whether everything inside can be changed too: a folder on this machine that isn't a link. */
      readonly canRecurse: boolean;
    };

const messageOf = (failure: unknown) => (failure instanceof Error ? failure.message : String(failure));
const quoted = (text: string) => `“${text}”`;

/**
 * The Permissions dialog: the item it's open for, its permissions as read,
 * and changing them. Local items can always be changed; a remote's only
 * when it reports Unix permissions.
 */
export const usePermissions = defineStore('permissions', () => {
  const entry = shallowRef<Entry | null>(null);
  const view = shallowRef<PermissionsView>({ kind: 'loading' });
  const applying = ref(false);
  /** Why the last change failed, in the backend's words. */
  const failure = ref<string | null>(null);
  /** Counts openings, so a late answer for an earlier item is dropped. */
  let opening = 0;

  /**
   * Whether `path` is on this machine: a local path, or on a remote that's a
   * folder here. Changing everything inside, and sudo, work there.
   */
  function onThisMachine(path: string): boolean {
    const location = parseLocation(path);
    if (location?.kind === 'local') {
      return true;
    }
    if (location?.kind !== 'remote') {
      return false;
    }
    const remote = useDrives().remotes.find((each) => each.id === location.remoteId);
    return remote?.drive.capabilities?.isMountBacked === true;
  }

  /** Why permissions at `path` can't be changed, or null when they can. */
  function unsupportedReason(path: string): string | null {
    const location = parseLocation(path);
    if (location === null || !canChange(path)) {
      return 'Phyle can’t change permissions here.';
    }
    if (location.kind === 'archive') {
      return 'Items inside an archive can’t be changed. Extract them first.';
    }
    if (location.kind === 'remote') {
      const remote = useDrives().remotes.find((each) => each.id === location.remoteId);
      if (remote?.drive.capabilities?.hasPosixPermissions !== true) {
        const where = remote ? quoted(remote.drive.name) : 'this remote';
        return `Phyle can’t change permissions on ${where}: it doesn’t report Unix permissions.`;
      }
    }
    return null;
  }

  /** Opens the dialog for one item and reads its permissions. */
  async function open(item: Entry): Promise<void> {
    opening += 1;
    const ticket = opening;
    entry.value = item;
    applying.value = false;
    failure.value = null;
    const reason = unsupportedReason(item.path);
    if (reason !== null) {
      view.value = { kind: 'unsupported', reason };
      return;
    }
    view.value = { kind: 'loading' };
    try {
      const details = await call(commands.entryDetails(item.path, null));
      if (ticket !== opening) {
        return;
      }
      const perms = details.permissions;
      if (perms === null) {
        view.value = { kind: 'unsupported', reason: `Phyle couldn’t read the permissions of ${quoted(item.name)}.` };
        return;
      }
      const isFolder = details.kind === 'directory' || item.kind === 'directory';
      view.value = {
        kind: 'ready',
        perms,
        mode: perms.mode & MODE_BITS,
        isFolder,
        canRecurse: isFolder && !details.isSymlink && !item.isSymlink && onThisMachine(item.path),
      };
    } catch (error) {
      if (ticket === opening) {
        view.value = { kind: 'failed', reason: messageOf(error) };
      }
    }
  }

  function close(): void {
    opening += 1;
    entry.value = null;
    view.value = { kind: 'loading' };
    applying.value = false;
    failure.value = null;
  }

  /**
   * Gives the item `mode`, and everything inside it too when `recursive`,
   * asking for the administrator password if access is denied. On success
   * the dialog closes, the folder showing the item is read again, and a
   * notice says what changed; a failure stays in the dialog.
   */
  async function apply(mode: number, recursive: boolean): Promise<void> {
    const item = entry.value;
    if (item === null || applying.value || view.value.kind !== 'ready') {
      return;
    }
    const ticket = opening;
    const inside = recursive && view.value.canRecurse;
    applying.value = true;
    failure.value = null;
    try {
      await withSudo(
        [item.path],
        `Changing the permissions of ${quoted(item.name)}`,
        (password) => call(commands.entryChmod(item.path, mode, inside, password)),
        onThisMachine(item.path),
      );
    } catch (error) {
      if (ticket === opening) {
        applying.value = false;
        failure.value = messageOf(error);
      }
      return;
    }
    if (ticket === opening) {
      close();
    }
    await useOperations().refreshShowing([parentOf(item.path)]);
    const what = inside ? `${quoted(item.name)} and everything inside` : quoted(item.name);
    useNotices().show(`Changed the permissions of ${what} to ${formatOctal(mode)}.`);
  }

  return {
    entry,
    view,
    applying,
    failure,
    isOpen: computed(() => entry.value !== null),
    open,
    close,
    apply,
  };
});
