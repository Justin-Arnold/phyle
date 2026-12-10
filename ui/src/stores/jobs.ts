import { defineStore } from 'pinia';
import { computed, shallowRef } from 'vue';
import {
  commands,
  events,
  type JobStart_Deserialize,
  type JobState_Serialize,
  type JournalUpdate_Deserialize,
} from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { offerRoot } from '@/api/sudo';
import { inDesktopApp } from '@/api/window';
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

/** How long a running job's journal entry waits after a change, so bursts become one write. */
const JOURNAL_WAIT_MS = 450;
/** How many endings no one has asked for yet are kept, newest last. */
const KEEP_ENDINGS = 50;

/** A finished job as the backend sent it, with what that run did. */
export type JobEnding = JobState_Serialize;

export interface RunOptions {
  /** A sudo password to start with, when the user already gave one. */
  readonly sudo?: string | null;
  /**
   * Offers to run items denied access again as root, naming the work, as in
   * "Copying 3 items". Only for local items.
   */
  readonly asRoot?: string;
  /**
   * What to do with each run's ending: the first, a retry as root, and any
   * retry from the jobs list. Each carries only what its own run did.
   */
  readonly settle?: (ended: JobEnding) => void | Promise<void>;
}

/**
 * Why a finished job didn't complete, as an error to show: the backend's
 * error, or for several failed items, how many failed and the first reason.
 */
export function failureOf(ended: JobEnding): Error {
  if (ended.status === 'cancelled') {
    return new PhyleError('cancelled', 'It was cancelled.', null);
  }
  if (ended.error && ended.error.code !== 'partial') {
    return new PhyleError(ended.error.code, ended.error.message, ended.error.path);
  }
  const [first] = ended.failed;
  if (ended.failures > 1) {
    return new Error(`${ended.failures.toLocaleString()} items couldn’t be completed. ${first?.reason ?? ''}`.trim());
  }
  return new Error(first?.reason ?? 'It could not be completed.');
}

let logCounter = 0;

/** A new id for a log line the journal accepts: letters, digits and dashes only. */
function newLogId(operation: string): string {
  logCounter += 1;
  return `${operation}-${Date.now().toString(36)}-${logCounter.toString(36)}`;
}

/**
 * The background jobs: copies, moves, deletes and the like. The backend runs
 * them and sends each change on `job:changed`; this keeps a copy, with the
 * speed, and writes each job's state to the journal, so work a restart cut
 * short shows as interrupted.
 */
export const useJobs = defineStore('jobs', () => {
  const state = shallowRef<JobsState>(emptyJobs());

  /** When each job was last written to the journal, so its times never go back. */
  const written = new Map<string, number>();
  const pendingWrites = new Map<string, ReturnType<typeof setTimeout>>();
  /** Endings that came before anyone waited for them, by job id. */
  const endings = new Map<string, JobEnding>();
  /** Who waits for each job's next ending. */
  const waiting = new Map<string, ((ended: JobEnding) => void)[]>();
  /** What each job's starter does with a later ending, such as a retry's. */
  const followers = new Map<string, (ended: JobEnding) => Promise<JobEnding>>();
  let dismissTimer: ReturnType<typeof setTimeout> | null = null;
  let started = false;
  let listening: Promise<unknown> | null = null;

  /** Listens for the backend's job changes, once. */
  function listen(): Promise<unknown> {
    listening ??= events.jobChanged.listen((event) => received(event.payload));
    return listening;
  }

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
    const waitingWrite = pendingWrites.get(id);
    if (waitingWrite !== undefined) {
      clearTimeout(waitingWrite);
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

  /** Drops what was kept for jobs no longer in the list, and tells the backend to forget them. */
  function forgetGone(before: JobsState): void {
    const held = new Set(state.value.jobs.map((job) => job.id));
    for (const job of before.jobs) {
      if (!held.has(job.id)) {
        written.delete(job.id);
        followers.delete(job.id);
        endings.delete(job.id);
        void call(commands.jobDismiss(job.id)).catch(() => {});
      }
    }
  }

  function dispatch(event: JobEvent): void {
    const before = state.value;
    state.value = jobsReducer(before, event);
    if (state.value === before) {
      return;
    }
    if (event.type === 'changed') {
      const was = findJob(before, event.state.id);
      if (was?.status === event.state.status && was.counting === (event.state.phase === 'counting')) {
        writeSoon(event.state.id);
      } else {
        writeNow(event.state.id);
      }
    }
    if (event.type === 'dismissed' || event.type === 'restored') {
      forgetGone(before);
    }
    scheduleDismissal();
  }

  /** Takes in a job's state from the backend, handing an ending to whoever waits for it. */
  function received(sent: JobState_Serialize): void {
    dispatch({ type: 'changed', state: sent, at: Date.now() });
    if (!isFinished(sent.status)) {
      return;
    }
    const waiters = waiting.get(sent.id);
    if (waiters) {
      waiting.delete(sent.id);
      for (const resolve of waiters) {
        resolve(sent);
      }
      return;
    }
    endings.set(sent.id, sent);
    for (const old of endings.keys()) {
      if (endings.size <= KEEP_ENDINGS) {
        break;
      }
      endings.delete(old);
    }
  }

  /** Starts listening, takes in the jobs the backend holds, and brings back the jobs a restart cut short. */
  async function start(): Promise<void> {
    if (started || !inDesktopApp()) {
      return;
    }
    started = true;
    await listen();
    try {
      for (const job of await call(commands.jobList())) {
        dispatch({ type: 'changed', state: job, at: Date.now() });
      }
    } catch {
      // Without the list, jobs appear as they change.
    }
    try {
      await call(commands.journalPrune());
      const entries = await call(commands.journalList());
      // Only jobs that hadn't finished come back, as interrupted; finished ones are history.
      const unfinished = entries.filter((entry) => {
        const status = entry.status.trim().toLowerCase();
        const kind = (entry.payload as { kind?: unknown } | null)?.kind;
        return kind === 'queue' && !(isJobStatus(status) && isFinished(status));
      });
      const jobs = jobsFromJournal(unfinished).filter((job) => !findJob(state.value, job.id));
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

  /** The next ending of job `id`, or the one that came already. */
  function ending(id: string): Promise<JobEnding> {
    const early = endings.get(id);
    if (early) {
      endings.delete(id);
      return Promise.resolve(early);
    }
    return new Promise((resolve) => {
      waiting.set(id, [...(waiting.get(id) ?? []), resolve]);
    });
  }

  /**
   * Starts a job and waits for it to finish, settling each run as `options`
   * says. Fails only when the job can't be started.
   */
  async function run(start: JobStart_Deserialize, options: RunOptions = {}): Promise<JobEnding> {
    if (inDesktopApp()) {
      await listen();
    }
    const begun = await call(commands.jobStart(start, options.sudo ?? null));
    const follow = async (ended: JobEnding, asRootTried = false): Promise<JobEnding> => {
      await options.settle?.(ended);
      if (options.asRoot === undefined || asRootTried || !ended.canRetryAsRoot) {
        return ended;
      }
      const again = await offerRoot(ended, options.asRoot, (password) => runAgain(ended.id, password));
      return again === null ? ended : follow(again, true);
    };
    followers.set(begun.id, follow);
    return follow(await ending(begun.id));
  }

  /** Runs a failed job's items again and waits for that run to end. */
  async function runAgain(id: string, sudo: string | null): Promise<JobEnding> {
    endings.delete(id);
    const next = new Promise<JobEnding>((resolve) => {
      waiting.set(id, [...(waiting.get(id) ?? []), resolve]);
    });
    try {
      await call(commands.jobRetry(id, sudo));
    } catch (failure) {
      waiting.delete(id);
      throw failure;
    }
    return next;
  }

  /** Retry from the jobs list: runs the job's untouched items again, settled as its starter said. */
  async function retry(id: string): Promise<void> {
    try {
      const again = await runAgain(id, null);
      await followers.get(id)?.(again);
    } catch {
      // The job stays as it was; its row still says why it failed.
    }
  }

  async function pause(id: string): Promise<void> {
    await call(commands.jobPause(id)).catch(() => {});
  }

  async function resume(id: string): Promise<void> {
    await call(commands.jobResume(id)).catch(() => {});
  }

  async function cancel(id: string): Promise<void> {
    await call(commands.jobCancel(id)).catch(() => {});
  }

  async function startNow(id: string): Promise<void> {
    await call(commands.jobStartNow(id)).catch(() => {});
  }

  function dismiss(id: string): void {
    dispatch({ type: 'dismissed', id });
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
    start,
    run,
    retry,
    pause,
    resume,
    cancel,
    startNow,
    dismiss,
    log,
    newLogId,
    /** For the timing probe and tests: a job state as the backend would send it. */
    received,
    dispatch,
  };
});
