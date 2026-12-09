import { defineStore } from 'pinia';
import { computed, shallowRef } from 'vue';
import { commands, events, type JournalUpdate_Deserialize } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import type { FailedItem } from '@/model/batch';
import {
  activeJobs,
  dismissDue,
  emptyJobs,
  findJob,
  isFinished,
  isJobStatus,
  jobsReducer,
  nextDismissal,
  overallProgress,
  type Job,
  type JobEvent,
  type JobsState,
} from '@/model/jobs';
import {
  jobsFromJournal,
  journalLogUpdate,
  journalQueueUpdate,
  type JournalLogLine,
  type JournalPut,
} from '@/model/journal';

/** How long a running job's journal entry waits after a progress event, so bursts become one write. */
const JOURNAL_WAIT_MS = 450;

export interface JobRequest {
  /** What the job does, such as `copy`; the journal keeps it. */
  readonly operation: string;
  /** A short description for the jobs list, such as "Copying 3 items". */
  readonly label: string;
  /** More about the job, such as where it copies to. */
  readonly detail?: string;
}

/** How a job ended, as the one who ran it reports it. */
export interface JobEnding {
  readonly status: 'completed' | 'failed' | 'cancelled';
  /** Why it failed, in a line. */
  readonly error?: string;
  /** The items that didn't complete, shown with the job. */
  readonly failed?: readonly FailedItem[];
  /** Runs the job again for the items safe to retry; only a failed job offers it. */
  readonly retry?: () => void;
}

/** What a finished job keeps only in memory: its failed items and how to retry it. */
export interface JobExtras {
  readonly failed: readonly FailedItem[];
  readonly retry: (() => void) | null;
}

let jobCounter = 0;

/** A new job id the journal accepts: letters, digits and dashes only. */
function newJobId(operation: string): string {
  jobCounter += 1;
  return `${operation}-${Date.now().toString(36)}-${jobCounter.toString(36)}`;
}

/**
 * The background jobs: copies, moves, deletes and the like. Progress comes
 * from the backend's `job:progress` events; each job's state goes to the
 * journal, so work a restart cut short shows as interrupted.
 */
export const useJobs = defineStore('jobs', () => {
  const state = shallowRef<JobsState>(emptyJobs());
  const extras = shallowRef<ReadonlyMap<string, JobExtras>>(new Map());

  /** When each job was last written to the journal, so its times never go back. */
  const written = new Map<string, number>();
  const pendingWrites = new Map<string, ReturnType<typeof setTimeout>>();
  let dismissTimer: ReturnType<typeof setTimeout> | null = null;
  let started = false;

  function put(entry: JournalPut | null): void {
    // The timing probe's stand-in job is never journalled.
    if (entry === null || !inDesktopApp() || entry.id.startsWith('simulated-')) {
      return;
    }
    written.set(entry.id, entry.updatedAt);
    void call(commands.journalPut(entry as JournalUpdate_Deserialize)).catch(() => {});
  }

  /** Writes the job's entry now, dropping any write that was waiting. */
  function writeNow(id: string): void {
    const waiting = pendingWrites.get(id);
    if (waiting !== undefined) {
      clearTimeout(waiting);
      pendingWrites.delete(id);
    }
    const job = findJob(state.value, id);
    if (job) {
      put(journalQueueUpdate(job, Date.now(), written.get(id)));
    }
  }

  function writeSoon(id: string): void {
    if (pendingWrites.has(id)) {
      return;
    }
    pendingWrites.set(
      id,
      setTimeout(() => {
        pendingWrites.delete(id);
        writeNow(id);
      }, JOURNAL_WAIT_MS),
    );
  }

  /** Sets a timer for the next job due to leave the list on its own. */
  function scheduleDismissal(): void {
    if (dismissTimer !== null) {
      clearTimeout(dismissTimer);
      dismissTimer = null;
    }
    const due = nextDismissal(state.value);
    if (due === null) {
      return;
    }
    dismissTimer = setTimeout(
      () => {
        dismissTimer = null;
        const before = state.value;
        state.value = dismissDue(before, Date.now());
        forgetGone(before);
        scheduleDismissal();
      },
      Math.max(0, due - Date.now()),
    );
  }

  /** Drops what was kept for jobs no longer in the list. */
  function forgetGone(before: JobsState): void {
    const held = new Set(state.value.jobs.map((job) => job.id));
    const gone = before.jobs.filter((job) => !held.has(job.id));
    if (gone.length === 0) {
      return;
    }
    const next = new Map(extras.value);
    for (const job of gone) {
      next.delete(job.id);
      written.delete(job.id);
    }
    extras.value = next;
  }

  function dispatch(event: JobEvent): void {
    const before = state.value;
    state.value = jobsReducer(before, event);
    if (state.value === before) {
      return;
    }
    if (event.type === 'progress') {
      writeSoon(event.progress.jobId);
    } else if ('id' in event && event.type !== 'dismissed') {
      writeNow(event.id);
    }
    if (event.type === 'finished' || event.type === 'dismissed' || event.type === 'restored') {
      forgetGone(before);
      scheduleDismissal();
    }
  }

  /** Starts listening for progress and brings back the jobs a restart cut short. */
  async function start(): Promise<void> {
    if (started || !inDesktopApp()) {
      return;
    }
    started = true;
    void events.jobProgress.listen((event) => dispatch({ type: 'progress', progress: event.payload, at: Date.now() }));
    try {
      await call(commands.journalPrune());
      const entries = await call(commands.journalList());
      // Only jobs that hadn't finished come back, as interrupted; finished ones are history.
      const unfinished = entries.filter((entry) => {
        const status = entry.status.trim().toLowerCase();
        const kind = (entry.payload as { kind?: unknown } | null)?.kind;
        return kind === 'queue' && !(isJobStatus(status) && isFinished(status));
      });
      const jobs = jobsFromJournal(unfinished);
      if (jobs.length > 0) {
        dispatch({ type: 'restored', jobs });
        // Written back as interrupted, so the next start doesn't show them again.
        for (const job of jobs) {
          const restored = findJob(state.value, job.id);
          if (restored) {
            put(journalQueueUpdate(restored, Date.now(), restored.updatedAt));
          }
        }
      }
    } catch {
      // Without the journal, the list starts empty.
    }
  }

  /** Adds a running job to the list and returns its id, for the backend command to carry. */
  function begin(request: JobRequest): string {
    const id = newJobId(request.operation);
    dispatch({ type: 'started', ...request, id, status: 'running', at: Date.now() });
    return id;
  }

  /** Marks a job finished, keeping its failed items and its retry with it. */
  function end(id: string, ending: JobEnding): void {
    const failed = ending.failed ?? [];
    const retry = ending.status === 'failed' ? (ending.retry ?? null) : null;
    if (failed.length > 0 || retry) {
      extras.value = new Map(extras.value).set(id, { failed, retry });
    }
    const event: JobEvent = { type: 'finished', id, status: ending.status, at: Date.now() };
    dispatch(ending.error === undefined ? event : { ...event, error: ending.error });
  }

  async function pause(id: string): Promise<void> {
    dispatch({ type: 'pausing', id, at: Date.now() });
    await call(commands.jobPause(id)).catch(() => {});
    dispatch({ type: 'paused', id, at: Date.now() });
  }

  async function resume(id: string): Promise<void> {
    await call(commands.jobResume(id)).catch(() => {});
    dispatch({ type: 'resumed', id, at: Date.now() });
  }

  async function cancel(id: string): Promise<void> {
    dispatch({ type: 'cancelling', id, at: Date.now() });
    await call(commands.jobCancel(id)).catch(() => {});
  }

  function dismiss(id: string): void {
    dispatch({ type: 'dismissed', id });
  }

  /** Runs a failed job again, in place of the one shown. */
  function retry(id: string): void {
    const again = extras.value.get(id)?.retry;
    if (again) {
      dismiss(id);
      again();
    }
  }

  /** Logs an operation that finished at once, such as a rename. */
  function log(line: JournalLogLine): void {
    put(journalLogUpdate(line, Date.now()));
  }

  return {
    state,
    jobs: computed<readonly Job[]>(() => state.value.jobs),
    active: computed(() => activeJobs(state.value)),
    overall: computed(() => overallProgress(state.value)),
    extras,
    start,
    begin,
    end,
    pause,
    resume,
    cancel,
    dismiss,
    retry,
    log,
    newLogId: (operation: string) => newJobId(operation),
    /** For the timing probe: progress as the backend would send it. */
    dispatch,
  };
});
