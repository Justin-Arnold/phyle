import { describe, expect, it } from 'vitest';
import type { JobState_Serialize, Progress_Serialize } from '@/api/bindings';
import {
  activeJobs,
  CANCELLED_DISMISS_MS,
  canRetry,
  COMPLETED_DISMISS_MS,
  currentFraction,
  dismissAt,
  dismissDue,
  emptyJobs,
  emptyProgress,
  findJob,
  finishedJobs,
  isFinished,
  isJobStatus,
  jobFraction,
  jobsReducer,
  jobSecondsLeft,
  nextDismissal,
  overallProgress,
  SPEED_HALF_LIFE_MS,
  type Job,
  type JobEvent,
  type JobsState,
} from './jobs';

type Sent = Partial<Omit<JobState_Serialize, 'progress'>> & { readonly progress?: Partial<Progress_Serialize> };

/** A job's state as the backend sends it: running, with nothing counted unless given. */
function sent(id: string, fields: Sent = {}): JobState_Serialize {
  const { progress, ...rest } = fields;
  return {
    id,
    kind: 'copy',
    label: `Copy ${id}`,
    detail: '',
    status: 'running',
    phase: 'working',
    failures: 0,
    error: null,
    outcome: null,
    createdAt: 0,
    finishedAt: null,
    failed: [],
    canRetry: false,
    canRetryAsRoot: false,
    ...rest,
    progress: {
      processedBytes: 0,
      totalBytes: 0,
      processedEntries: 0,
      totalEntries: 0,
      currentPath: null,
      currentBytes: 0,
      currentTotalBytes: 0,
      ...progress,
    },
  };
}

function changed(id: string, at: number, fields: Sent = {}): JobEvent {
  return { type: 'changed', state: sent(id, fields), at };
}

function progress(id: string, at: number, counts: Partial<Progress_Serialize> = {}): JobEvent {
  return changed(id, at, { progress: counts });
}

function finished(id: string, at: number, status: 'completed' | 'failed' | 'cancelled', fields: Sent = {}): JobEvent {
  return changed(id, at, { status, finishedAt: at, ...fields });
}

/** Bytes copied by `at` at a steady `rate` bytes per second. */
function bytesAt(rate: number, at: number): JobEvent {
  return progress('a', at, { processedBytes: (rate * at) / 1000, totalBytes: 1e12 });
}

function run(...events: JobEvent[]): JobsState {
  return events.reduce(jobsReducer, emptyJobs());
}

function job(state: JobsState, id = 'a'): Job {
  const found = findJob(state, id);
  if (!found) {
    throw new Error(`no job ${id}`);
  }
  return found;
}

/** Freezes `value` and everything in it, so a change to it throws. */
function deepFreeze<T>(value: T): T {
  if (value && typeof value === 'object') {
    for (const inner of Object.values(value)) {
      deepFreeze(inner);
    }
    Object.freeze(value);
  }
  return value;
}

describe('statuses', () => {
  it('knows which statuses are finished', () => {
    expect(['completed', 'failed', 'cancelled', 'interrupted'].filter((s) => isJobStatus(s) && isFinished(s))).toHaveLength(4);
    for (const status of ['queued', 'pending', 'running', 'pausing', 'paused', 'cancelling'] as const) {
      expect(isFinished(status)).toBe(false);
    }
    expect(isJobStatus('running')).toBe(true);
    expect(isJobStatus('Running')).toBe(false);
  });
});

describe('changed', () => {
  it('adds a job as the backend sent it', () => {
    const state = run(changed('a', 5, { status: 'queued', detail: 'to /mnt', createdAt: 3 }));
    expect(state.jobs).toEqual([
      {
        id: 'a',
        operation: 'copy',
        label: 'Copy a',
        detail: 'to /mnt',
        status: 'queued',
        counting: false,
        progress: emptyProgress(),
        createdAt: 3,
        updatedAt: 5,
        finishedAt: null,
        failed: [],
        canRetry: false,
        canRetryAsRoot: false,
      },
    ]);
  });

  it('keeps jobs oldest first, each in its place as it changes', () => {
    const state = run(changed('a', 0), changed('b', 0), changed('c', 0), changed('b', 1, { status: 'paused' }));
    expect(state.jobs.map((held) => [held.id, held.status])).toEqual([
      ['a', 'running'],
      ['b', 'paused'],
      ['c', 'running'],
    ]);
  });

  it('takes the counts, and says while the job is counting', () => {
    const counts = {
      processedBytes: 10,
      totalBytes: 100,
      processedEntries: 1,
      totalEntries: 4,
      currentPath: '/a/one',
      currentBytes: 10,
      currentTotalBytes: 40,
    };
    const state = run(changed('a', 0, { phase: 'counting' }), progress('a', 100, counts));
    expect(job(run(changed('a', 0, { phase: 'counting' }))).counting).toBe(true);
    expect(job(state)).toMatchObject({ status: 'running', counting: false, updatedAt: 100, progress: counts });
  });

  it('never moves the last change back', () => {
    expect(job(run(changed('a', 50), changed('a', 40))).updatedAt).toBe(50);
  });

  it('takes a retry of a finished job', () => {
    const state = run(finished('a', 1, 'failed', { failures: 1 }), changed('a', 2, { status: 'queued' }));
    expect(job(state)).toMatchObject({ status: 'queued', finishedAt: null });
  });

  it('names the items that failed', () => {
    const state = run(
      finished('a', 9, 'failed', {
        failures: 2,
        failed: [
          { path: '/x/one.txt', reason: 'Disk full' },
          { path: 'smb://nas/share/two', reason: 'Gone' },
        ],
        canRetry: true,
        canRetryAsRoot: true,
      }),
    );
    expect(job(state)).toMatchObject({
      status: 'failed',
      finishedAt: 9,
      failed: [
        { path: '/x/one.txt', name: 'one.txt', reason: 'Disk full' },
        { path: 'smb://nas/share/two', name: 'two', reason: 'Gone' },
      ],
      canRetry: true,
      canRetryAsRoot: true,
    });
  });

  it('says what went wrong: the backend’s error, or how many items failed', () => {
    const io = { code: 'io', message: 'Disk full', path: '/a' } as const;
    const one = run(finished('a', 1, 'failed', { failures: 1, failed: [{ path: '/a', reason: 'Disk full' }], error: io }));
    expect(job(one).error).toBe('Disk full');
    const partial = { code: 'partial', message: '3 items could not be completed.', path: null } as const;
    const many = run(finished('a', 1, 'failed', { failures: 3, failed: [{ path: '/a', reason: 'Disk full' }], error: partial }));
    expect(job(many).error).toBe('3 items failed');
    const stuck = { code: 'io', message: 'Couldn’t rename “a”, and couldn’t put “b” back: Gone', path: null } as const;
    const rename = run(finished('a', 1, 'failed', { failures: 2, error: stuck }));
    expect(job(rename).error).toBe(stuck.message);
    const refused = run(
      finished('a', 1, 'failed', {
        failures: 1,
        failed: [{ path: '/a', reason: 'Permission denied' }],
        error: { code: 'sudo_rejected', message: 'sudo did not accept the password.', path: null },
      }),
    );
    expect(job(refused).error).toBe('sudo did not accept the password.');
    expect(job(run(finished('a', 1, 'failed', { failures: 1, failed: [{ path: '/a', reason: 'Gone' }] }))).error).toBe('Gone');
  });

  it('leaves no error on a job that didn’t fail', () => {
    for (const status of ['completed', 'cancelled'] as const) {
      expect('error' in job(run(finished('a', 9, status)))).toBe(false);
    }
  });

  it('retries only a failed job with items to run again', () => {
    expect(canRetry(job(run(finished('a', 1, 'failed', { canRetry: true }))))).toBe(true);
    expect(canRetry(job(run(finished('a', 1, 'failed'))))).toBe(false);
    expect(canRetry(job(run(finished('a', 1, 'cancelled', { canRetry: true }))))).toBe(false);
  });
});

describe('speed', () => {
  it('is unknown until two samples have been seen', () => {
    const state = run(bytesAt(1000, 0));
    expect(job(state).progress.bytesPerSecond).toBeNull();
    expect(jobSecondsLeft(job(state))).toBeNull();
  });

  it('starts at the first measured rate', () => {
    const state = run(bytesAt(4000, 0), bytesAt(4000, 500));
    expect(job(state).progress.bytesPerSecond).toBe(4000);
  });

  it('holds a steady rate however often it is sampled', () => {
    const events = [];
    for (let at = 0; at <= 3000; at += 37) {
      events.push(bytesAt(2000, at));
    }
    expect(job(run(...events)).progress.bytesPerSecond).toBeCloseTo(2000, 6);
  });

  it('moves halfway to a new rate after one half-life', () => {
    expect(SPEED_HALF_LIFE_MS).toBe(1500);
    const state = run(
      progress('a', 0, { processedBytes: 0 }),
      progress('a', 1000, { processedBytes: 1000 }),
      progress('a', 2500, { processedBytes: 1000 + 3 * 1500 }),
    );
    expect(job(state).progress.bytesPerSecond).toBeCloseTo(2000, 9);
  });

  it('measures samples from the same millisecond together with the next', () => {
    const state = run(
      progress('a', 0, { processedBytes: 0 }),
      progress('a', 1000, { processedBytes: 1000 }),
      progress('a', 1000, { processedBytes: 1500 }),
      progress('a', 2000, { processedBytes: 3000 }),
    );
    const weight = 1 - 0.5 ** (1000 / 1500);
    expect(job(state).progress.bytesPerSecond).toBeCloseTo(1000 + weight * (2000 - 1000), 9);
  });

  it('measures afresh when the counts go back', () => {
    const state = run(
      progress('a', 0, { processedBytes: 5000 }),
      progress('a', 1000, { processedBytes: 6000 }),
      progress('a', 2000, { processedBytes: 0 }),
    );
    expect(job(state).progress).toMatchObject({ bytesPerSecond: 1000, sampledAt: 2000, sampledBytes: 0 });
  });

  it("doesn't count the time a job was paused or waiting", () => {
    for (const status of ['paused', 'queued'] as const) {
      let state = run(
        progress('a', 0, { processedBytes: 0 }),
        progress('a', 1000, { processedBytes: 1000 }),
        changed('a', 1500, { status, progress: { processedBytes: 1200 } }),
      );
      expect(job(state).progress.bytesPerSecond).toBeNull();

      state = [progress('a', 60_000, { processedBytes: 1200 }), progress('a', 61_000, { processedBytes: 2200 })].reduce(
        jobsReducer,
        state,
      );
      expect(job(state).progress.bytesPerSecond).toBe(1000);
    }
  });
});

describe('jobSecondsLeft', () => {
  it('divides the bytes left by the speed', () => {
    const state = run(
      progress('a', 0, { processedBytes: 0, totalBytes: 10_000 }),
      progress('a', 1000, { processedBytes: 2000, totalBytes: 10_000 }),
    );
    expect(jobSecondsLeft(job(state))).toBe(4);
  });

  it('is null when the speed is zero', () => {
    const state = run(progress('a', 0, { processedBytes: 0, totalBytes: 100 }), progress('a', 1000, { processedBytes: 0, totalBytes: 100 }));
    expect(job(state).progress.bytesPerSecond).toBe(0);
    expect(jobSecondsLeft(job(state))).toBeNull();
  });

  it('is null when the total bytes are unknown', () => {
    const state = run(progress('a', 0, { processedBytes: 0 }), progress('a', 1000, { processedBytes: 500 }));
    expect(job(state).progress.bytesPerSecond).toBe(500);
    expect(jobSecondsLeft(job(state))).toBeNull();
  });

  it('is null once the job is finished', () => {
    const state = run(
      progress('a', 0, { totalBytes: 100 }),
      progress('a', 1000, { processedBytes: 50, totalBytes: 100 }),
      finished('a', 1100, 'failed', { progress: { processedBytes: 50, totalBytes: 100 } }),
    );
    expect(jobSecondsLeft(job(state))).toBeNull();
  });
});

/** A job the backend just took, waiting its turn. */
function start(id: string, at = 0): JobEvent {
  return changed(id, at, { status: 'queued' });
}

describe('dismissed', () => {
  it('removes a finished job', () => {
    const state = run(start('a'), start('b'), finished('a', 1, 'failed'), { type: 'dismissed', id: 'a' });
    expect(state.jobs.map((held) => held.id)).toEqual(['b']);
  });

  it('keeps an active job', () => {
    const state = run(start('a'));
    expect(jobsReducer(state, { type: 'dismissed', id: 'a' })).toBe(state);
  });
});

describe('restored', () => {
  function journalJob(id: string, status: Job['status'], fields: Partial<Job> = {}): Job {
    return {
      id,
      operation: 'copy',
      label: `Copy ${id}`,
      detail: '',
      status,
      counting: false,
      progress: { ...emptyProgress(), processedBytes: 10, totalBytes: 20 },
      createdAt: 100,
      updatedAt: 200,
      finishedAt: null,
      failed: [],
      canRetry: false,
      canRetryAsRoot: false,
      ...fields,
    };
  }

  it('makes every unfinished job interrupted', () => {
    const statuses = ['queued', 'pending', 'running', 'pausing', 'paused', 'cancelling'] as const;
    const state = run({ type: 'restored', jobs: statuses.map((status) => journalJob(status, status)) });
    for (const restoredJob of state.jobs) {
      expect(restoredJob).toMatchObject({ status: 'interrupted', finishedAt: 200 });
      expect(restoredJob.progress.processedBytes).toBe(10);
      expect(canRetry(restoredJob)).toBe(false);
    }
  });

  it('keeps finished jobs as they were', () => {
    const failed = journalJob('f', 'failed', { finishedAt: 150 });
    const state = run({ type: 'restored', jobs: [failed] });
    expect(job(state, 'f')).toBe(failed);
    // The backend no longer holds it, so it can't run again.
    expect(canRetry(failed)).toBe(false);
  });

  it('puts restored jobs before the live ones and skips ids already held', () => {
    const state = run(start('live', 500), {
      type: 'restored',
      jobs: [journalJob('old', 'completed', { finishedAt: 200 }), journalJob('live', 'running'), journalJob('old', 'failed')],
    });
    expect(state.jobs.map((held) => [held.id, held.status])).toEqual([
      ['old', 'completed'],
      ['live', 'queued'],
    ]);
  });

  it('changes nothing when there is nothing new', () => {
    const state = run(start('a'));
    expect(jobsReducer(state, { type: 'restored', jobs: [] })).toBe(state);
  });
});

describe('automatic dismissal', () => {
  const finishedAll = run(
    start('done'),
    start('stopped'),
    start('broken'),
    start('active'),
    finished('done', 1000, 'completed'),
    finished('stopped', 1000, 'cancelled'),
    finished('broken', 1000, 'failed'),
    {
      type: 'restored',
      jobs: [{ ...job(run(start('cut')), 'cut'), status: 'running', updatedAt: 0 }],
    },
  );

  it('dismisses completed jobs after 2.8 s and cancelled ones after 3 s', () => {
    expect(COMPLETED_DISMISS_MS).toBe(2800);
    expect(CANCELLED_DISMISS_MS).toBe(3000);
    expect(dismissAt(job(finishedAll, 'done'))).toBe(3800);
    expect(dismissAt(job(finishedAll, 'stopped'))).toBe(4000);

    expect(dismissDue(finishedAll, 3799)).toBe(finishedAll);
    const ids = (state: JobsState) => state.jobs.map((held) => held.id);
    expect(ids(dismissDue(finishedAll, 3800))).toEqual(['cut', 'stopped', 'broken', 'active']);
    expect(ids(dismissDue(finishedAll, 4000))).toEqual(['cut', 'broken', 'active']);
  });

  it('keeps failed and interrupted jobs until they are dismissed', () => {
    const later = dismissDue(finishedAll, 1e12);
    expect(later.jobs.map((held) => [held.id, held.status])).toEqual([
      ['cut', 'interrupted'],
      ['broken', 'failed'],
      ['active', 'queued'],
    ]);
    expect(dismissAt(job(later, 'cut'))).toBeNull();
    expect(nextDismissal(later)).toBeNull();
  });

  it('tells when the next job leaves', () => {
    expect(nextDismissal(finishedAll)).toBe(3800);
    expect(nextDismissal(dismissDue(finishedAll, 3800))).toBe(4000);
  });
});

describe('selectors', () => {
  const state = run(
    start('copy'),
    start('delete'),
    start('waiting'),
    start('old'),
    progress('copy', 1, { processedBytes: 30, totalBytes: 100, processedEntries: 1, totalEntries: 2 }),
    progress('delete', 1, { processedEntries: 3, totalEntries: 4 }),
    progress('old', 1, { processedBytes: 1, totalBytes: 1000 }),
    finished('old', 2, 'failed', { progress: { processedBytes: 1, totalBytes: 1000 } }),
  );

  it('splits active and finished jobs', () => {
    expect(activeJobs(state).map((held) => held.id)).toEqual(['copy', 'delete', 'waiting']);
    expect(finishedJobs(state).map((held) => held.id)).toEqual(['old']);
  });

  it('measures a job by bytes, else by entries', () => {
    expect(jobFraction(job(state, 'copy'))).toBe(0.3);
    expect(jobFraction(job(state, 'delete'))).toBe(0.75);
    expect(jobFraction(job(state, 'waiting'))).toBeNull();
    expect(jobFraction(job(run(start('a'), finished('a', 1, 'completed'))))).toBe(1);
  });

  it('measures the current item by its bytes', () => {
    const current = run(start('a'), progress('a', 1, { currentBytes: 5, currentTotalBytes: 20 }));
    expect(currentFraction(job(current))).toBe(0.25);
    expect(currentFraction(job(state, 'copy'))).toBeNull();
  });

  it('measures the active jobs together by bytes', () => {
    const more = jobsReducer(state, progress('waiting', 2, { processedBytes: 70, totalBytes: 100 }));
    expect(overallProgress(more)).toBe(0.5);
    expect(overallProgress(state)).toBe(0.3);
  });

  it('measures by entries when no bytes are known', () => {
    const entriesOnly = run(
      start('a'),
      start('b'),
      progress('a', 1, { processedEntries: 1, totalEntries: 4 }),
      progress('b', 1, { processedEntries: 5, totalEntries: 4 }),
    );
    expect(overallProgress(entriesOnly)).toBe(0.625);
  });

  it('is null with nothing to measure', () => {
    expect(overallProgress(emptyJobs())).toBeNull();
    expect(overallProgress(run(start('a')))).toBeNull();
  });
});

describe('immutability', () => {
  it('never changes the state it was given', () => {
    const events: JobEvent[] = [
      start('a', 0),
      start('b', 0),
      progress('a', 1, { processedBytes: 1, totalBytes: 10 }),
      progress('a', 2, { processedBytes: 5, totalBytes: 10 }),
      changed('a', 3, { status: 'pausing' }),
      changed('a', 4, { status: 'paused' }),
      changed('a', 5),
      changed('b', 6, { status: 'cancelling' }),
      finished('b', 7, 'cancelled'),
      finished('a', 8, 'completed'),
      { type: 'dismissed', id: 'a' },
    ];
    let state = deepFreeze(emptyJobs());
    for (const event of events) {
      const before = JSON.stringify(state);
      const next = jobsReducer(state, event);
      expect(JSON.stringify(state)).toBe(before);
      state = deepFreeze(next);
    }
    expect(dismissDue(state, 1e9).jobs).toEqual([]);
  });
});
