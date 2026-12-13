import { defineStore } from 'pinia';
import { shallowRef, watch } from 'vue';
import { commands, events, type NetworkServer_Serialize, type ServiceKind } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { useDrives } from './drives';
import { useNotices } from './notices';
import { useRemoteDialog } from './remoteDialog';
import { useSettings } from './settings';

/** How long the section says it's looking before it says nothing was found. */
export const LOOKING_MS = 3_000;

/** Off; looking for its first few seconds; then ready; or failed to start. */
export type NetworkStatus = 'off' | 'looking' | 'ready' | 'failed';

const KIND_NAMES: Record<ServiceKind, string> = { smb: 'SMB', sftp: 'SFTP' };

/** What a server offers, as the sidebar says it: "SMB", or "SMB, SFTP". */
export function offered(server: NetworkServer_Serialize): string {
  return [...new Set(server.services.map((service) => KIND_NAMES[service.kind]))].join(', ');
}

/** The saved remote that already is this server, if any. */
export function addedAs(server: NetworkServer_Serialize): string | null {
  return server.services.find((service) => service.remote !== null)?.remote ?? null;
}

/**
 * The servers on the local network, while Settings > Features > Network is
 * on: the backend looks for them by mDNS and reports them as they come and
 * go. Turning the feature off stops the looking.
 */
export const useNetwork = defineStore('network', () => {
  const settings = useSettings();
  const servers = shallowRef<readonly NetworkServer_Serialize[]>([]);
  const status = shallowRef<NetworkStatus>('off');
  /** Why looking couldn't start, in the backend's words. */
  const failure = shallowRef<string | null>(null);
  let started = false;
  /** Counts turnings on and off, so an answer from an earlier one is ignored. */
  let turn = 0;
  let stopListening: (() => void) | null = null;
  let lookingTimer: ReturnType<typeof setTimeout> | null = null;

  function clearLooking(): void {
    if (lookingTimer !== null) {
      clearTimeout(lookingTimer);
      lookingTimer = null;
    }
  }

  async function turnOn(): Promise<void> {
    const mine = (turn += 1);
    status.value = 'looking';
    failure.value = null;
    if (stopListening === null) {
      const unlisten = await events.networkChanged.listen(({ payload }) => {
        if (status.value !== 'off') {
          servers.value = payload.servers;
        }
      });
      if (mine !== turn) {
        unlisten();
        return;
      }
      stopListening = unlisten;
    }
    try {
      const found = await call(commands.networkBrowse(true));
      if (mine === turn) {
        servers.value = found;
      }
    } catch (error) {
      if (mine === turn) {
        status.value = 'failed';
        failure.value = error instanceof Error ? error.message : String(error);
      }
      return;
    }
    clearLooking();
    lookingTimer = setTimeout(() => {
      lookingTimer = null;
      if (mine === turn && status.value === 'looking') {
        status.value = 'ready';
      }
    }, LOOKING_MS);
  }

  async function turnOff(): Promise<void> {
    turn += 1;
    clearLooking();
    stopListening?.();
    stopListening = null;
    servers.value = [];
    status.value = 'off';
    failure.value = null;
    await call(commands.networkBrowse(false)).catch(() => {});
  }

  /** Reads the servers again, for which saved remotes they match. */
  async function refresh(): Promise<void> {
    if (status.value !== 'looking' && status.value !== 'ready') {
      return;
    }
    const mine = turn;
    try {
      const found = await call(commands.networkServers());
      if (mine === turn) {
        servers.value = found;
      }
    } catch {
      // The next change or refresh tries again.
    }
  }

  /** Follows the setting, and the saved remotes as they're added and removed. */
  function start(): void {
    if (started || !inDesktopApp()) {
      return;
    }
    started = true;
    watch(
      () => settings.settings.features.network,
      (on, before) => {
        if (on) {
          void turnOn();
        } else if (before) {
          void turnOff();
        }
      },
      { immediate: true },
    );
    const drives = useDrives();
    watch(
      () => drives.remotes.map((remote) => remote.id).join('\n'),
      () => void refresh(),
    );
  }

  /**
   * Opens the remote that already is `server`, or Connect to Server filled
   * in for it: for `kind` when given, otherwise SMB if it has it.
   */
  async function connect(id: string, kind: ServiceKind | null = null, inNewTab = false): Promise<void> {
    const server = servers.value.find((each) => each.id === id);
    if (!server) {
      return;
    }
    const drives = useDrives();
    const added = kind === null ? addedAs(server) : null;
    const remote = added === null ? undefined : drives.remotes.find((each) => each.id === added);
    if (remote) {
      await drives.openRemote(remote, inNewTab);
      return;
    }
    const service = server.services.find((each) => kind === null || each.kind === kind);
    if (service) {
      // By its .local name when this computer resolves it, so the remote
      // keeps working when the server's address changes.
      const address = await call(commands.networkConnectAddress(server.id, service.kind, service.port)).catch(() => null);
      useRemoteDialog().open(address ?? service.address, server.name);
    }
  }

  /** Copies the server's address, the most usable one. */
  async function copyAddress(id: string): Promise<void> {
    const server = servers.value.find((each) => each.id === id);
    if (!server) {
      return;
    }
    await navigator.clipboard?.writeText(server.addresses[0] ?? server.host).catch(() => {});
    useNotices().show('Copied the address');
  }

  return { servers, status, failure, start, refresh, connect, copyAddress };
});
