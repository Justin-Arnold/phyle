<script setup vapor lang="ts">
import { computed, onBeforeUnmount, onMounted } from 'vue';
import { events } from '@/api/bindings';
import { inDesktopApp } from '@/api/window';
import { formatModified } from '@/model/format';
import { useToolRuns } from '@/stores/toolRuns';
import { useJournal } from '@/stores/journal';
import { useSettings } from '@/stores/settings';

const tools = useToolRuns();
const journal = useJournal();
const settings = useSettings();
let closed = false;
let stopListening: (() => void) | undefined;

// Job events can precede the writer's commit. Listen for committed changes,
// including quick actions, dismissals and cleanup, while the Log is open.
onMounted(async () => {
  if (!inDesktopApp()) {
    return;
  }
  const stop = await events.journalChanged.listen(() => void journal.refresh()).catch(() => undefined);
  if (closed) {
    stop?.();
    return;
  }
  stopListening = stop;
  await journal.refresh();
});
onBeforeUnmount(() => {
  closed = true;
  stopListening?.();
});

const WORDS: Record<string, string> = {
  completed: 'Done',
  failed: 'Failed',
  cancelled: 'Cancelled',
  interrupted: 'Interrupted',
};

const lines = computed(() =>
  journal.page.entries.map((entry) => {
    return {
      id: entry.id,
      run: tools.byJournal.get(entry.id),
      label: entry.label,
      status: WORDS[entry.status] ?? 'Running',
      failed: entry.status === 'failed',
      when: formatModified(Math.floor((entry.finishedAt ?? entry.updatedAt) / 1000), settings.settings.dateFormat),
      path: entry.path ?? '',
      detail: entry.error ?? entry.detail,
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
      No entries in the Log.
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
        <button
          v-if="line.run"
          class="mt-1 self-start rounded-sm border border-line px-2 py-1 text-fg hover:bg-elevated"
          @click="tools.show(line.run)"
        >
          View output
        </button>
      </li>
    </ol>
  </div>
</template>
