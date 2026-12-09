<script setup vapor lang="ts">
import { computed, onMounted, shallowRef, watch } from 'vue';
import { commands, type JournalEntry_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { formatModified } from '@/model/format';
import { isFinished } from '@/model/jobs';
import { useJobs } from '@/stores/jobs';
import { useSettings } from '@/stores/settings';

/** How many of the newest entries the log shows. */
const SHOWN = 120;

const jobs = useJobs();
const settings = useSettings();
const entries = shallowRef<readonly JournalEntry_Serialize[]>([]);

async function load(): Promise<void> {
  if (!inDesktopApp()) {
    return;
  }
  const listed = await call(commands.journalList()).catch(() => null);
  if (listed) {
    entries.value = [...listed].sort((a, b) => b.updatedAt - a.updatedAt).slice(0, SHOWN);
  }
}

onMounted(load);
// The log reads the journal again as jobs finish.
watch(
  () => jobs.jobs.filter((job) => isFinished(job.status)).length,
  () => void load(),
);

const WORDS: Record<string, string> = {
  completed: 'Done',
  failed: 'Failed',
  cancelled: 'Cancelled',
  interrupted: 'Interrupted',
};

const lines = computed(() =>
  entries.value.map((entry) => {
    const payload = entry.payload as { path?: unknown } | null;
    return {
      id: entry.id,
      label: entry.label,
      status: WORDS[entry.status] ?? 'Running',
      failed: entry.status === 'failed',
      when: formatModified(Math.floor((entry.finishedAt ?? entry.updatedAt) / 1000), settings.settings.dateFormat),
      path: typeof payload?.path === 'string' ? payload.path : '',
      detail: entry.detail,
    };
  }),
);
</script>

<template>
  <div class="flex min-h-0 flex-1 flex-col overflow-y-auto">
    <p
      v-if="lines.length === 0"
      class="p-4 text-sm text-fg-faint"
    >
      Nothing done yet.
    </p>
    <ol
      v-else
      class="flex flex-col divide-y divide-line text-xs"
      aria-label="Log"
    >
      <li
        v-for="line in lines"
        :key="line.id"
        class="flex flex-col gap-0.5 px-3 py-1.5"
        :title="line.path || line.detail"
      >
        <span class="flex gap-2">
          <span class="min-w-0 flex-1 truncate text-fg">{{ line.label }}</span>
          <span :class="line.failed ? 'text-danger' : 'text-fg-muted'">{{ line.status }}</span>
        </span>
        <span class="flex gap-2 text-fg-faint">
          <span class="shrink-0 tabular-nums">{{ line.when }}</span>
          <span class="min-w-0 truncate">{{ line.detail || line.path }}</span>
        </span>
      </li>
    </ol>
  </div>
</template>
