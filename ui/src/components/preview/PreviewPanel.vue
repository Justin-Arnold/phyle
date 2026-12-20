<script setup vapor lang="ts">
import { computed } from 'vue';
import { TabsContent, TabsList, TabsRoot, TabsTrigger } from 'reka-ui/vapor';
import { useJobs } from '@/stores/jobs';
import { useToolRuns } from '@/stores/toolRuns';
import { useJournal } from '@/stores/journal';
import { useSurface } from '@/stores/surface';
import { useLayout } from '@/stores/layout';
import JobRow from '../JobRow.vue';
import DiskInfo from './DiskInfo.vue';
import InfoTab from './InfoTab.vue';
import LogTab from './LogTab.vue';
import ToolOutput from './ToolOutput.vue';

const jobs = useJobs();
const tools = useToolRuns();
const journal = useJournal();
const layout = useLayout();
const surface = useSurface();
const running = computed(() => jobs.active.length + tools.active.length);

const tab =
  'h-7 rounded-sm px-3 text-sm text-fg-muted outline-none hover:text-fg focus-visible:outline-1 focus-visible:outline-accent aria-selected:bg-elevated aria-selected:text-fg';
</script>

<template>
  <aside
    class="flex min-h-0 flex-col bg-surface"
    aria-label="Preview"
    :style="{ width: `${layout.previewWidth}px` }"
  >
    <TabsRoot
      v-model="layout.previewTab"
      class="flex min-h-0 flex-1 flex-col"
    >
      <div class="flex h-9 shrink-0 items-center justify-between px-2">
        <TabsList
          class="flex items-center gap-1"
          aria-label="Preview panel"
        >
          <TabsTrigger
            value="info"
            :class="tab"
          >
            Info
          </TabsTrigger>
          <TabsTrigger
            value="work"
            :class="tab"
          >
            Work<span v-if="running > 0"> ({{ running }})</span>
          </TabsTrigger>
          <TabsTrigger
            value="log"
            :class="tab"
          >
            Log
          </TabsTrigger>
        </TabsList>
        <button
          v-if="layout.previewTab === 'log'"
          type="button"
          class="h-6 rounded-sm border border-line px-2 text-sm text-fg outline-none enabled:hover:bg-elevated focus-visible:border-accent disabled:text-fg-faint"
          :disabled="!journal.canClear"
          @click="journal.clear()"
        >
          Clear Log
        </button>
      </div>
      <TabsContent
        value="info"
        class="flex min-h-0 flex-1 flex-col outline-none"
      >
        <InfoTab v-if="surface.files" />
        <DiskInfo v-else />
      </TabsContent>
      <TabsContent
        value="work"
        class="flex min-h-0 flex-1 flex-col overflow-y-auto px-3 py-1 text-xs outline-none"
      >
        <ToolOutput v-if="tools.current" />
        <template v-else>
          <div
            v-for="run in tools.active"
            :key="run.id"
            class="flex items-center gap-2 border-b border-line py-2 text-fg"
          >
            <span
              class="min-w-0 flex-1 truncate"
              :title="run.name"
            >{{ run.name }}</span>
            <button
              class="rounded-sm border border-line px-2 py-1 hover:bg-elevated"
              @click="tools.show(run.id)"
            >
              View output
            </button>
            <button
              class="rounded-sm border border-line px-2 py-1 hover:bg-elevated disabled:text-fg-faint"
              :disabled="run.stopping"
              @click="tools.stop(run.id)"
            >
              {{ run.stopping ? 'Stopping…' : 'Stop' }}
            </button>
          </div>
          <p
            v-if="jobs.jobs.length === 0 && !tools.active.length"
            class="py-3 text-sm text-fg-faint"
          >
            Nothing running.
          </p>
          <div
            v-else
            class="flex flex-col divide-y divide-line"
          >
            <JobRow
              v-for="job in jobs.jobs.toReversed()"
              :key="job.id"
              full
              :job="job"
            />
          </div>
        </template>
      </TabsContent>
      <TabsContent
        value="log"
        class="flex min-h-0 flex-1 flex-col outline-none"
      >
        <ToolOutput v-if="tools.current" />
        <LogTab v-show="!tools.current" />
      </TabsContent>
    </TabsRoot>
  </aside>
</template>
