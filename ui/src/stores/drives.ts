import { defineStore } from 'pinia';
import { computed, shallowRef, watch } from 'vue';
import { commands, type Drive_Serialize, type RemoteHealth_Serialize } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { remoteHome, trustHostKey } from '@/api/hostKey';
import { inDesktopApp } from '@/api/window';
import { driveFor, mountPointOf } from '@/model/mounts';
import { isSameOrInside, parseLocation } from '@/model/paths';
import {
  dueRemotes,
  healthSchedule,
  nextWake,
  recordCheck,
  remoteStatus,
  setInUse,
  setRemotes,
  type HealthSchedule,
  type RemoteStatus,
} from '@/model/remoteHealth';
import { useDialogs } from './dialogs';
import { useNotices } from './notices';
import { usePane } from './pane';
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

/**
 * The drives and saved remotes the sidebar lists. Drives are read again every
 * few seconds; each remote's connection is checked on the health schedule,
 * more often while a tab uses it.
 */
export const useDrives = defineStore('drives', () => {
  const dialogs = useDialogs();
  const notices = useNotices();
  const drives = shallowRef<readonly Drive_Serialize[]>([]);
  const working = shallowRef<ReadonlyMap<string, DriveWork>>(new Map());
  const schedule = shallowRef<HealthSchedule>(healthSchedule());
  /** The latest health each remote's check reported, by id. */
  const health = shallowRef<ReadonlyMap<string, RemoteHealth_Serialize>>(new Map());
  let refreshTimer: ReturnType<typeof setInterval> | null = null;
  let checkTimer: ReturnType<typeof setTimeout> | null = null;

  const devices = computed(() => drives.value.filter((drive) => drive.capabilities === null));
  const remotes = computed<RemoteEntry[]>(() =>
    drives.value.flatMap((drive) => {
      const id = drive.capabilities === null ? null : remoteIdOf(drive.path);
      if (id === null) {
        return [];
      }
      const latest = health.value.get(id) ?? drive.health;
      const checking = schedule.value.remotes.get(id)?.status === 'checking';
      return [{ id, drive, status: checking ? 'checking' : remoteStatus(latest?.status), message: latest?.message ?? null }];
    }),
  );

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
    const ids = remotes.value.map((remote) => remote.id);
    schedule.value = setRemotes(schedule.value, ids);
    planChecks();
  }

  /** Sets the timer for the next remote due a check. */
  function planChecks(): void {
    if (checkTimer !== null) {
      clearTimeout(checkTimer);
      checkTimer = null;
    }
    const wake = nextWake(schedule.value);
    if (wake === null) {
      return;
    }
    checkTimer = setTimeout(
      () => {
        checkTimer = null;
        for (const id of dueRemotes(schedule.value, Date.now())) {
          void check(id);
        }
        planChecks();
      },
      Math.max(0, wake - Date.now()),
    );
  }

  /** Checks one remote's connection now. */
  async function check(id: string): Promise<void> {
    schedule.value = recordCheck(schedule.value, id, 'checking', Date.now());
    let result: RemoteHealth_Serialize;
    try {
      result = (await call(commands.remoteTest(id))).health;
    } catch (failure) {
      const message = failure instanceof Error ? failure.message : String(failure);
      const code = failure instanceof PhyleError ? failure.code : null;
      const status = code === 'remote_login_refused' ? 'authRequired' : code === 'remote_host_key_unknown' ? 'untrusted' : 'error';
      result = { status, message, checkedAt: Date.now() };
    }
    schedule.value = recordCheck(schedule.value, id, result.status, Date.now());
    health.value = new Map(health.value).set(id, result);
    planChecks();
  }

  /** Starts reading drives, checking remotes, and telling the backend which remotes are in use. */
  function start(): void {
    if (!inDesktopApp() || refreshTimer !== null) {
      return;
    }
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
        const before = [...schedule.value.inUse].sort();
        if (inUse.join('\n') === before.join('\n')) {
          return;
        }
        schedule.value = setInUse(schedule.value, inUse);
        planChecks();
        void call(commands.remoteSetOpen(inUse)).catch(() => {});
      },
      { immediate: true },
    );
  }

  /** Stops the timers `start` set. */
  function stop(): void {
    if (refreshTimer !== null) {
      clearInterval(refreshTimer);
      refreshTimer = null;
    }
    if (checkTimer !== null) {
      clearTimeout(checkTimer);
      checkTimer = null;
    }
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

  /** Shows the key of a remote's SFTP server and, if the user trusts it, checks the remote again. */
  async function trust(id: string): Promise<void> {
    try {
      if (await trustHostKey(id)) {
        await check(id);
      }
    } catch (failure) {
      notices.failed('Couldn’t trust the server’s key', failure);
    }
  }

  /** Forgets a saved remote, after asking. */
  async function disconnect(remote: RemoteEntry): Promise<void> {
    const ok = await dialogs.confirm({
      title: `Remove ${quoted(remote.drive.name)}?`,
      description: 'The saved remote and its password are deleted from Phyle. The files on it are left alone.',
      confirmLabel: 'Remove Remote',
      danger: true,
    });
    if (!ok) {
      return;
    }
    try {
      await call(commands.remoteDelete(remote.id));
      await refresh();
    } catch (failure) {
      notices.failed(`Couldn’t remove ${quoted(remote.drive.name)}`, failure);
    }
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
    disconnect,
  };
});
