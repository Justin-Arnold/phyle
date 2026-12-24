<script setup vapor lang="ts">
import { computed } from 'vue';
import { PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger } from 'reka-ui/vapor';
import { isFinished } from '@/model/jobs';
import { useJobs } from '@/stores/jobs';
import { useNotices } from '@/stores/notices';
import { Sparkles, X } from 'lucide';
import { useChangelog } from '@/stores/changelog';
import { useSettingsWindow } from '@/stores/settingsWindow';
import LucideIcon from './LucideIcon.vue';
import JobRow from './JobRow.vue';

const log = useChangelog();
const settings = useSettingsWindow();
const jobs = useJobs();
const notices = useNotices();

function runNotice(): void {
  const action = notices.current?.action;
  notices.clear();
  action?.run();
}

/** The job the strip shows: the newest running one, or else the newest finished one. */
const shown = computed(() => {
  const list = jobs.jobs;
  const running = list.findLast((job) => !isFinished(job.status));
  return running ?? list.at(-1) ?? null;
});

/** Whether there's more than the strip shows: other jobs, or a job's failed items. */
const hasMore = computed(
  () => jobs.jobs.length > 1 || jobs.jobs.some((job) => job.failed.length > 0),
);

const listLabel = computed(() => {
  const count = jobs.jobs.length;
  // Jobs waiting their turn or paused aren't running.
  const running = jobs.jobs.filter((job) => ['running', 'pausing', 'cancelling'].includes(job.status)).length;
  if (count === 1) {
    return 'Details';
  }
  return running > 0 ? `${running} of ${count} jobs running` : `${count} jobs`;
});

/** What a screen reader hears: a job starting, finishing or failing, never its numbers. */
const announcement = computed(() => {
  const job = shown.value;
  if (!job) {
    return '';
  }
  const words: Record<string, string> = {
    queued: 'is waiting its turn',
    running: 'started',
    paused: 'paused',
    completed: 'finished',
    cancelled: 'cancelled',
    failed: 'failed',
    interrupted: 'was interrupted',
  };
  const word = words[job.status];
  return word ? `${job.label} ${word}` : '';
});

const button =
  'h-5 shrink-0 rounded-sm border border-line px-1.5 text-xs text-fg outline-none hover:bg-elevated focus-visible:border-accent';
</script>

<template>
  <footer
    class="flex h-8 shrink-0 items-center gap-3 border-t border-line bg-surface px-3 text-xs text-fg-muted"
    aria-label="Jobs"
  >
    <JobRow
      v-if="shown"
      class="min-w-0 flex-1"
      :job="shown"
    />
    <PopoverRoot v-if="hasMore">
      <PopoverTrigger :class="button">
        {{ listLabel }}
      </PopoverTrigger>
      <PopoverPortal>
        <PopoverContent
          side="top"
          align="end"
          :side-offset="6"
          class="z-(--layer-popover) flex max-h-96 w-120 flex-col divide-y divide-line overflow-y-auto rounded-md border border-line bg-overlay px-3 py-1 text-xs shadow-overlay outline-none"
        >
          <JobRow
            v-for="job in jobs.jobs.toReversed()"
            :key="job.id"
            full
            :job="job"
          />
        </PopoverContent>
      </PopoverPortal>
    </PopoverRoot>
    <span
      class="ml-auto min-w-0 truncate"
      :class="notices.current?.tone === 'error' ? 'text-danger' : 'text-fg-muted'"
      role="status"
    >{{ notices.current?.text ?? '' }}</span>
    <button
      v-if="notices.current?.action"
      type="button"
      :class="button"
      @focus="notices.pause"
      @blur="notices.resume"
      @mouseenter="notices.pause"
      @mouseleave="notices.resume"
      @click="runNotice"
    >
      {{ notices.current.action.label }}
    </button>
    <div
      v-if="log.label && !notices.current"
      class="flex shrink-0 items-center rounded-full bg-tag-purple text-on-accent"
    >
      <button
        class="flex h-6 items-center gap-1.5 rounded-l-full pr-2 pl-2.5 text-base font-medium hover:bg-on-accent/10 focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent"
        @click="settings.open('about')"
      >
        <LucideIcon
          :icon="Sparkles"
          filled
        />
        {{ log.label }}
      </button>
      <button
        class="flex h-6 w-7 items-center justify-center rounded-r-full hover:bg-on-accent/15 focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent"
        aria-label="Dismiss update notice"
        @click="log.dismiss"
      >
        <span class="flex w-full justify-center border-l border-on-accent/30">
          <LucideIcon :icon="X" />
        </span>
      </button>
    </div>
    <span
      class="sr-only"
      role="status"
    >{{ announcement }}</span>
  </footer>
</template>
