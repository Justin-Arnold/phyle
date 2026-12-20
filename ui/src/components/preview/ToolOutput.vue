<script setup vapor lang="ts">
import { nextTick, ref, watch } from 'vue';
import { Terminal, X } from 'lucide';
import { useToolRuns } from '@/stores/toolRuns';
import { formatSize } from '@/model/format';
import LucideIcon from '../LucideIcon.vue';

const tools = useToolRuns();
const output = ref<HTMLElement>();
const button = 'rounded-sm border border-line px-2 py-1 text-xs text-fg enabled:hover:bg-elevated disabled:text-fg-faint';
watch(() => tools.page?.end, async () => {
  const area = output.value;
  const follow = !area || area.scrollHeight - area.scrollTop - area.clientHeight < 24;
  await nextTick();
  if (output.value && follow && tools.page?.end === tools.page?.total) output.value.scrollTop = output.value.scrollHeight;
}, { immediate: true });
</script>

<template>
  <section
    v-if="tools.current"
    class="flex min-h-0 flex-1 flex-col border-t border-line"
    aria-label="Command output"
  >
    <div class="flex items-center gap-2 p-3">
      <LucideIcon
        :icon="Terminal"
        class="shrink-0 text-accent"
      />
      <div class="min-w-0 flex-1 text-sm">
        <p class="truncate font-medium text-fg">
          {{ tools.current.name }}
        </p>
        <p
          class="text-xs"
          :class="tools.current.failed ? 'text-danger' : 'text-fg-muted'"
          role="status"
        >
          {{ tools.current.result ?? (tools.current.stopping ? 'Stopping…' : 'Running…') }}
        </p>
      </div>
      <button
        v-if="!tools.current.result"
        :disabled="tools.current.stopping"
        :class="button"
        @click="tools.stop(tools.current.id)"
      >
        Stop
      </button>
      <button
        aria-label="Close output"
        class="rounded-sm p-1 text-fg-muted hover:bg-elevated hover:text-fg"
        @click="tools.close()"
      >
        <LucideIcon :icon="X" />
      </button>
    </div>
    <p
      v-if="tools.current.result && !tools.current.journalId"
      class="px-3 pb-2 text-xs text-danger"
    >
      Couldn’t save the Log entry.
    </p>
    <p
      v-if="tools.page?.storageFailed"
      class="px-3 pb-2 text-xs text-danger"
    >
      Temporary storage failed. Keeping the latest output in memory.
    </p>
    <p
      v-if="tools.page?.dropped"
      class="px-3 pb-2 text-xs text-fg-muted"
    >
      Earlier output was discarded ({{ formatSize(tools.page.dropped) }}).
    </p>
    <pre
      ref="output"
      tabindex="0"
      class="min-h-0 flex-1 overflow-auto border-y border-line bg-bg-subtle p-3 font-mono text-xs leading-5 wrap-anywhere whitespace-pre-wrap text-fg select-text"
      @keydown.stop
    >{{ tools.page?.text || (tools.current.result ? 'No output.' : '') }}</pre>
    <div
      v-if="tools.page && (tools.page.start > tools.page.dropped || tools.page.end < tools.page.total)"
      class="flex flex-wrap items-center justify-between gap-1 p-2"
    >
      <button
        :class="button"
        :disabled="tools.page.start <= tools.page.dropped"
        @click="tools.read(tools.page.start)"
      >
        Earlier
      </button>
      <button
        :class="button"
        :disabled="tools.page.end === tools.page.total"
        @click="tools.read(Math.min(tools.page.total, tools.page.end + 65536))"
      >
        Later
      </button>
      <button
        :class="button"
        :disabled="tools.page.end === tools.page.total"
        @click="tools.read()"
      >
        Latest
      </button>
    </div>
  </section>
</template>
