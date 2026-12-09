// When each saved remote's connection is checked next. The schedule is a
// plain value: every function returns a new one and leaves the one it was
// given as it was. Times are milliseconds, passed in as `now`.

import type { RemoteHealth_Serialize } from '@/api/bindings';

/** A remote's connection state, spelt as the backend sends it. */
export type RemoteStatus = 'connected' | 'idle' | 'checking' | 'authRequired' | 'untrusted' | 'error' | 'unknown';

export const REMOTE_STATUSES: readonly RemoteStatus[] = [
  'connected',
  'idle',
  'checking',
  'authRequired',
  'untrusted',
  'error',
  'unknown',
];

/** How often a remote that an open tab or a running job uses is checked. */
export const IN_USE_INTERVAL_MS = 60_000;
/** How often any other remote is checked. */
export const IDLE_INTERVAL_MS = 5 * 60_000;
/** The wait after a remote's first failed check; it doubles with each failure after. */
export const FIRST_BACKOFF_MS = 2 * 60_000;
/** The longest wait after failed checks. */
export const MAX_BACKOFF_MS = 15 * 60_000;

/** What the schedule knows about one remote. */
export interface RemoteCheck {
  readonly status: RemoteStatus;
  /** When the last check finished; null if it was never checked. */
  readonly checkedAt: number | null;
  /** How many checks in a row have failed with an error. */
  readonly failures: number;
}

export interface HealthSchedule {
  /** The saved remotes, by id. */
  readonly remotes: ReadonlyMap<string, RemoteCheck>;
  /** The remotes an open tab or a running job uses. */
  readonly inUse: ReadonlySet<string>;
}

const unchecked: RemoteCheck = { status: 'unknown', checkedAt: null, failures: 0 };

/** The backend's status text as a `RemoteStatus`; anything else is `unknown`. */
export function remoteStatus(text: RemoteHealth_Serialize['status'] | null | undefined): RemoteStatus {
  return REMOTE_STATUSES.find((status) => status === text) ?? 'unknown';
}

/** A schedule for the saved remotes `ids`, none of them checked yet. */
export function healthSchedule(ids: Iterable<string> = []): HealthSchedule {
  return setRemotes({ remotes: new Map(), inUse: new Set() }, ids);
}

/**
 * The schedule for the saved remotes `ids`: new ones start unchecked and are
 * due at once, ones no longer saved are dropped, and the rest keep their
 * state. Returns `state` itself when the ids are the same.
 */
export function setRemotes(state: HealthSchedule, ids: Iterable<string>): HealthSchedule {
  const wanted = new Set(ids);
  const same = wanted.size === state.remotes.size && [...wanted].every((id) => state.remotes.has(id));
  if (same) {
    return state;
  }

  const remotes = new Map<string, RemoteCheck>();
  for (const id of wanted) {
    remotes.set(id, state.remotes.get(id) ?? unchecked);
  }
  return { remotes, inUse: state.inUse };
}

/**
 * The schedule with `ids` as the remotes in use. Ids that aren't saved
 * remotes are kept but schedule nothing. Returns `state` itself when the set
 * is the same.
 */
export function setInUse(state: HealthSchedule, ids: Iterable<string>): HealthSchedule {
  const inUse = new Set(ids);
  const same = inUse.size === state.inUse.size && [...inUse].every((id) => state.inUse.has(id));
  return same ? state : { remotes: state.remotes, inUse };
}

/**
 * The schedule after a check of `remoteId` reported `outcome` at `now`.
 *
 * - `checking` marks a check as running: the remote isn't due again until
 *   its outcome is recorded.
 * - `error` counts one more failure, which lengthens the back-off.
 * - `connected` and `idle` are successes and clear the failures.
 * - `authRequired` and `untrusted` (an SFTP server key not trusted yet)
 *   clear the failures, and the remote then waits for the user: it is never
 *   due again on its own.
 * - `unknown`, or any status the backend may add later, makes the remote
 *   unchecked, so it is due at once.
 *
 * A remote that isn't saved is ignored, so a check that finishes after its
 * remote was deleted doesn't bring it back.
 */
export function recordCheck(
  state: HealthSchedule,
  remoteId: string,
  outcome: RemoteStatus | RemoteHealth_Serialize['status'],
  now: number,
): HealthSchedule {
  const current = state.remotes.get(remoteId);
  if (!current) {
    return state;
  }

  const status = remoteStatus(outcome);
  let next: RemoteCheck;
  switch (status) {
    case 'checking':
      next = { ...current, status };
      break;
    case 'error':
      next = { status, checkedAt: now, failures: current.failures + 1 };
      break;
    case 'connected':
    case 'idle':
    case 'authRequired':
    case 'untrusted':
      next = { status, checkedAt: now, failures: 0 };
      break;
    case 'unknown':
      next = unchecked;
      break;
  }

  const remotes = new Map(state.remotes);
  remotes.set(remoteId, next);
  return { remotes, inUse: state.inUse };
}

/** How long to wait after `failures` failed checks in a row: 2, 4, 8, then 15 minutes. */
export function backoffDelay(failures: number): number {
  if (failures < 1) {
    return 0;
  }
  // Past five failures the doubling is far beyond the cap, so stop there.
  const doublings = Math.min(failures - 1, 5);
  return Math.min(FIRST_BACKOFF_MS * 2 ** doublings, MAX_BACKOFF_MS);
}

/**
 * When `remoteId` is next due for a check. Null when it isn't a saved
 * remote, when a check of it is running, and when it waits for the user to
 * sign in or trust its server's key. An unchecked remote is due at 0, that is at once.
 */
export function nextCheckAt(state: HealthSchedule, remoteId: string): number | null {
  const remote = state.remotes.get(remoteId);
  if (!remote || remote.status === 'checking' || remote.status === 'authRequired' || remote.status === 'untrusted') {
    return null;
  }
  if (remote.checkedAt === null) {
    return 0;
  }
  if (remote.failures > 0) {
    return remote.checkedAt + backoffDelay(remote.failures);
  }
  const interval = state.inUse.has(remoteId) ? IN_USE_INTERVAL_MS : IDLE_INTERVAL_MS;
  return remote.checkedAt + interval;
}

/** The remotes due for a check at `now`, the longest overdue first. */
export function dueRemotes(state: HealthSchedule, now: number): string[] {
  const due: { id: string; at: number }[] = [];
  for (const id of state.remotes.keys()) {
    const at = nextCheckAt(state, id);
    if (at !== null && at <= now) {
      due.push({ id, at });
    }
  }
  // The sort is stable, so remotes due at the same time keep their order.
  return due.sort((left, right) => left.at - right.at).map((remote) => remote.id);
}

/**
 * The earliest time any remote is due, which may already be past; null when
 * no remote will come due on its own.
 */
export function nextWake(state: HealthSchedule): number | null {
  let earliest: number | null = null;
  for (const id of state.remotes.keys()) {
    const at = nextCheckAt(state, id);
    if (at !== null && (earliest === null || at < earliest)) {
      earliest = at;
    }
  }
  return earliest;
}
