<script setup vapor lang="ts">
import { computed } from 'vue';
import { formatSize, formatSpeed, formatTimeLeft } from '@/model/format';
import { canRetry, isFinished, jobFraction, jobSecondsLeft, type Job } from '@/model/jobs';
import { nameOf } from '@/model/paths';
import { useJobs } from '@/stores/jobs';

const props = defineProps<{
  job: Job;
  /** In the jobs list: room for the current file and the failed items. */
  full?: boolean;
}>();

const jobs = useJobs();
/** How many failed items the list shows before "and N more". */
const SHOWN_FAILURES = 50;

const finished = computed(() => isFinished(props.job.status));
const percent = computed(() => Math.round((jobFraction(props.job) ?? 0) * 100));

const counts = computed(() => {
  const progress = props.job.progress;
  if (progress.totalBytes > 0) {
    return `${formatSize(progress.processedBytes)} of ${formatSize(progress.totalBytes)}`;
  }
  if (progress.totalEntries > 0) {
    return `${progress.processedEntries.toLocaleString()} of ${progress.totalEntries.toLocaleString()} items`;
  }
  return '';
});

/** A word or two on where the job is, then its numbers while it runs. */
const status = computed(() => {
  const job = props.job;
  switch (job.status) {
    case 'queued':
      return 'Queued';
    case 'running':
      if (job.counting) {
        return 'Counting…';
      }
      return [counts.value, formatSpeed(job.progress.bytesPerSecond), formatTimeLeft(jobSecondsLeft(job))]
        .filter(Boolean)
        .join(' · ');
    case 'pausing':
      return 'Pausing…';
    case 'paused':
      return counts.value ? `Paused · ${counts.value}` : 'Paused';
    case 'cancelling':
      return 'Cancelling…';
    case 'completed':
      return 'Done';
    case 'cancelled':
      return 'Cancelled';
    case 'failed':
      return job.error ?? 'Failed';
    case 'interrupted':
      return job.error ?? 'Interrupted when Phyle last closed';
  }
  return '';
});

const current = computed(() => {
  const path = props.job.progress.currentPath;
  return path && !finished.value ? nameOf(path) || path : '';
});

const failures = computed(() => props.job.failed);
const retryable = computed(() => canRetry(props.job));

const button =
  'h-5 shrink-0 rounded-sm border border-line px-1.5 text-xs text-fg outline-none hover:bg-elevated focus-visible:border-accent';
</script>

<template>
  <div
    class="flex min-w-0 flex-col gap-1"
    :class="full ? 'py-2 wrap-anywhere' : ''"
  >
    <div
      class="flex min-w-0 gap-x-2"
      :class="full ? 'flex-wrap items-start gap-y-1.5' : 'items-center'"
    >
      <span
        class="min-w-0 text-fg"
        :class="full ? 'flex-1 text-sm font-medium leading-5' : 'truncate'"
        :title="full ? undefined : job.label"
      >{{ job.label }}</span>
      <!-- In Work and the popover, give the bar and status a line each below the controls. -->
      <div
        v-if="!finished"
        class="h-1.5 overflow-hidden rounded-full bg-elevated"
        :class="full ? 'order-last w-full' : 'w-40 shrink-0'"
        role="progressbar"
        :aria-label="job.label"
        aria-valuemin="0"
        aria-valuemax="100"
        :aria-valuenow="percent"
      >
        <div
          class="h-full bg-accent"
          :class="job.status === 'paused' || job.status === 'pausing' ? 'opacity-50' : ''"
          :style="{ width: `${percent}%` }"
        />
      </div>
      <span
        v-if="status"
        class="min-w-0 tabular-nums"
        :class="[full ? 'order-last w-full' : 'truncate', job.status === 'failed' ? 'text-danger' : 'text-fg-muted']"
      >{{ status }}</span>
      <span
        v-if="!full && current"
        class="min-w-0 truncate text-fg-faint"
      >{{ current }}</span>
      <span class="ml-auto flex shrink-0 gap-1">
        <template v-if="!finished">
          <button
            v-if="job.status === 'queued'"
            type="button"
            :class="button"
            @click="jobs.startNow(job.id)"
          >
            Start now
          </button>
          <button
            v-else-if="job.status === 'paused' || job.status === 'pausing'"
            type="button"
            :class="button"
            @click="jobs.resume(job.id)"
          >
            Resume
          </button>
          <button
            v-else
            type="button"
            :class="button"
            :disabled="job.status === 'cancelling'"
            @click="jobs.pause(job.id)"
          >
            Pause
          </button>
          <button
            type="button"
            :class="button"
            :disabled="job.status === 'cancelling'"
            @click="jobs.cancel(job.id)"
          >
            Cancel
          </button>
        </template>
        <template v-else>
          <button
            v-if="job.status === 'interrupted' && job.canResume"
            type="button"
            :class="button"
            @click="jobs.resumeInterrupted(job)"
          >
            {{ job.id.startsWith('cleanup-') ? 'Review remaining' : 'Resume' }}
          </button>
          <button
            v-if="retryable"
            type="button"
            :class="button"
            @click="jobs.retry(job.id)"
          >
            Retry
          </button>
          <button
            type="button"
            :class="button"
            :aria-label="`Dismiss ${job.label}`"
            @click="jobs.dismiss(job.id)"
          >
            Dismiss
          </button>
        </template>
      </span>
    </div>
    <p
      v-if="full && current"
      class="text-fg-muted"
    >
      {{ current }}
    </p>
    <p
      v-if="full && job.detail"
      class="text-fg-muted"
    >
      {{ job.detail }}
    </p>
    <ul
      v-if="full && failures.length > 0"
      class="max-h-40 overflow-y-auto rounded-sm border border-line bg-bg px-2 py-1"
      :aria-label="`Items that failed in ${job.label}`"
    >
      <li
        v-for="item in failures.slice(0, SHOWN_FAILURES)"
        :key="item.path"
        class="flex flex-wrap gap-x-2"
      >
        <span
          class="text-fg"
          :title="item.path"
        >{{ item.name }}</span>
        <span class="text-fg-muted">{{ item.reason }}</span>
      </li>
      <li
        v-if="failures.length > SHOWN_FAILURES"
        class="text-fg-faint"
      >
        and {{ (failures.length - SHOWN_FAILURES).toLocaleString() }} more
      </li>
    </ul>
  </div>
</template>
