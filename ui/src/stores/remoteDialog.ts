import { defineStore } from 'pinia';
import { computed, ref, shallowRef } from 'vue';
import { commands, type RemoteInfo_Serialize, type RemoteSettings_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import { remoteHome, trustingKeys } from '@/api/hostKey';
import {
  buildRemote,
  changesFrom,
  formFromSettings,
  type FieldKey,
  type FormValues,
  type Problems,
  type ProviderId,
  type ServiceId,
} from '@/model/remoteForm';
import { useDrives } from './drives';
import { useNotices } from './notices';
import { reloadRemote } from './pane';
import { useWorkspace } from './workspace';

const messageOf = (failure: unknown) => (failure instanceof Error ? failure.message : String(failure));

/** A saved remote being edited: its settings, and the form they fill, without a secret. */
export interface Editing {
  readonly settings: RemoteSettings_Serialize;
  readonly provider: ServiceId;
  readonly values: FormValues;
  /** The fields whose secret is saved: left blank, they keep it. */
  readonly saved: ReadonlySet<FieldKey>;
}

/**
 * The Connect to Server dialog: whether it's open, for a new remote or to
 * edit a saved one, and saving the remote it describes. The form itself,
 * passwords included, lives in the dialog and is cleared when it closes;
 * nothing here keeps a password, and a saved remote's secrets never reach
 * the window.
 */
export const useRemoteDialog = defineStore('remoteDialog', () => {
  const isOpen = ref(false);
  /** The address the dialog starts with, under Server Address. */
  const address = ref('');
  /** The name the dialog starts with, or '' for the one it suggests. */
  const name = ref('');
  /** The saved remote being edited, or null when adding one. */
  const editing = shallowRef<Editing | null>(null);
  /** Counts openings, so the form starts afresh each time and a connection from an earlier one is told apart. */
  const openings = ref(0);
  /** The opening whose connection is being checked, or null. */
  const connectingIn = ref<number | null>(null);
  /** Why the last connection failed, in the backend's words. */
  const failure = ref<string | null>(null);

  const connecting = computed(() => isOpen.value && connectingIn.value === openings.value);

  function show(): void {
    failure.value = null;
    openings.value += 1;
    isOpen.value = true;
  }

  /** Opens the dialog, with `startAddress` typed in under Server Address and `startName` under Name. */
  function open(startAddress = '', startName = ''): void {
    address.value = startAddress;
    name.value = startName;
    editing.value = null;
    show();
  }

  /** Opens the dialog on the saved remote `id`, to edit it. Says so instead when its settings can't be read or shown. */
  async function edit(id: string): Promise<void> {
    let settings: RemoteSettings_Serialize;
    try {
      settings = await call(commands.remoteGet(id));
    } catch (failed) {
      useNotices().failed('Couldn’t read the remote’s settings', failed);
      return;
    }
    const form = formFromSettings(settings);
    if (!form.ok) {
      useNotices().show(`${settings.name}: ${form.reason}`, 'error');
      return;
    }
    address.value = '';
    name.value = settings.name;
    editing.value = { settings, provider: form.provider, values: form.values, saved: form.saved };
    show();
  }

  /** Closes the dialog. A connection still being checked finishes, and is saved if it works, but nothing opens. */
  function close(): void {
    isOpen.value = false;
    failure.value = null;
  }

  /**
   * Saves what the form describes: a new remote, or the changes to the one
   * being edited. The backend checks the connection first. On success the
   * dialog closes and the sidebar reads the remotes again; a new remote
   * opens in the active pane, and what the panes show of an edited one
   * lists again. A failure leaves the dialog open with the backend's reason
   * in `failure`. Gives back the form's problems, if it has any.
   */
  async function connect(provider: ProviderId, values: FormValues, name: string): Promise<Problems> {
    const opening = openings.value;
    if (connectingIn.value === opening) {
      return {};
    }
    const current = () => isOpen.value && openings.value === opening;
    connectingIn.value = opening;
    failure.value = null;
    try {
      const edited = editing.value;
      return edited === null ? await add(provider, values, name, current) : await update(edited, values, name, current);
    } finally {
      if (connectingIn.value === opening) {
        connectingIn.value = null;
      }
    }
  }

  async function add(provider: ProviderId, values: FormValues, name: string, current: () => boolean): Promise<Problems> {
    const drives = useDrives();
    // The ids in use, read afresh, so a new remote never takes a saved one's.
    await drives.refresh();
    const built = buildRemote(provider, values, name, new Set(drives.remotes.map((remote) => remote.id)));
    if (!built.ok) {
      return built.problems;
    }
    let info: RemoteInfo_Serialize;
    try {
      info = await trustingKeys(built.config.id, () => call(commands.remoteAdd(built.config)), current);
    } catch (error) {
      if (current()) {
        failure.value = messageOf(error);
      }
      return {};
    }
    const stillWanted = current();
    if (stillWanted) {
      close();
    }
    await drives.refresh();
    if (stillWanted) {
      useWorkspace().openHere(await remoteHome(info.id, info.path));
    }
    return {};
  }

  async function update(edited: Editing, values: FormValues, name: string, current: () => boolean): Promise<Problems> {
    const built = changesFrom(edited.provider, values, name, edited.settings, edited.saved);
    if (!built.ok) {
      return built.problems;
    }
    const id = edited.settings.id;
    try {
      await trustingKeys(id, () => call(commands.remoteUpdate(id, built.changes)), current);
    } catch (error) {
      if (current()) {
        failure.value = messageOf(error);
      }
      return {};
    }
    if (current()) {
      close();
    }
    await useDrives().refresh();
    await reloadRemote(id);
    return {};
  }

  return { isOpen, address, name, editing, openings, connecting, failure, open, edit, close, connect };
});
