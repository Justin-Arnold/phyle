import { describe, expect, it } from 'vitest';
import {
  backoffDelay,
  dueRemotes,
  FIRST_BACKOFF_MS,
  healthSchedule,
  IDLE_INTERVAL_MS,
  IN_USE_INTERVAL_MS,
  MAX_BACKOFF_MS,
  nextCheckAt,
  nextWake,
  recordCheck,
  remoteStatus,
  setInUse,
  setRemotes,
  type HealthSchedule,
} from './remoteHealth';

const minute = 60_000;

/** Records each outcome in turn for `id`, at the given times. */
function checks(state: HealthSchedule, id: string, ...results: [string, number][]): HealthSchedule {
  return results.reduce((current, [outcome, at]) => recordCheck(current, id, outcome, at), state);
}

describe('remoteStatus', () => {
  it('keeps the backend statuses', () => {
    for (const status of ['connected', 'idle', 'checking', 'authRequired', 'error', 'unknown']) {
      expect(remoteStatus(status)).toBe(status);
    }
  });

  it('reads anything else as unknown', () => {
    expect(remoteStatus('offline')).toBe('unknown');
    expect(remoteStatus('Connected')).toBe('unknown');
    expect(remoteStatus(null)).toBe('unknown');
    expect(remoteStatus(undefined)).toBe('unknown');
  });
});

describe('healthSchedule', () => {
  it('starts every remote unchecked and due at once', () => {
    const state = healthSchedule(['a', 'b']);
    expect(state.remotes.get('a')).toEqual({ status: 'unknown', checkedAt: null, failures: 0 });
    expect(dueRemotes(state, 0)).toEqual(['a', 'b']);
    expect(nextWake(state)).toBe(0);
  });

  it('schedules nothing without remotes', () => {
    const state = healthSchedule();
    expect(dueRemotes(state, 1_000)).toEqual([]);
    expect(nextWake(state)).toBeNull();
  });
});

describe('setRemotes', () => {
  it('adds new remotes, drops removed ones and keeps the rest', () => {
    const before = recordCheck(healthSchedule(['a', 'b']), 'a', 'connected', 1_000);
    const after = setRemotes(before, ['a', 'c']);
    expect([...after.remotes.keys()]).toEqual(['a', 'c']);
    expect(after.remotes.get('a')).toEqual({ status: 'connected', checkedAt: 1_000, failures: 0 });
    expect(after.remotes.get('c')?.status).toBe('unknown');
    expect(before.remotes.has('b')).toBe(true);
  });

  it('returns the same schedule for the same remotes', () => {
    const state = healthSchedule(['a', 'b']);
    expect(setRemotes(state, ['b', 'a'])).toBe(state);
  });
});

describe('setInUse', () => {
  it('replaces the remotes in use', () => {
    const state = setInUse(setInUse(healthSchedule(['a', 'b']), ['a']), ['b']);
    expect([...state.inUse]).toEqual(['b']);
  });

  it('returns the same schedule for the same set', () => {
    const state = setInUse(healthSchedule(['a']), ['a']);
    expect(setInUse(state, ['a'])).toBe(state);
  });
});

describe('the schedule', () => {
  it('checks a remote in use every 60 seconds', () => {
    const state = recordCheck(setInUse(healthSchedule(['a']), ['a']), 'a', 'connected', 10_000);
    expect(nextCheckAt(state, 'a')).toBe(10_000 + IN_USE_INTERVAL_MS);
    expect(IN_USE_INTERVAL_MS).toBe(minute);
    expect(dueRemotes(state, 10_000 + minute - 1)).toEqual([]);
    expect(dueRemotes(state, 10_000 + minute)).toEqual(['a']);
  });

  it('checks a remote not in use every 5 minutes', () => {
    const state = recordCheck(healthSchedule(['a']), 'a', 'connected', 10_000);
    expect(IDLE_INTERVAL_MS).toBe(5 * minute);
    expect(nextCheckAt(state, 'a')).toBe(10_000 + 5 * minute);
    expect(dueRemotes(state, 10_000 + 2 * minute)).toEqual([]);
  });

  it('treats idle, the backend word for a released remote, as a success', () => {
    const state = recordCheck(healthSchedule(['a']), 'a', 'idle', 0);
    expect(nextCheckAt(state, 'a')).toBe(5 * minute);
  });

  it('makes a remote due sooner once it comes into use', () => {
    const checked = recordCheck(healthSchedule(['a']), 'a', 'connected', 0);
    expect(dueRemotes(checked, 2 * minute)).toEqual([]);
    expect(dueRemotes(setInUse(checked, ['a']), 2 * minute)).toEqual(['a']);
  });

  it('backs off from 2 minutes after errors, doubling up to 15 minutes', () => {
    expect(FIRST_BACKOFF_MS).toBe(2 * minute);
    expect(MAX_BACKOFF_MS).toBe(15 * minute);
    expect([1, 2, 3, 4, 5, 50].map(backoffDelay)).toEqual([
      2 * minute,
      4 * minute,
      8 * minute,
      15 * minute,
      15 * minute,
      15 * minute,
    ]);

    let state = healthSchedule(['a']);
    const waits: number[] = [];
    let now = 0;
    for (let failure = 0; failure < 5; failure += 1) {
      state = recordCheck(state, 'a', 'error', now);
      const due = nextCheckAt(state, 'a') ?? Number.NaN;
      waits.push(due - now);
      now = due;
    }
    expect(waits).toEqual([2 * minute, 4 * minute, 8 * minute, 15 * minute, 15 * minute]);
  });

  it('backs off even when the remote is in use', () => {
    const state = recordCheck(setInUse(healthSchedule(['a']), ['a']), 'a', 'error', 0);
    expect(nextCheckAt(state, 'a')).toBe(2 * minute);
  });

  it('keeps each remote its own back-off', () => {
    let state = healthSchedule(['a', 'b']);
    state = checks(state, 'a', ['error', 0], ['error', 0], ['error', 0]);
    state = checks(state, 'b', ['error', 0]);
    expect(state.remotes.get('a')?.failures).toBe(3);
    expect(state.remotes.get('b')?.failures).toBe(1);
    expect(nextCheckAt(state, 'a')).toBe(8 * minute);
    expect(nextCheckAt(state, 'b')).toBe(2 * minute);
  });

  it('resets the back-off after a successful check', () => {
    let state = checks(healthSchedule(['a']), 'a', ['error', 0], ['error', 1], ['error', 2]);
    state = recordCheck(state, 'a', 'connected', 10 * minute);
    expect(state.remotes.get('a')?.failures).toBe(0);
    expect(nextCheckAt(state, 'a')).toBe(15 * minute);

    state = recordCheck(state, 'a', 'error', 15 * minute);
    expect(nextCheckAt(state, 'a')).toBe(17 * minute);
  });

  it('never retries a remote that needs the user to sign in', () => {
    let state = setInUse(healthSchedule(['a', 'b']), ['a']);
    state = checks(state, 'a', ['error', 0], ['authRequired', 1_000]);
    state = recordCheck(state, 'b', 'connected', 0);
    expect(nextCheckAt(state, 'a')).toBeNull();
    expect(dueRemotes(state, 24 * 60 * minute)).toEqual(['b']);
    expect(nextWake(state)).toBe(5 * minute);
    expect(state.remotes.get('a')).toEqual({ status: 'authRequired', checkedAt: 1_000, failures: 0 });
  });

  it('holds a remote back while its check runs, keeping its failures', () => {
    let state = recordCheck(healthSchedule(['a']), 'a', 'error', 0);
    state = recordCheck(state, 'a', 'checking', 2 * minute);
    expect(state.remotes.get('a')).toEqual({ status: 'checking', checkedAt: 0, failures: 1 });
    expect(dueRemotes(state, 60 * minute)).toEqual([]);
    expect(nextWake(state)).toBeNull();

    state = recordCheck(state, 'a', 'error', 3 * minute);
    expect(nextCheckAt(state, 'a')).toBe(7 * minute);
  });

  it('makes a remote unchecked again on an unknown outcome', () => {
    const state = checks(healthSchedule(['a']), 'a', ['error', 0], ['something new', 1_000]);
    expect(state.remotes.get('a')).toEqual({ status: 'unknown', checkedAt: null, failures: 0 });
    expect(dueRemotes(state, 1_000)).toEqual(['a']);
  });

  it('ignores checks of remotes that are not saved', () => {
    const state = healthSchedule(['a']);
    expect(recordCheck(state, 'gone', 'connected', 0)).toBe(state);
    expect(nextCheckAt(state, 'gone')).toBeNull();
  });

  it('leaves the schedule it was given as it was', () => {
    const before = healthSchedule(['a']);
    recordCheck(before, 'a', 'error', 0);
    setInUse(before, ['a']);
    expect(before.remotes.get('a')?.status).toBe('unknown');
    expect(before.inUse.size).toBe(0);
  });
});

describe('dueRemotes', () => {
  it('lists the longest overdue first', () => {
    let state = setInUse(healthSchedule(['slow', 'fast', 'new']), ['fast']);
    state = recordCheck(state, 'slow', 'connected', 0);
    state = recordCheck(state, 'fast', 'connected', 4.5 * minute);
    expect(dueRemotes(state, 6 * minute)).toEqual(['new', 'slow', 'fast']);
  });
});

describe('nextWake', () => {
  it('is the earliest due time', () => {
    let state = setInUse(healthSchedule(['a', 'b']), ['b']);
    state = recordCheck(state, 'a', 'connected', 0);
    state = recordCheck(state, 'b', 'connected', 3 * minute);
    expect(nextWake(state)).toBe(4 * minute);
  });

  it('may be in the past when a remote is overdue', () => {
    const state = recordCheck(healthSchedule(['a']), 'a', 'connected', 0);
    expect(nextWake(state)).toBe(5 * minute);
    expect(dueRemotes(state, 9 * minute)).toEqual(['a']);
  });
});
