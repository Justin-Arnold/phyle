// The background jobs the UI shows: copies, moves, archives and the like.
// `jobsReducer` folds events into a plain state value and never changes the
// state it was given. Times are milliseconds, carried on each event as `at`.

import type { JobProgress_Serialize } from '@/api/bindings';

/** A job's status, spelt as the backend's journal spells it. */
export type JobStatus =
  | 'queued'
  | 'pending'
  | 'running'
  | 'pausing'
  | 'paused'
  | 'cancelling'
  | 'completed'
  | 'failed'
  | 'cancelled'
  | 'interrupted';

export const JOB_STATUSES: readonly JobStatus[] = [
  'queued',
  'pending',
  'running',
  'pausing',
  'paused',
  'cancelling',
  'completed',
  'failed',
  'cancelled',
  'interrupted',
];

/** The statuses of a job that is over and will not change again. */
export type FinishedStatus = 'completed' | 'failed' | 'cancelled' | 'interrupted';

const finishedStatuses: readonly JobStatus[] = ['completed', 'failed', 'cancelled', 'interrupted'];

/** The statuses a job can start in, and that a progress event may set. */
type WaitingOrRunning = 'queued' | 'pending' | 'running';

/** The statuses set by the user's pause and cancel requests, which progress events keep. */
const requestedStatuses: readonly JobStatus[] = ['pausing', 'paused', 'cancelling'];

/** How long a completed job stays in the list after it finishes. */
export const COMPLETED_DISMISS_MS = 2_800;
/** How long a cancelled job stays in the list after it finishes. */
export const CANCELLED_DISMISS_MS = 3_000;
/** The half-life of the speed's moving average: a sample this old counts half. */
export const SPEED_HALF_LIFE_MS = 1_500;

export interface JobProgress {
  readonly processedBytes: number;
  readonly totalBytes: number;
  readonly processedEntries: number;
  readonly totalEntries: number;
  /** The item being worked on, if any. */
  readonly currentPath: string | null;
  readonly currentBytes: number;
  readonly currentTotalBytes: number;
  /** The smoothed speed in bytes per second; null until two samples have been seen. */
  readonly bytesPerSecond: number | null;
  /**
   * When the speed was last sampled, and the processed bytes then. A sample
   * sets both; null after a pause, so the paused time isn't counted.
   */
  readonly sampledAt: number | null;
  readonly sampledBytes: number;
}

export interface Job {
  readonly id: string;
  /** What the job does, such as `copy` or `move`. */
  readonly operation: string;
  /** A short description for the jobs list. */
  readonly label: string;
  /** More about the job, such as where it copies to. */
  readonly detail: string;
  readonly status: JobStatus;
  readonly progress: JobProgress;
  readonly createdAt: number;
  /** When an event last changed the job. */
  readonly updatedAt: number;
  /** When the job finished; null while it is active. */
  readonly finishedAt: number | null;
  /** Why the job failed. */
  readonly error?: string;
}

export interface JobsState {
  /** The jobs, oldest first. */
  readonly jobs: readonly Job[];
}

export type JobEvent =
  /** The UI made a job. It starts pending unless another waiting status is given. */
  | {
      readonly type: 'started';
      readonly id: string;
      readonly operation: string;
      readonly label: string;
      readonly detail?: string;
      readonly status?: WaitingOrRunning;
      readonly at: number;
    }
  /** A `job:progress` payload from the backend. */
  | { readonly type: 'progress'; readonly progress: JobProgress_Serialize; readonly at: number }
  /** The user asked to pause; the backend hasn't stopped the job yet. */
  | { readonly type: 'pausing'; readonly id: string; readonly at: number }
  | { readonly type: 'paused'; readonly id: string; readonly at: number }
  | { readonly type: 'resumed'; readonly id: string; readonly at: number }
  | { readonly type: 'cancelling'; readonly id: string; readonly at: number }
  | {
      readonly type: 'finished';
      readonly id: string;
      readonly status: 'completed' | 'failed' | 'cancelled';
      readonly error?: string;
      readonly at: number;
    }
  /** The user closed a finished job. */
  | { readonly type: 'dismissed'; readonly id: string }
  /** Jobs read back from the journal at start; see `jobsFromJournal`. */
  | { readonly type: 'restored'; readonly jobs: readonly Job[] };

/** No jobs. */
export function emptyJobs(): JobsState {
  return { jobs: [] };
}

/** Progress with nothing counted yet. */
export function emptyProgress(): JobProgress {
  return {
    processedBytes: 0,
    totalBytes: 0,
    processedEntries: 0,
    totalEntries: 0,
    currentPath: null,
    currentBytes: 0,
    currentTotalBytes: 0,
    bytesPerSecond: null,
    sampledAt: null,
    sampledBytes: 0,
  };
}

export function isJobStatus(value: unknown): value is JobStatus {
  return JOB_STATUSES.some((status) => status === value);
}

/** Whether a job with `status` is over. */
export function isFinished(status: JobStatus): status is FinishedStatus {
  return finishedStatuses.includes(status);
}

/** The state after `event`. Events that change nothing return `state` itself. */
export function jobsReducer(state: JobsState, event: JobEvent): JobsState {
  switch (event.type) {
    case 'started':
      return started(state, event);
    case 'progress':
      return update(state, event.progress.jobId, (job) => progressed(job, event.progress, event.at));
    case 'pausing':
      return update(state, event.id, (job) =>
        job.status === 'running' || job.status === 'queued' || job.status === 'pending'
          ? { ...job, status: 'pausing', updatedAt: later(job, event.at) }
          : job,
      );
    case 'paused':
      return update(state, event.id, (job) =>
        isFinished(job.status) || job.status === 'cancelling' || job.status === 'paused'
          ? job
          : {
              ...job,
              status: 'paused',
              // The speed starts afresh on resume rather than counting the pause.
              progress: { ...job.progress, bytesPerSecond: null, sampledAt: null },
              updatedAt: later(job, event.at),
            },
      );
    case 'resumed':
      return update(state, event.id, (job) =>
        job.status === 'paused' || job.status === 'pausing'
          ? { ...job, status: 'running', updatedAt: later(job, event.at) }
          : job,
      );
    case 'cancelling':
      return update(state, event.id, (job) =>
        isFinished(job.status) || job.status === 'cancelling'
          ? job
          : { ...job, status: 'cancelling', updatedAt: later(job, event.at) },
      );
    case 'finished':
      return update(state, event.id, (job) => {
        if (isFinished(job.status)) {
          return job;
        }
        const at = later(job, event.at);
        const finished: Job = { ...job, status: event.status, updatedAt: at, finishedAt: at };
        return event.error === undefined ? finished : { ...finished, error: event.error };
      });
    case 'dismissed':
      return remove(state, (job) => job.id === event.id && isFinished(job.status));
    case 'restored':
      return restored(state, event.jobs);
  }
}

/**
 * A new job. An id already held by an active job is ignored; one held by a
 * finished job is replaced.
 */
function started(state: JobsState, event: Extract<JobEvent, { type: 'started' }>): JobsState {
  const existing = state.jobs.find((job) => job.id === event.id);
  if (existing && !isFinished(existing.status)) {
    return state;
  }

  const job: Job = {
    id: event.id,
    operation: event.operation,
    label: event.label,
    detail: event.detail ?? '',
    status: event.status ?? 'pending',
    progress: emptyProgress(),
    createdAt: event.at,
    updatedAt: event.at,
    finishedAt: null,
  };
  return { jobs: [...state.jobs.filter((held) => held.id !== event.id), job] };
}

/**
 * A job after a progress sample. Samples for finished jobs, and samples
 * older than the job's last change, are ignored.
 */
function progressed(job: Job, sample: JobProgress_Serialize, at: number): Job {
  if (isFinished(job.status) || at < job.updatedAt) {
    return job;
  }

  let status = job.status;
  if (!requestedStatuses.includes(status)) {
    // The backend reports `running`; the UI's pause and cancel requests win over it.
    status = sample.status === 'queued' || sample.status === 'pending' ? sample.status : 'running';
  }

  return {
    ...job,
    status,
    progress: {
      ...measuredSpeed(job.progress, sample.processedBytes, at),
      processedBytes: sample.processedBytes,
      totalBytes: sample.totalBytes,
      processedEntries: sample.processedEntries,
      totalEntries: sample.totalEntries,
      currentPath: sample.currentPath,
      currentBytes: sample.currentBytes,
      currentTotalBytes: sample.currentTotalBytes,
    },
    updatedAt: at,
  };
}

/**
 * The speed fields after `bytes` were processed by `at`. The speed is an
 * exponential moving average of each sample's rate, each weighted by how
 * long its interval was, so a sample `SPEED_HALF_LIFE_MS` old counts half.
 */
function measuredSpeed(
  progress: JobProgress,
  bytes: number,
  at: number,
): Pick<JobProgress, 'bytesPerSecond' | 'sampledAt' | 'sampledBytes'> {
  const { bytesPerSecond, sampledAt, sampledBytes } = progress;

  // With no sample to measure from, or fewer bytes than before (the counts
  // restarted), this sample becomes the one to measure the next from.
  if (sampledAt === null || bytes < sampledBytes) {
    return { bytesPerSecond, sampledAt: at, sampledBytes: bytes };
  }

  // Samples in the same millisecond are measured together with the next one.
  const elapsed = at - sampledAt;
  if (elapsed <= 0) {
    return { bytesPerSecond, sampledAt, sampledBytes };
  }

  const rate = ((bytes - sampledBytes) * 1000) / elapsed;
  const weight = 1 - 0.5 ** (elapsed / SPEED_HALF_LIFE_MS);
  const smoothed = bytesPerSecond === null ? rate : bytesPerSecond + weight * (rate - bytesPerSecond);
  return { bytesPerSecond: smoothed, sampledAt: at, sampledBytes: bytes };
}

/** Jobs from the journal, minus ids already held; unfinished ones become interrupted. */
function restored(state: JobsState, jobs: readonly Job[]): JobsState {
  const held = new Set(state.jobs.map((job) => job.id));
  const added: Job[] = [];
  for (const job of jobs) {
    if (held.has(job.id)) {
      continue;
    }
    held.add(job.id);
    added.push(
      isFinished(job.status)
        ? job
        : {
            ...job,
            status: 'interrupted',
            progress: { ...job.progress, bytesPerSecond: null, sampledAt: null },
            finishedAt: job.finishedAt ?? job.updatedAt,
          },
    );
  }
  return added.length === 0 ? state : { jobs: [...added, ...state.jobs] };
}

/** The state with job `id` changed by `change`; unknown ids and unchanged jobs return `state`. */
function update(state: JobsState, id: string, change: (job: Job) => Job): JobsState {
  const index = state.jobs.findIndex((job) => job.id === id);
  const job = state.jobs[index];
  if (!job) {
    return state;
  }
  const changed = change(job);
  return changed === job ? state : { jobs: state.jobs.with(index, changed) };
}

function remove(state: JobsState, gone: (job: Job) => boolean): JobsState {
  const jobs = state.jobs.filter((job) => !gone(job));
  return jobs.length === state.jobs.length ? state : { jobs };
}

/** `at`, or the job's last change if that is later, so times never go back. */
function later(job: Job, at: number): number {
  return Math.max(job.updatedAt, at);
}

/** When a finished job leaves the list on its own; null if it stays until dismissed. */
export function dismissAt(job: Job): number | null {
  if (job.finishedAt === null) {
    return null;
  }
  if (job.status === 'completed') {
    return job.finishedAt + COMPLETED_DISMISS_MS;
  }
  if (job.status === 'cancelled') {
    return job.finishedAt + CANCELLED_DISMISS_MS;
  }
  return null;
}

/** The state without the jobs due to leave by `now`; `state` itself if none are. */
export function dismissDue(state: JobsState, now: number): JobsState {
  return remove(state, (job) => {
    const at = dismissAt(job);
    return at !== null && at <= now;
  });
}

/** When the next job leaves the list on its own; null if none will. */
export function nextDismissal(state: JobsState): number | null {
  let earliest: number | null = null;
  for (const job of state.jobs) {
    const at = dismissAt(job);
    if (at !== null && (earliest === null || at < earliest)) {
      earliest = at;
    }
  }
  return earliest;
}

export function findJob(state: JobsState, id: string): Job | undefined {
  return state.jobs.find((job) => job.id === id);
}

/** The jobs not yet finished, oldest first. */
export function activeJobs(state: JobsState): Job[] {
  return state.jobs.filter((job) => !isFinished(job.status));
}

/** The finished jobs, oldest first. */
export function finishedJobs(state: JobsState): Job[] {
  return state.jobs.filter((job) => isFinished(job.status));
}

/** Whether the job can be run again: only failed jobs can; interrupted ones can't. */
export function canRetry(job: Job): boolean {
  return job.status === 'failed';
}

/**
 * How far the job has got, 0 to 1: by bytes when their total is known, else
 * by entries. A completed job is 1; null when nothing is known.
 */
export function jobFraction(job: Job): number | null {
  if (job.status === 'completed') {
    return 1;
  }
  const { processedBytes, totalBytes, processedEntries, totalEntries } = job.progress;
  if (totalBytes > 0) {
    return fraction(processedBytes, totalBytes);
  }
  if (totalEntries > 0) {
    return fraction(processedEntries, totalEntries);
  }
  return null;
}

/** How far the item being worked on has got, 0 to 1; null when its size isn't known. */
export function currentFraction(job: Job): number | null {
  const { currentBytes, currentTotalBytes } = job.progress;
  return currentTotalBytes > 0 ? fraction(currentBytes, currentTotalBytes) : null;
}

/**
 * Seconds left at the current speed. Null for a finished or paused job, when
 * the total bytes aren't known, and when the speed is unknown or zero.
 */
export function jobSecondsLeft(job: Job): number | null {
  const { bytesPerSecond, processedBytes, totalBytes } = job.progress;
  if (isFinished(job.status) || job.status === 'paused') {
    return null;
  }
  if (bytesPerSecond === null || bytesPerSecond <= 0 || totalBytes <= 0) {
    return null;
  }
  return Math.max(0, totalBytes - processedBytes) / bytesPerSecond;
}

/**
 * How far the active jobs have got together, 0 to 1: by bytes over the jobs
 * whose total bytes are known, or, when none are, by entries. Null when
 * there are no active jobs or nothing is known about them.
 */
export function overallProgress(state: JobsState): number | null {
  const active = activeJobs(state);
  let doneBytes = 0;
  let totalBytes = 0;
  let doneEntries = 0;
  let totalEntries = 0;
  for (const { progress } of active) {
    if (progress.totalBytes > 0) {
      doneBytes += Math.min(progress.processedBytes, progress.totalBytes);
      totalBytes += progress.totalBytes;
    }
    if (progress.totalEntries > 0) {
      doneEntries += Math.min(progress.processedEntries, progress.totalEntries);
      totalEntries += progress.totalEntries;
    }
  }
  if (totalBytes > 0) {
    return fraction(doneBytes, totalBytes);
  }
  if (totalEntries > 0) {
    return fraction(doneEntries, totalEntries);
  }
  return null;
}

/** `done` over `total`, kept within 0 to 1. */
function fraction(done: number, total: number): number {
  return Math.min(1, Math.max(0, done / total));
}
