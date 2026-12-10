import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { commands, type RemoteConfig_Deserialize, type RemoteInfo_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import { isUnknownHostKey, remoteHome, trustHostKey } from '@/api/hostKey';
import { buildRemote, type FormValues, type Problems, type ProviderId } from '@/model/remoteForm';
import { useDrives } from './drives';
import { useWorkspace } from './workspace';

const messageOf = (failure: unknown) => (failure instanceof Error ? failure.message : String(failure));

/**
 * The Connect to Server dialog: whether it's open, and connecting the remote
 * it describes. The form itself, passwords included, lives in the dialog and
 * is cleared when it closes; nothing here keeps a password.
 */
export const useRemoteDialog = defineStore('remoteDialog', () => {
  const isOpen = ref(false);
  /** The address the dialog starts with, under Server Address. */
  const address = ref('');
  /** The name the dialog starts with, or '' for the one it suggests. */
  const name = ref('');
  /** Counts openings, so the form starts afresh each time and a connection from an earlier one is told apart. */
  const openings = ref(0);
  /** The opening whose connection is being checked, or null. */
  const connectingIn = ref<number | null>(null);
  /** Why the last connection failed, in the backend's words. */
  const failure = ref<string | null>(null);

  const connecting = computed(() => isOpen.value && connectingIn.value === openings.value);

  /** Opens the dialog, with `startAddress` typed in under Server Address and `startName` under Name. */
  function open(startAddress = '', startName = ''): void {
    address.value = startAddress;
    name.value = startName;
    failure.value = null;
    openings.value += 1;
    isOpen.value = true;
  }

  /** Closes the dialog. A connection still being checked finishes, and is saved if it works, but nothing opens. */
  function close(): void {
    isOpen.value = false;
    failure.value = null;
  }

  /**
   * Builds the remote from the form, and has the backend check the
   * connection and save it. On success the dialog closes, the sidebar reads
   * the remotes again, and the remote opens in the active pane. A failed
   * connection leaves the dialog open with the backend's reason in
   * `failure`. Gives back the form's problems, if it has any.
   */
  async function connect(provider: ProviderId, values: FormValues, name: string): Promise<Problems> {
    const opening = openings.value;
    if (connectingIn.value === opening) {
      return {};
    }
    const drives = useDrives();
    const current = () => isOpen.value && openings.value === opening;
    connectingIn.value = opening;
    failure.value = null;
    try {
      // The ids in use, read afresh, so a new remote never replaces a saved one.
      await drives.refresh();
      const built = buildRemote(provider, values, name, new Set(drives.remotes.map((remote) => remote.id)));
      if (!built.ok) {
        return built.problems;
      }
      let info: RemoteInfo_Serialize;
      try {
        info = await saveTrusting(built.config, current);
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
    } finally {
      if (connectingIn.value === opening) {
        connectingIn.value = null;
      }
    }
  }

  /**
   * Saves `config`. When its SFTP server's key isn't trusted yet, shows the
   * key and, if the user trusts it while the dialog is still open, saves
   * again; otherwise the failure stands.
   */
  async function saveTrusting(config: RemoteConfig_Deserialize, current: () => boolean): Promise<RemoteInfo_Serialize> {
    try {
      return await call(commands.remoteSave(config));
    } catch (error) {
      if (!isUnknownHostKey(error) || !current() || !(await trustHostKey(config.id)) || !current()) {
        throw error;
      }
      return call(commands.remoteSave(config));
    }
  }

  return { isOpen, address, name, openings, connecting, failure, open, close, connect };
});
