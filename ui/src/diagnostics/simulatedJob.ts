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
  if (timer !== null) {
    clearInterval(timer);
    timer = null;
    jobs.dispatch({ type: 'finished', id: SIMULATED_JOB_ID, status: 'cancelled', at: Date.now() });
    jobs.dispatch({ type: 'dismissed', id: SIMULATED_JOB_ID });
    return;
  }
  const total = 8_000_000_000;
  let done = 0;
  jobs.dispatch({
    type: 'started',
    id: SIMULATED_JOB_ID,
    operation: 'copy',
    label: 'Simulated copy',
    status: 'running',
    at: Date.now(),
  });
  timer = setInterval(() => {
    done = (done + FILE_BYTES) % total;
    const file = Math.floor(done / FILE_BYTES);
    jobs.dispatch({
      type: 'progress',
      at: Date.now(),
      progress: {
        jobId: SIMULATED_JOB_ID,
        operation: 'copy',
        status: 'running',
        processedBytes: done,
        totalBytes: total,
        processedEntries: file,
        totalEntries: Math.floor(total / FILE_BYTES),
        currentPath: `/tmp/file ${file}`,
        currentBytes: 0,
        currentTotalBytes: FILE_BYTES,
      },
    });
  }, 1000 / UPDATES_PER_SECOND);
}
