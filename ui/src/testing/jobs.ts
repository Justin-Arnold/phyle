// A stand-in for the backend's job queue in browser tests. It answers the
// `job_*` commands and sends each change on `job:changed`, as the real queue
// does, running each job's work through the function it's given. A job can
// be held running, paused, cancelled, started now and retried; one started
// while another runs waits its turn, as on one disk.

import { emit } from '@tauri-apps/api/event';
import type {
  BatchReport_Serialize,
  CommandError_Serialize,
  FailedItem,
  ItemReport_Serialize,
  JobRequest_Deserialize,
  JobStart_Deserialize,
  JobState_Serialize,
  Outcome_Serialize,
} from '@/api/bindings';
import { nameOf } from '@/model/paths';

/** How a run went: its outcome, or the error it stopped with. */
export interface Worked {
  readonly outcome: Outcome_Serialize | null;
  readonly error?: CommandError_Serialize | null;
}

/** Runs a job's request, with the sudo password it was given. A thrown command error fails the run. */
export type Work = (request: JobRequest_Deserialize, sudo: string | null) => Worked | Promise<Worked>;

interface FakeJob {
  state: JobState_Serialize;
  /** What the current run does: the job's request, or a retry's. */
  request: JobRequest_Deserialize;
  sudo: string | null;
  /** The positions in the job's report a retry runs. */
  retrying: number[] | null;
  /** The job's outcome so far, with retries merged in. */
  outcome: Outcome_Serialize | null;
  /** Lets a held job go on. */
  go: (() => void) | null;
}

const JOB_COMMANDS = new Set([
  'job_start',
  'job_list',
  'job_pause',
  'job_resume',
  'job_cancel',
  'job_start_now',
  'job_retry',
  'job_dismiss',
]);

/** The administrator password the fake sudo refuses. */
export const WRONG_PASSWORD = 'wrong';

const holding = (status: string) => status === 'running' || status === 'pausing' || status === 'cancelling';

function commandError(code: CommandError_Serialize['code'], message: string, path: string | null = null): CommandError_Serialize {
  return { code, message, path };
}

/** The report a retry merges into: a batch's, or a sync's copies. */
function reportOf(outcome: Outcome_Serialize | null): BatchReport_Serialize | null {
  if (outcome?.kind === 'batch') {
    return outcome.report;
  }
  return outcome?.kind === 'synced' ? outcome.copied : null;
}

function positions(report: BatchReport_Serialize, keep: (item: ItemReport_Serialize) => boolean): number[] {
  return report.items.flatMap((item, position) => (keep(item) ? [position] : []));
}

const retryable = (report: BatchReport_Serialize) =>
  positions(report, (item) => item.status !== 'completed' && !item.affected);
const denied = (report: BatchReport_Serialize) =>
  positions(
    report,
    (item) =>
      item.status === 'failed' && !item.affected && item.errors.length > 0 && item.errors.every((error) => error.code === 'denied'),
  );

function unfinished(outcome: Outcome_Serialize | null): ItemReport_Serialize[] {
  switch (outcome?.kind) {
    case 'batch':
      return outcome.report.items.filter((item) => item.status !== 'completed');
    case 'synced':
      return [...outcome.trashed.items, ...outcome.copied.items].filter((item) => item.status !== 'completed');
    default:
      return [];
  }
}

function failedItems(outcome: Outcome_Serialize | null): FailedItem[] {
  if (outcome?.kind === 'renamed') {
    const { failure, stuck } = outcome.renamed;
    return [
      ...(failure ? [{ path: failure.item, reason: failure.reason.message }] : []),
      ...(stuck?.left ?? []).map((left) => ({ path: left.at, reason: `Left as “${nameOf(left.at)}”` })),
    ];
  }
  return unfinished(outcome)
    .filter((item) => item.status !== 'notStarted' && item.status !== 'cancelled')
    .map((item) => ({ path: item.from, reason: item.errors[0]?.message ?? 'It could not be completed.' }));
}

function wasCancelled(outcome: Outcome_Serialize | null): boolean {
  switch (outcome?.kind) {
    case 'batch':
      return outcome.report.cancelled;
    case 'synced':
      return outcome.trashed.cancelled || outcome.copied.cancelled;
    case 'renamed':
      return outcome.renamed.cancelled && outcome.renamed.stuck === null;
    default:
      return false;
  }
}

/** Why a job whose items failed failed, as the backend words it. */
function problem(outcome: Outcome_Serialize | null): CommandError_Serialize | null {
  if (outcome?.kind === 'renamed') {
    const { failure, stuck } = outcome.renamed;
    const quoted = (path: string) => `“${nameOf(path)}”`;
    const what = failure ? `Couldn’t rename ${quoted(failure.item)}` : 'Cancelled';
    if (stuck) {
      const because = failure ? ` (${failure.reason.message.replace(/\.$/, '')})` : '';
      return commandError('io', `${what}${because}, and couldn’t put ${quoted(stuck.item)} back: ${stuck.reason.message}`);
    }
    return failure ? commandError(failure.reason.code, `${what}, so nothing was renamed: ${failure.reason.message}`) : null;
  }
  const errors = unfinished(outcome).flatMap((item) => item.errors);
  const [only] = errors;
  if (errors.length === 1 && only) {
    return only;
  }
  return errors.length > 0 ? commandError('partial', `${unfinished(outcome).length} items could not be completed.`) : null;
}

/** What a cancelled run of `request` reports. */
function cancelledOutcome(request: JobRequest_Deserialize): Outcome_Serialize | null {
  const none = { items: [], cancelled: true };
  switch (request.kind) {
    case 'copy':
    case 'move':
    case 'delete':
    case 'restore':
      return { kind: 'batch', report: none };
    case 'sync':
      return { kind: 'synced', trashed: { items: [], cancelled: false }, copied: none };
    case 'rename':
      return { kind: 'renamed', renamed: { cancelled: true, failure: null, stuck: null } };
    default:
      return null;
  }
}

/** `first` with the items at `at` replaced, in turn, by the items of `retry`. */
function merge(first: BatchReport_Serialize, at: readonly number[], retry: BatchReport_Serialize): BatchReport_Serialize {
  const items = first.items.slice();
  at.forEach((position, step) => {
    const again = retry.items[step];
    const before = items[position];
    if (again && before) {
      items[position] = { ...again, index: before.index };
    }
  });
  return { items, cancelled: first.cancelled || retry.cancelled };
}

export class FakeJobs {
  /** While true, a job that starts stays running until `release` lets it go on. */
  hold = false;
  readonly jobs = new Map<string, FakeJob>();
  private made = 0;

  constructor(private readonly work: Work) {}

  /** Whether `cmd` is one of the queue's commands. */
  answers(cmd: string): boolean {
    return JOB_COMMANDS.has(cmd);
  }

  /** The job whose label is `label`. */
  named(label: string): JobState_Serialize | undefined {
    return [...this.jobs.values()].find((job) => job.state.label === label)?.state;
  }

  /** Lets every held job that's running go on. */
  release(): void {
    for (const job of this.jobs.values()) {
      if (job.go && holding(job.state.status)) {
        const go = job.go;
        job.go = null;
        go();
      }
    }
  }

  answer(cmd: string, args: Record<string, unknown>): unknown {
    const job = this.jobs.get(args.jobId as string);
    switch (cmd) {
      case 'job_start':
        return this.start(args.start as JobStart_Deserialize, (args.sudoPassword as string | null | undefined) ?? null);
      case 'job_list':
        return [...this.jobs.values()].map((each) => ({ ...each.state, outcome: null }));
      case 'job_pause':
        if (job?.state.status === 'running') {
          this.send(job, { status: 'pausing' });
          this.send(job, { status: 'paused' });
          this.schedule();
        }
        return null;
      case 'job_resume':
        if (job?.state.status === 'interrupted') {
          this.resumeInterrupted(job, (args.sudoPassword as string | null | undefined) ?? null);
        } else if (job?.state.status === 'paused') {
          this.send(job, { status: 'queued' });
          this.schedule();
        }
        return null;
      case 'job_start_now':
        if (job?.state.status === 'queued') {
          void this.begin(job);
        }
        return null;
      case 'job_cancel':
        if (job) {
          this.cancel(job);
        }
        return null;
      case 'job_retry':
        if (!job) {
          throw commandError('missing', 'No such job.');
        }
        return this.retry(job, (args.sudoPassword as string | null | undefined) ?? null);
      case 'job_dismiss':
        this.jobs.delete(args.jobId as string);
        return null;
      default:
        throw commandError('unsupported', `Not a job command: ${cmd}`);
    }
  }

  /**
   * Carries on with a job a quit cut short, as a fresh run. One that ran as
   * root needs a password, and sudo refuses `WRONG_PASSWORD`, which leaves
   * it interrupted, saying so.
   */
  private resumeInterrupted(job: FakeJob, sudo: string | null): void {
    if (!job.state.canResume) {
      throw commandError('invalid_input', 'Only a job that was interrupted can be resumed.');
    }
    if (job.state.asRoot && sudo === null) {
      throw commandError('sudo_needs_password', 'This job ran as an administrator, so it needs the password to resume.');
    }
    if (sudo === WRONG_PASSWORD) {
      this.send(job, { status: 'running', finishedAt: null, error: null });
      this.send(job, {
        status: 'interrupted',
        finishedAt: Date.now(),
        error: commandError('sudo_rejected', 'sudo didn’t accept that password.'),
      });
      return;
    }
    job.sudo = sudo;
    this.send(job, { status: 'queued', finishedAt: null, error: null });
    this.schedule();
  }

  /** Holds a job a quit cut short, as the backend restores one at start. */
  interrupted(request: JobRequest_Deserialize, label: string, fields: Partial<JobState_Serialize> = {}): string {
    const job = this.fresh({ request, label, immediate: false }, null);
    job.state = { ...job.state, status: 'interrupted', finishedAt: Date.now(), ...fields };
    this.jobs.set(job.state.id, job);
    return job.state.id;
  }

  private start(start: JobStart_Deserialize, sudo: string | null): JobState_Serialize {
    const job = this.fresh(start, sudo);
    this.jobs.set(job.state.id, job);
    if (start.immediate || !this.busy(job)) {
      void this.begin(job);
    } else {
      this.send(job, {});
    }
    return { ...job.state };
  }

  /** A new job, queued and not yet held. */
  private fresh(start: JobStart_Deserialize, sudo: string | null): FakeJob {
    this.made += 1;
    return {
      state: {
        id: `${start.request.kind}-${this.made}`,
        kind: start.request.kind === 'cleanup'
          ? (start.request.action === 'move' ? 'move' : 'delete')
          : start.request.kind,
        label: start.label,
        detail: start.detail ?? '',
        status: 'queued',
        phase: 'working',
        progress: {
          processedBytes: 0,
          totalBytes: 0,
          processedEntries: 0,
          totalEntries: 0,
          currentPath: null,
          currentBytes: 0,
          currentTotalBytes: 0,
        },
        failures: 0,
        error: null,
        outcome: null,
        createdAt: Date.now(),
        finishedAt: null,
        failed: [],
        canRetry: false,
        canRetryAsRoot: false,
        canResume: false,
        asRoot: sudo !== null,
      },
      request: start.request,
      sudo,
      retrying: null,
      outcome: null,
      go: null,
    };
  }

  /** Whether another job holds the disk. */
  private busy(job: FakeJob): boolean {
    return [...this.jobs.values()].some((other) => other !== job && holding(other.state.status));
  }

  /** Starts each queued job whose turn has come, oldest first. */
  private schedule(): void {
    for (const job of this.jobs.values()) {
      if (job.state.status === 'queued' && !this.busy(job)) {
        void this.begin(job);
      }
    }
  }

  private async begin(job: FakeJob): Promise<void> {
    const resuming = job.go !== null;
    this.send(job, { status: 'running', finishedAt: null });
    if (resuming) {
      // A held job resumed: it goes on when it's released.
      return;
    }
    if (this.hold) {
      await new Promise<void>((resolve) => {
        job.go = resolve;
      });
    }
    if (job.state.status === 'cancelling') {
      this.end(job, { outcome: cancelledOutcome(job.request) });
      return;
    }
    let worked: Worked;
    try {
      worked = await this.work(job.request, job.sudo);
    } catch (error) {
      worked = { outcome: null, error: error as CommandError_Serialize };
    }
    this.end(job, worked);
  }

  private cancel(job: FakeJob): void {
    const status = job.state.status;
    if (status === 'queued' || status === 'paused') {
      job.go = null;
      this.end(job, { outcome: cancelledOutcome(job.request) });
    } else if (status === 'running' || status === 'pausing') {
      this.send(job, { status: 'cancelling' });
      if (job.go) {
        const go = job.go;
        job.go = null;
        go();
      }
    }
  }

  private retry(job: FakeJob, sudo: string | null): JobState_Serialize {
    const report = reportOf(job.outcome);
    const at = report ? (sudo === null ? retryable(report) : denied(report)) : [];
    if (job.state.status !== 'failed' || !report || at.length === 0) {
      throw commandError('invalid_input', 'This job has no items that can be tried again.');
    }
    const first = job.state.kind === 'sync' && job.request.kind === 'sync' ? job.request.items : null;
    const chosen = (items: readonly { from: string; to: string }[]) =>
      at.map((position) => {
        const reported = report.items[position];
        return (
          items.find((item) => item.from === reported?.from && item.to === reported.to) ?? {
            from: reported?.from ?? '',
            to: reported?.to ?? '',
          }
        );
      });
    const request: JobRequest_Deserialize =
      job.request.kind === 'delete'
        ? { kind: 'delete', paths: at.map((position) => report.items[position]?.from ?? ''), disposal: job.request.disposal }
        : job.request.kind === 'copy' || job.request.kind === 'move'
          ? { kind: job.request.kind, items: chosen(job.request.items) }
          : { kind: 'copy', items: chosen(first ?? []) };
    job.request = request;
    job.retrying = at;
    job.sudo = sudo;
    this.send(job, { status: 'queued', error: null, failed: [], failures: 0, finishedAt: null });
    this.schedule();
    return { ...job.state };
  }

  /** Settles a run: merges a retry in place, and sends the job's ending with what this run did. */
  private end(job: FakeJob, worked: Worked): void {
    let error = worked.error ?? null;
    let own = worked.outcome;
    let outcome = own;
    const retried = reportOf(own);
    if (job.retrying && job.outcome) {
      if (error?.code === 'sudo_rejected' || error?.code === 'sudo_needs_password') {
        outcome = job.outcome;
        own = null;
      } else if (retried) {
        const merged = merge(reportOf(job.outcome) ?? { items: [], cancelled: false }, job.retrying, retried);
        outcome = job.outcome.kind === 'synced' ? { ...job.outcome, copied: merged } : { kind: 'batch', report: merged };
      }
    }
    job.retrying = null;
    job.outcome = outcome;

    const failures = unfinished(outcome).filter((item) => item.status === 'failed' || item.status === 'partial').length +
      (outcome?.kind === 'renamed' && outcome.renamed.failure ? 1 : 0);
    const cancelled = error?.code === 'cancelled' || wasCancelled(outcome);
    const failed = error !== null || failures > 0 || (outcome?.kind === 'renamed' && outcome.renamed.stuck !== null);
    const status = cancelled ? 'cancelled' : failed ? 'failed' : 'completed';
    error = status === 'failed' ? (error ?? problem(outcome)) : null;
    const report = reportOf(outcome);

    this.send(job, {
      status,
      failures,
      error,
      finishedAt: Date.now(),
      failed: status === 'failed' ? failedItems(outcome) : [],
      canRetry: status === 'failed' && report !== null && job.state.kind !== 'restore' && retryable(report).length > 0,
      canRetryAsRoot: status === 'failed' && report !== null && denied(report).length > 0,
      outcome: own,
    });
    job.state = { ...job.state, outcome: null };
    this.schedule();
  }

  private send(job: FakeJob, change: Partial<JobState_Serialize>): void {
    job.state = { ...job.state, ...change };
    void emit('job:changed', { ...job.state });
  }
}
