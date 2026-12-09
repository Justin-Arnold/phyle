import { describe, expect, it } from 'vitest';
import type { JobProgress_Serialize } from '@/api/bindings';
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

/** A `job:progress` payload for `jobId`, with nothing counted unless given. */
function sample(jobId: string, fields: Partial<JobProgress_Serialize> = {}): JobProgress_Serialize {
  return {
    jobId,
    operation: 'copy',
    status: 'running',
    processedBytes: 0,
    totalBytes: 0,
    processedEntries: 0,
    totalEntries: 0,
    currentPath: null,
    currentBytes: 0,
    currentTotalBytes: 0,
    ...fields,
  };
}

function start(id: string, at = 0, extra: Partial<Extract<JobEvent, { type: 'started' }>> = {}): JobEvent {
  return { type: 'started', id, operation: 'copy', label: `Copy ${id}`, at, ...extra };
}

function progress(id: string, at: number, fields: Partial<JobProgress_Serialize> = {}): JobEvent {
  return { type: 'progress', progress: sample(id, fields), at };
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

describe('started', () => {
  it('adds a pending job', () => {
    const state = run(start('a', 5, { detail: 'to /mnt' }));
    expect(state.jobs).toEqual([
      {
        id: 'a',
        operation: 'copy',
        label: 'Copy a',
        detail: 'to /mnt',
        status: 'pending',
        progress: emptyProgress(),
        createdAt: 5,
        updatedAt: 5,
        finishedAt: null,
      },
    ]);
  });

  it('can start a job queued', () => {
    expect(job(run(start('a', 0, { status: 'queued' }))).status).toBe('queued');
  });

  it('keeps jobs oldest first', () => {
    expect(run(start('a'), start('b'), start('c')).jobs.map((held) => held.id)).toEqual(['a', 'b', 'c']);
  });

  it('ignores an id an active job holds', () => {
    const state = run(start('a', 0));
    expect(jobsReducer(state, start('a', 10))).toBe(state);
  });

  it('replaces a finished job with the same id', () => {
    const state = run(start('a', 0), { type: 'finished', id: 'a', status: 'failed', at: 1 }, start('a', 10));
    expect(state.jobs).toHaveLength(1);
    expect(job(state)).toMatchObject({ status: 'pending', createdAt: 10, finishedAt: null });
  });
});

describe('progress', () => {
  it('takes the counts and marks the job running', () => {
    const state = run(
      start('a', 0),
      progress('a', 100, {
        processedBytes: 10,
        totalBytes: 100,
        processedEntries: 1,
        totalEntries: 4,
        currentPath: '/a/one',
        currentBytes: 10,
        currentTotalBytes: 40,
      }),
    );
    expect(job(state)).toMatchObject({
      status: 'running',
      updatedAt: 100,
      progress: {
        processedBytes: 10,
        totalBytes: 100,
        processedEntries: 1,
        totalEntries: 4,
        currentPath: '/a/one',
        currentBytes: 10,
        currentTotalBytes: 40,
      },
    });
  });

  it('keeps a waiting status the backend reports', () => {
    expect(job(run(start('a'), progress('a', 1, { status: 'queued' }))).status).toBe('queued');
  });

  it('ignores unknown job ids', () => {
    const state = run(start('a'));
    expect(jobsReducer(state, progress('b', 10))).toBe(state);
  });

  it('ignores samples older than the last change', () => {
    const state = run(start('a', 0), progress('a', 200, { processedBytes: 50 }));
    expect(jobsReducer(state, progress('a', 150, { processedBytes: 20 }))).toBe(state);
    expect(job(jobsReducer(state, progress('a', 200, { processedBytes: 60 }))).progress.processedBytes).toBe(60);
  });

  it('ignores samples for finished jobs', () => {
    const state = run(start('a'), { type: 'finished', id: 'a', status: 'completed', at: 5 });
    expect(jobsReducer(state, progress('a', 10))).toBe(state);
  });

  it("keeps the user's pause and cancel requests", () => {
    for (const type of ['pausing', 'paused', 'cancelling'] as const) {
      const state = run(start('a'), progress('a', 1), { type, id: 'a', at: 2 }, progress('a', 3, { processedBytes: 9 }));
      expect(job(state).status).toBe(type);
      expect(job(state).progress.processedBytes).toBe(9);
    }
  });
});

describe('speed', () => {
  it('is unknown until two samples have been seen', () => {
    const state = run(start('a'), bytesAt(1000, 0));
    expect(job(state).progress.bytesPerSecond).toBeNull();
    expect(jobSecondsLeft(job(state))).toBeNull();
  });

  it('starts at the first measured rate', () => {
    const state = run(start('a'), bytesAt(4000, 0), bytesAt(4000, 500));
    expect(job(state).progress.bytesPerSecond).toBe(4000);
  });

  it('holds a steady rate however often it is sampled', () => {
    const events = [start('a')];
    for (let at = 0; at <= 3000; at += 37) {
      events.push(bytesAt(2000, at));
    }
    expect(job(run(...events)).progress.bytesPerSecond).toBeCloseTo(2000, 6);
  });

  it('moves halfway to a new rate after one half-life', () => {
    expect(SPEED_HALF_LIFE_MS).toBe(1500);
    const state = run(
      start('a'),
      progress('a', 0, { processedBytes: 0 }),
      progress('a', 1000, { processedBytes: 1000 }),
      progress('a', 2500, { processedBytes: 1000 + 3 * 1500 }),
    );
    expect(job(state).progress.bytesPerSecond).toBeCloseTo(2000, 9);
  });

  it('measures samples from the same millisecond together with the next', () => {
    const state = run(
      start('a'),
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
      start('a'),
      progress('a', 0, { processedBytes: 5000 }),
      progress('a', 1000, { processedBytes: 6000 }),
      progress('a', 2000, { processedBytes: 0 }),
    );
    expect(job(state).progress).toMatchObject({ bytesPerSecond: 1000, sampledAt: 2000, sampledBytes: 0 });
  });

  it("doesn't count the time a job was paused", () => {
    let state = run(
      start('a'),
      progress('a', 0, { processedBytes: 0 }),
      progress('a', 1000, { processedBytes: 1000 }),
      { type: 'paused', id: 'a', at: 1500 },
    );
    expect(job(state).progress.bytesPerSecond).toBeNull();

    state = [
      { type: 'resumed', id: 'a', at: 60_000 } as const,
      progress('a', 60_000, { processedBytes: 1200 }),
      progress('a', 61_000, { processedBytes: 2200 }),
    ].reduce(jobsReducer, state);
    expect(job(state).progress.bytesPerSecond).toBe(1000);
  });
});

describe('jobSecondsLeft', () => {
  it('divides the bytes left by the speed', () => {
    const state = run(
      start('a'),
      progress('a', 0, { processedBytes: 0, totalBytes: 10_000 }),
      progress('a', 1000, { processedBytes: 2000, totalBytes: 10_000 }),
    );
    expect(jobSecondsLeft(job(state))).toBe(4);
  });

  it('is null when the speed is zero', () => {
    const state = run(
      start('a'),
      progress('a', 0, { processedBytes: 0, totalBytes: 100 }),
      progress('a', 1000, { processedBytes: 0, totalBytes: 100 }),
    );
    expect(job(state).progress.bytesPerSecond).toBe(0);
    expect(jobSecondsLeft(job(state))).toBeNull();
  });

  it('is null when the total bytes are unknown', () => {
    const state = run(start('a'), progress('a', 0, { processedBytes: 0 }), progress('a', 1000, { processedBytes: 500 }));
    expect(job(state).progress.bytesPerSecond).toBe(500);
    expect(jobSecondsLeft(job(state))).toBeNull();
  });

  it('is null once the job is finished', () => {
    const state = run(
      start('a'),
      progress('a', 0, { totalBytes: 100 }),
      progress('a', 1000, { processedBytes: 50, totalBytes: 100 }),
      { type: 'finished', id: 'a', status: 'failed', at: 1100 },
    );
    expect(jobSecondsLeft(job(state))).toBeNull();
  });
});

describe('pause, resume and cancel', () => {
  it('goes from running to pausing to paused and back to running', () => {
    let state = run(start('a'), progress('a', 1));
    state = jobsReducer(state, { type: 'pausing', id: 'a', at: 2 });
    expect(job(state)).toMatchObject({ status: 'pausing', updatedAt: 2 });
    state = jobsReducer(state, { type: 'paused', id: 'a', at: 3 });
    expect(job(state).status).toBe('paused');
    state = jobsReducer(state, { type: 'resumed', id: 'a', at: 4 });
    expect(job(state)).toMatchObject({ status: 'running', updatedAt: 4 });
  });

  it('can resume a job that was still pausing', () => {
    const state = run(start('a'), progress('a', 1), { type: 'pausing', id: 'a', at: 2 }, { type: 'resumed', id: 'a', at: 3 });
    expect(job(state).status).toBe('running');
  });

  it('only resumes paused jobs', () => {
    const state = run(start('a'), progress('a', 1));
    expect(jobsReducer(state, { type: 'resumed', id: 'a', at: 2 })).toBe(state);
  });

  it('cancels a paused job', () => {
    const state = run(start('a'), { type: 'paused', id: 'a', at: 1 }, { type: 'cancelling', id: 'a', at: 2 });
    expect(job(state).status).toBe('cancelling');
    expect(jobsReducer(state, { type: 'paused', id: 'a', at: 3 })).toBe(state);
    expect(jobsReducer(state, { type: 'pausing', id: 'a', at: 3 })).toBe(state);
  });

  it('ignores requests for finished jobs', () => {
    const state = run(start('a'), { type: 'finished', id: 'a', status: 'completed', at: 1 });
    for (const type of ['pausing', 'paused', 'resumed', 'cancelling'] as const) {
      expect(jobsReducer(state, { type, id: 'a', at: 2 })).toBe(state);
    }
  });

  it('ignores unknown job ids', () => {
    const state = run(start('a'));
    for (const type of ['pausing', 'paused', 'resumed', 'cancelling'] as const) {
      expect(jobsReducer(state, { type, id: 'b', at: 2 })).toBe(state);
    }
    expect(jobsReducer(state, { type: 'finished', id: 'b', status: 'failed', at: 2 })).toBe(state);
    expect(jobsReducer(state, { type: 'dismissed', id: 'b' })).toBe(state);
  });
});

describe('finished', () => {
  it('records the outcome and when', () => {
    const state = run(start('a'), progress('a', 1), { type: 'finished', id: 'a', status: 'failed', error: 'Disk full', at: 9 });
    expect(job(state)).toMatchObject({ status: 'failed', error: 'Disk full', updatedAt: 9, finishedAt: 9 });
  });

  it('leaves no error on a job that completed', () => {
    const state = run(start('a'), { type: 'finished', id: 'a', status: 'completed', at: 9 });
    expect('error' in job(state)).toBe(false);
  });

  it('never finishes before the last change', () => {
    const state = run(start('a'), progress('a', 50), { type: 'finished', id: 'a', status: 'cancelled', at: 40 });
    expect(job(state).finishedAt).toBe(50);
  });

  it('only finishes a job once', () => {
    const state = run(start('a'), { type: 'finished', id: 'a', status: 'cancelled', at: 1 });
    expect(jobsReducer(state, { type: 'finished', id: 'a', status: 'failed', at: 2 })).toBe(state);
  });
});

describe('dismissed', () => {
  it('removes a finished job', () => {
    const state = run(start('a'), start('b'), { type: 'finished', id: 'a', status: 'failed', at: 1 }, { type: 'dismissed', id: 'a' });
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
      progress: { ...emptyProgress(), processedBytes: 10, totalBytes: 20 },
      createdAt: 100,
      updatedAt: 200,
      finishedAt: null,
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
    expect(canRetry(failed)).toBe(true);
  });

  it('puts restored jobs before the live ones and skips ids already held', () => {
    const state = run(start('live', 500), {
      type: 'restored',
      jobs: [journalJob('old', 'completed', { finishedAt: 200 }), journalJob('live', 'running'), journalJob('old', 'failed')],
    });
    expect(state.jobs.map((held) => [held.id, held.status])).toEqual([
      ['old', 'completed'],
      ['live', 'pending'],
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
    { type: 'finished', id: 'done', status: 'completed', at: 1000 },
    { type: 'finished', id: 'stopped', status: 'cancelled', at: 1000 },
    { type: 'finished', id: 'broken', status: 'failed', at: 1000 },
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
      ['active', 'pending'],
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
    { type: 'finished', id: 'old', status: 'failed', at: 2 },
  );

  it('splits active and finished jobs', () => {
    expect(activeJobs(state).map((held) => held.id)).toEqual(['copy', 'delete', 'waiting']);
    expect(finishedJobs(state).map((held) => held.id)).toEqual(['old']);
  });

  it('measures a job by bytes, else by entries', () => {
    expect(jobFraction(job(state, 'copy'))).toBe(0.3);
    expect(jobFraction(job(state, 'delete'))).toBe(0.75);
    expect(jobFraction(job(state, 'waiting'))).toBeNull();
    expect(jobFraction(job(run(start('a'), { type: 'finished', id: 'a', status: 'completed', at: 1 })))).toBe(1);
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
      { type: 'pausing', id: 'a', at: 3 },
      { type: 'paused', id: 'a', at: 4 },
      { type: 'resumed', id: 'a', at: 5 },
      { type: 'cancelling', id: 'b', at: 6 },
      { type: 'finished', id: 'b', status: 'cancelled', at: 7 },
      { type: 'finished', id: 'a', status: 'completed', at: 8 },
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
