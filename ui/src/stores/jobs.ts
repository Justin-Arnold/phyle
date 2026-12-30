import { defineStore } from 'pinia';
import { computed, shallowRef } from 'vue';
import { commands, events, type JobStart_Deserialize, type JobState_Serialize } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { offerRoot } from '@/api/sudo';
import { inDesktopApp } from '@/api/window';
import {
  activeJobs,
  dismissDue,
  emptyJobs,
  foldersTouched,
  isFinished,
  jobsReducer,
  nextDismissal,
  overallProgress,
  type Job,
  type JobEvent,
  type JobsState,
} from '@/model/jobs';
import { journalLogLine, type JournalLogLine } from '@/model/journal';
import { parseLocation } from '@/model/paths';
import { useDialogs } from './dialogs';
import { useNotices } from './notices';
import { useCollection } from './collection';
import { useDisk } from './disk';
import { confirmCleanup } from './cleanupReview';
import { reloadShowing } from './pane';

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

/**
 * The background jobs: copies, moves, deletes and the like. The backend runs
 * them, journal them, and send each change on `job:changed`; this keeps a
 * copy, with the speed.
 */
export const useJobs = defineStore('jobs', () => {
  const state = shallowRef<JobsState>(emptyJobs());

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
    if (event.type === 'dismissed') {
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
    refreshAfter(sent);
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

  /** Starts listening, and takes in the jobs the backend holds, with those a restart cut short. */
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
    await call(commands.jobResume(id, null)).catch(() => {});
  }

  /**
   * Carries on with a job a quit or crash cut short. One that ran as root
   * asks for the password first; one sudo refuses comes back interrupted,
   * saying so, to resume again.
   */
  async function resumeInterrupted(job: Job): Promise<void> {
    let password: string | null = null;
    if (job.asRoot) {
      password = await useDialogs().password({
        title: 'Administrator password',
        description: `${job.label} ran with administrator rights, so resuming it needs the password.`,
        confirmLabel: 'Resume',
      });
      if (password === null) {
        return;
      }
    }
    try {
      if (job.id.startsWith('cleanup-')) {
        const collection = useCollection();
        await collection.syncProtection();
        const review = await call(commands.diskReview(null, job.id));
        if (await confirmCleanup(review, true)) {
          await collection.syncProtection();
          const disk = useDisk();
          const root = disk.root;
          const before = root && await call(commands.diskDestination(root)).catch(()=>null);
          endings.delete(job.id);
          await call(commands.diskResume(job.id, review.ready));
          const end = await ending(job.id);
          if (end.outcome?.kind==='batch') {
            collection.completed(end.outcome.report.items.filter(i=>i.status==='completed').map(i=>i.from));
          }
          if (root && root===disk.root && !disk.scanning) {
            const current = await call(commands.diskDestination(root)).catch(()=>null);
            if (before && current?.stamp===before.stamp) await disk.scan(root);
            else disk.error='The scan location changed. Choose a location again.';
          }
        }
        return;
      }
      await call(commands.jobResume(job.id, password));
    } catch (failure) {
      useNotices().failed(`Couldn’t resume ${job.label}`, failure);
    }
  }

  /**
   * Reloads the remote folders a job no one here followed touched, a
   * resumed one, where a pane shows them. Local folders are watched.
   */
  function refreshAfter(ended: JobEnding): void {
    if (followers.has(ended.id)) {
      return;
    }
    const remote = foldersTouched(ended.outcome).filter((folder) => parseLocation(folder)?.kind === 'remote');
    if (remote.length > 0) {
      void reloadShowing(remote).catch(() => {});
    }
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
    if (!inDesktopApp()) {
      return;
    }
    void call(commands.journalLog(journalLogLine(line))).catch(() => {});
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
    resumeInterrupted,
    cancel,
    startNow,
    dismiss,
    log,
    /** For the timing probe and tests: a job state as the backend would send it. */
    received,
    dispatch,
  };
});
