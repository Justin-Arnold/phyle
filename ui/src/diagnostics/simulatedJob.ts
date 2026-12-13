import type { JobState_Serialize } from '@/api/bindings';
import { useJobs } from '@/stores/jobs';

/** The id the stand-in job runs under; the jobs store never journals it. */
export const SIMULATED_JOB_ID = 'simulated-copy';

const UPDATES_PER_SECOND = 30;
const FILE_BYTES = 9_000_000;
let timer: ReturnType<typeof setInterval> | null = null;

export function isSimulating(): boolean {
  return timer !== null;
}

/**
 * Starts or stops a stand-in job that reports 30 times a second, as a busy
 * copy does, through the same jobs store, so the cost of progress updates can
 * be measured while scrolling.
 */
export function toggleSimulatedJob(): void {
  const jobs = useJobs();
  const createdAt = Date.now();
  const total = 8_000_000_000;
  const state = (status: JobState_Serialize['status'], done: number): JobState_Serialize => {
    const file = Math.floor(done / FILE_BYTES);
    return {
      id: SIMULATED_JOB_ID,
      kind: 'copy',
      label: 'Simulated copy',
      detail: '',
      status,
      phase: 'working',
      progress: {
        processedBytes: done,
        totalBytes: total,
        processedEntries: file,
        totalEntries: Math.floor(total / FILE_BYTES),
        currentPath: `/tmp/file ${file}`,
        currentBytes: 0,
        currentTotalBytes: FILE_BYTES,
      },
      failures: 0,
      error: null,
      outcome: null,
      createdAt,
      finishedAt: status === 'cancelled' ? Date.now() : null,
      failed: [],
      canRetry: false,
      canRetryAsRoot: false,
      canResume: false,
      asRoot: false,
    };
  };
  if (timer !== null) {
    clearInterval(timer);
    timer = null;
    jobs.received(state('cancelled', 0));
    jobs.dismiss(SIMULATED_JOB_ID);
    return;
  }
  let done = 0;
  jobs.received(state('running', done));
  timer = setInterval(() => {
    done = (done + FILE_BYTES) % total;
    jobs.received(state('running', done));
  }, 1000 / UPDATES_PER_SECOND);
}
