// The background jobs the UI shows: copies, moves, archives and the like.
// The backend runs them and sends each change of a job; `jobsReducer` folds
// those into a plain state value, adding the speed, and never changes the
// state it was given. Times are milliseconds, carried on each event as `at`.

import type { JobState_Serialize, Outcome_Serialize } from '@/api/bindings';
import type { FailedItem } from './batch';
import { nameOf, parentOf } from './paths';

/**
 * A job's status, spelt as the backend's journal spells it. `pending` comes
 * only from journals written before the backend ran jobs.
 */
export type JobStatus =
  | 'queued'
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
  /** Whether a running job is still counting what it will do. */
  readonly counting: boolean;
  readonly progress: JobProgress;
  readonly createdAt: number;
  /** When an event last changed the job. */
  readonly updatedAt: number;
  /** When the job finished; null while it is active. */
  readonly finishedAt: number | null;
  /** Why the job failed. */
  readonly error?: string;
  /** The items that didn't complete, once it finished. */
  readonly failed: readonly FailedItem[];
  /** Whether Retry would run some of its items again. */
  readonly canRetry: boolean;
  /** Whether items denied access could run again as root. */
  readonly canRetryAsRoot: boolean;
  /** Whether Resume would carry on with a job a quit or crash cut short. */
  readonly canResume: boolean;
  /** Whether the job runs as root, so resuming it asks for the password. */
  readonly asRoot: boolean;
}

export interface JobsState {
  /** The jobs, oldest first. */
  readonly jobs: readonly Job[];
}

export type JobEvent =
  /** A job as the backend sent it, on `job:changed` or from `job_list`. */
  | { readonly type: 'changed'; readonly state: JobState_Serialize; readonly at: number }
  /** The user closed a finished job. */
  | { readonly type: 'dismissed'; readonly id: string };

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

/**
 * The folders a job's items went from and to, as its outcome says: those a
 * job no one here followed, a resumed one, may have changed.
 */
export function foldersTouched(outcome: Outcome_Serialize | null): string[] {
  const reports =
    outcome?.kind === 'batch' ? [outcome.report] : outcome?.kind === 'synced' ? [outcome.trashed, outcome.copied] : [];
  const folders = reports.flatMap((report) =>
    report.items.flatMap((item) => [parentOf(item.from), item.to ? parentOf(item.to) : null]),
  );
  return [...new Set(folders.filter((folder): folder is string => folder !== null))];
}

/** Whether a job with `status` is over. */
export function isFinished(status: JobStatus): status is FinishedStatus {
  return finishedStatuses.includes(status);
}

/** The state after `event`. Events that change nothing return `state` itself. */
export function jobsReducer(state: JobsState, event: JobEvent): JobsState {
  switch (event.type) {
    case 'changed':
      return changed(state, event.state, event.at);
    case 'dismissed':
      return remove(state, (job) => job.id === event.id && isFinished(job.status));
  }
}

/**
 * What the job row says went wrong: the backend's error, or for several
 * failed items, how many failed. An interrupted job says why a resume
 * didn't start.
 */
function errorText(sent: JobState_Serialize): string | undefined {
  // A resume sudo refused the password for comes back interrupted, saying so.
  if (sent.status === 'interrupted') {
    return sent.error?.message;
  }
  if (sent.status !== 'failed') {
    return undefined;
  }
  if (sent.error && sent.error.code !== 'partial') {
    return sent.error.message;
  }
  if (sent.failures > 1) {
    return `${sent.failures.toLocaleString()} items failed`;
  }
  return sent.failed[0]?.reason ?? sent.error?.message ?? 'It could not be completed.';
}

/**
 * The job as the backend sent it, keeping the speed measured so far. The
 * speed starts afresh while the job waits or is paused, so that time isn't
 * counted, and when a retry starts its counts again.
 */
function changed(state: JobsState, sent: JobState_Serialize, at: number): JobsState {
  const index = state.jobs.findIndex((job) => job.id === sent.id);
  const before = state.jobs[index];
  const moving = sent.status === 'running' || sent.status === 'cancelling';
  const sample = sent.progress;
  const speed = moving
    ? measuredSpeed(before?.progress ?? emptyProgress(), sample.processedBytes, at)
    : { bytesPerSecond: null, sampledAt: null, sampledBytes: sample.processedBytes };
  const error = errorText(sent);

  const job: Job = {
    id: sent.id,
    operation: sent.kind,
    label: sent.label,
    detail: sent.detail,
    status: sent.status,
    counting: sent.phase === 'counting',
    progress: {
      ...speed,
      processedBytes: sample.processedBytes,
      totalBytes: sample.totalBytes,
      processedEntries: sample.processedEntries,
      totalEntries: sample.totalEntries,
      currentPath: sample.currentPath,
      currentBytes: sample.currentBytes,
      currentTotalBytes: sample.currentTotalBytes,
    },
    createdAt: sent.createdAt,
    updatedAt: before ? later(before, at) : at,
    finishedAt: sent.finishedAt,
    ...(error === undefined ? {} : { error }),
    failed: sent.failed.map((item) => ({ path: item.path, name: nameOf(item.path) || item.path, reason: item.reason })),
    canRetry: sent.canRetry,
    canRetryAsRoot: sent.canRetryAsRoot,
    canResume: sent.canResume,
    asRoot: sent.asRoot,
  };

  return before ? { jobs: state.jobs.with(index, job) } : { jobs: [...state.jobs, job] };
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

/** Whether the job can be run again: a failed job with items it left untouched. */
export function canRetry(job: Job): boolean {
  return job.status === 'failed' && job.canRetry;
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
