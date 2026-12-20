import { useSurface } from '@/stores/surface';
import { defineStore } from 'pinia';
import { computed, shallowRef, watch } from 'vue';
import { commands, events, type Drive_Serialize, type RemoteDependents, type RemoteHealth_Serialize, type RemoteStatus } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { MOST_KEYS, remoteHome, trustHostKey } from '@/api/hostKey';
import { inDesktopApp } from '@/api/window';
import { driveFor, mountPointOf } from '@/model/mounts';
import { isSameOrInside, nameRemotesWith, parseLocation } from '@/model/paths';
import { useDialogs } from './dialogs';
import { useNotices } from './notices';
import { reloadRemote, usePane } from './pane';
import { useWorkspace } from './workspace';

/** How often the list of drives is read again, for drives plugged in or out. */
export const DRIVE_REFRESH_MS = 7_000;
/** How many passwords unlocking a drive asks for before giving up. */
const UNLOCK_ATTEMPTS = 2;

export type DriveWork = 'mounting' | 'unlocking' | 'ejecting';

/** A saved remote, as the sidebar shows it. */
export interface RemoteEntry {
  readonly id: string;
  readonly drive: Drive_Serialize;
  readonly status: RemoteStatus;
  readonly message: string | null;
}

/** The id of the remote a `remote://<id>/…` location is on. */
export function remoteIdOf(path: string): string | null {
  const location = parseLocation(path);
  return location?.kind === 'remote' ? location.remoteId : null;
}

const quoted = (text: string) => `“${text}”`;

/** “Its 3 shortcuts, 12 recent places and 2 tags go too.”, or '' when nothing goes with a remote. */
export function goingWith({ favorites, recents, tags }: RemoteDependents): string {
  const counted = (count: number, one: string, many: string) => (count === 0 ? null : `${count} ${count === 1 ? one : many}`);
  const parts = [counted(favorites, 'shortcut', 'shortcuts'), counted(recents, 'recent place', 'recent places'), counted(tags, 'tag', 'tags')].filter(
    (part): part is string => part !== null,
  );
  if (parts.length === 0) {
    return '';
  }
  const listed = parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}`;
  return `Its ${listed} go${parts.length === 1 && (favorites + recents + tags) === 1 ? 'es' : ''} too.`;
}

/**
 * Whichever of two reports of a remote's health is newer by when it was
 * checked; `heard` on a tie, since what the backend sent last is current.
 */
export function newerHealth(heard: RemoteHealth_Serialize | undefined, listed: RemoteHealth_Serialize | null): RemoteHealth_Serialize | null {
  if (heard === undefined) {
    return listed;
  }
  if (listed === null) {
    return heard;
  }
  return (listed.checkedAt ?? -1) > (heard.checkedAt ?? -1) ? listed : heard;
}

/**
 * The drives and saved remotes the sidebar lists. Drives are read again every
 * few seconds. The backend checks remotes' connections and says when their
 * health changes.
 */
export const useDrives = defineStore('drives', () => {
  const dialogs = useDialogs();
  const notices = useNotices();
  const drives = shallowRef<readonly Drive_Serialize[]>([]);
  const working = shallowRef<ReadonlyMap<string, DriveWork>>(new Map());
  /** Each remote's health as the backend last said it, by id. */
  const health = shallowRef<ReadonlyMap<string, RemoteHealth_Serialize>>(new Map());
  /** The remotes open tabs show, as last told to the backend. */
  let shown = '';
  let refreshTimer: ReturnType<typeof setInterval> | null = null;
  let stopListening: (() => void) | null = null;

  const devices = computed(() => drives.value.filter((drive) => drive.capabilities === null));
  const remotes = computed<RemoteEntry[]>(() =>
    drives.value.flatMap((drive) => {
      const id = drive.capabilities === null ? null : remoteIdOf(drive.path);
      if (id === null) {
        return [];
      }
      const latest = newerHealth(health.value.get(id), drive.health);
      return [{ id, drive, status: latest?.status ?? 'unknown', message: latest?.message ?? null }];
    }),
  );

  /**
   * Each saved remote's name by its id: what its top shows as wherever a
   * path is named. The same map while no name changes, so what shows them
   * isn't drawn again on every read of the drives.
   */
  const names = computed<ReadonlyMap<string, string>>((before) => {
    const now = new Map(remotes.value.map((remote) => [remote.id, remote.drive.name] as const));
    const same = before !== undefined && before.size === now.size && [...now].every(([id, name]) => before.get(id) === name);
    return same ? before : now;
  });
  nameRemotesWith((id) => names.value.get(id) ?? id);

  /** Keeps `report` as the remote's health. */
  function heard(id: string, report: RemoteHealth_Serialize): void {
    health.value = new Map(health.value).set(id, report);
  }

  /** Which drive is busy, by its device path, or its path for remotes. */
  const keyOf = (drive: Drive_Serialize) => drive.devicePath ?? drive.path;

  function setWork(drive: Drive_Serialize, work: DriveWork | null): void {
    const next = new Map(working.value);
    if (work === null) {
      next.delete(keyOf(drive));
    } else {
      next.set(keyOf(drive), work);
    }
    working.value = next;
  }

  async function refresh(): Promise<void> {
    try {
      drives.value = await call(commands.drivesList());
    } catch {
      return;
    }
  }

  /** Checks one remote's connection now, as the user asked. */
  async function check(id: string): Promise<void> {
    try {
      heard(id, (await call(commands.remoteTest(id))).health);
    } catch (failure) {
      notices.failed('Couldn’t check the connection', failure);
    }
  }

  /** Starts reading drives, hearing remotes' health and changes, and telling the backend which remotes open tabs show. */
  function start(): void {
    if (!inDesktopApp() || refreshTimer !== null) {
      return;
    }
    void Promise.all([
      events.remoteHealth.listen(({ payload }) => heard(payload.id, payload.health)),
      events.remotesChanged.listen(() => void refresh()),
    ]).then((unlistens) => {
      const unlisten = () => unlistens.forEach((each) => each());
      if (refreshTimer === null) {
        unlisten();
      } else {
        stopListening = unlisten;
      }
    });
    void refresh();
    refreshTimer = setInterval(() => {
      if (!document.hidden) {
        void refresh();
      }
    }, DRIVE_REFRESH_MS);
    const left = usePane('left');
    const right = usePane('right');
    watch(
      () => [...left.tabList, ...right.tabList].map((tab) => remoteIdOf(tab.location)).filter((id): id is string => id !== null),
      (ids) => {
        const inUse = [...new Set(ids)].sort();
        if (inUse.join('\n') === shown) {
          return;
        }
        shown = inUse.join('\n');
        void call(commands.remoteSetOpen(inUse)).catch(() => {});
      },
      { immediate: true },
    );
  }

  /** Stops what `start` started. */
  function stop(): void {
    if (refreshTimer !== null) {
      clearInterval(refreshTimer);
      refreshTimer = null;
    }
    stopListening?.();
    stopListening = null;
  }

  /** Asks for the drive's passphrase and unlocks it; the unlocked drive, or null if cancelled or refused. */
  async function unlock(drive: Drive_Serialize): Promise<Drive_Serialize | null> {
    const device = drive.devicePath;
    if (device === null) {
      return null;
    }
    let problem: string | undefined;
    for (let attempt = 0; attempt < UNLOCK_ATTEMPTS; attempt += 1) {
      const password = await dialogs.password({
        title: `Unlock ${quoted(drive.name)}`,
        description: 'This drive is encrypted. Type its passphrase to unlock it.',
        confirmLabel: 'Unlock',
        ...(problem === undefined ? {} : { problem }),
      });
      if (password === null) {
        return null;
      }
      setWork(drive, 'unlocking');
      try {
        return await call(commands.driveUnlock(device, password));
      } catch (failure) {
        if (!(failure instanceof PhyleError) || failure.code !== 'unlock_rejected') {
          notices.failed(`Couldn’t unlock ${quoted(drive.name)}`, failure);
          return null;
        }
        problem = 'That passphrase didn’t unlock the drive.';
      } finally {
        setWork(drive, null);
      }
    }
    notices.show(`${quoted(drive.name)} stayed locked.`, 'error');
    return null;
  }

  /** Mounts a drive, unlocking it first when it's encrypted; its mount folder, or null. */
  async function mount(drive: Drive_Serialize): Promise<string | null> {
    if (drive.isMounted && drive.path !== '') {
      return drive.path;
    }
    let target = drive;
    if (drive.needsUnlock) {
      const unlocked = await unlock(drive);
      if (unlocked === null) {
        return null;
      }
      target = unlocked;
      if (target.isMounted && target.path !== '') {
        await refresh();
        return target.path;
      }
    }
    const device = target.devicePath;
    if (device === null) {
      return null;
    }
    setWork(drive, 'mounting');
    try {
      const mounted = await call(commands.driveMount(device));
      await refresh();
      return mounted.path || null;
    } catch (failure) {
      notices.failed(`Couldn’t mount ${quoted(drive.name)}`, failure);
      return null;
    } finally {
      setWork(drive, null);
    }
  }

  /** Mounts a drive if it needs it, and opens it in the active pane. */
  async function open(drive: Drive_Serialize, inNewTab = false): Promise<void> {
    const path = await mount(drive);
    if (path === null) {
      return;
    }
    useSurface().showFiles();
    const workspace = useWorkspace();
    const pane = usePane(workspace.activePane);
    if (inNewTab) {
      pane.newTab({ path });
    } else {
      await pane.open(path);
    }
    workspace.focusPane(workspace.activePane);
  }

  /** Unmounts and powers off a drive; tabs showing it go to the home folder. */
  async function eject(drive: Drive_Serialize): Promise<void> {
    const device = drive.devicePath;
    if (device === null) {
      return;
    }
    setWork(drive, 'ejecting');
    try {
      const ejected = await call(commands.driveEject(device));
      const home = useWorkspace().home;
      for (const pane of [usePane('left'), usePane('right')]) {
        if (ejected.mountPaths.some((folder) => isSameOrInside(pane.location, folder)) && home) {
          await pane.open(home);
        }
      }
      notices.show(ejected.ejected ? `${quoted(drive.name)} can be removed now.` : `${quoted(drive.name)} is unmounted.`);
      await refresh();
    } catch (failure) {
      notices.failed(`Couldn’t eject ${quoted(drive.name)}`, failure);
    } finally {
      setWork(drive, null);
    }
  }

  /**
   * For a folder that's missing because its drive isn't mounted: mounts the
   * drive it lives on. True when it did, so the folder can be opened again.
   */
  async function mountFor(path: string): Promise<boolean> {
    if (mountPointOf(path) === null || !inDesktopApp()) {
      return false;
    }
    await refresh();
    const drive = driveFor(path, devices.value);
    if (drive === null) {
      return false;
    }
    return (await mount(drive)) !== null;
  }

  /**
   * Opens a saved remote where it starts: an SFTP server with no folder set
   * at its login folder, any other at its root.
   */
  async function openRemote(remote: RemoteEntry, inNewTab = false): Promise<void> {
    useWorkspace().openHere(await remoteHome(remote.id, remote.drive.path), inNewTab);
  }

  /**
   * Shows the key of a remote's SFTP server and, if the user trusts it,
   * checks the remote again. A connection through jump hosts can meet a new
   * key at each, so each is shown in turn.
   */
  async function trust(id: string): Promise<void> {
    try {
      for (let asked = 0; asked < MOST_KEYS; asked += 1) {
        if (!(await trustHostKey(id))) {
          return;
        }
        const report = (await call(commands.remoteTest(id))).health;
        heard(id, report);
        if (report.status !== 'untrusted') {
          return;
        }
      }
    } catch (failure) {
      notices.failed('Couldn’t trust the server’s key', failure);
    }
  }

  /**
   * Signs in to remote `id` on purpose, answering what its server asks, such
   * as a code; the connection it makes stays for what's opened next. True
   * once it's signed in; a refusal shows as a notice.
   */
  async function signIn(id: string): Promise<boolean> {
    const name = remotes.value.find((each) => each.id === id)?.drive.name ?? id;
    try {
      const report = (await call(commands.remoteTest(id))).health;
      heard(id, report);
      if (report.status === 'connected' || report.status === 'idle') {
        return true;
      }
      notices.failed(`Couldn’t sign in to ${name}`, report.message ?? 'The server didn’t let Phyle in.');
    } catch (failure) {
      notices.failed(`Couldn’t sign in to ${name}`, failure);
    }
    return false;
  }

  /**
   * Forgets a saved remote, after asking and saying what goes with it. Tabs
   * showing it go to the home folder.
   */
  async function disconnect(remote: RemoteEntry): Promise<void> {
    let going: RemoteDependents = { favorites: 0, recents: 0, tags: 0 };
    try {
      going = await call(commands.remoteDependents(remote.id));
    } catch {
      // The question still asks, without the counts.
    }
    const ok = await dialogs.confirm({
      title: `Remove ${quoted(remote.drive.name)}?`,
      description: [
        'The saved remote and its password are deleted from Phyle.',
        goingWith(going),
        'The files on it are left alone.',
      ]
        .filter(Boolean)
        .join(' '),
      confirmLabel: 'Remove Remote',
      danger: true,
    });
    if (!ok) {
      return;
    }
    try {
      await call(commands.remoteDelete(remote.id));
    } catch (failure) {
      notices.failed(`Couldn’t remove ${quoted(remote.drive.name)}`, failure);
      return;
    }
    await refresh();
    await reloadRemote(remote.id, useWorkspace().home);
  }

  return {
    drives,
    devices,
    remotes,
    working,
    workOf: (drive: Drive_Serialize) => working.value.get(keyOf(drive)) ?? null,
    start,
    stop,
    refresh,
    check,
    open,
    eject,
    mountFor,
    openRemote,
    trust,
    signIn,
    disconnect,
  };
});
