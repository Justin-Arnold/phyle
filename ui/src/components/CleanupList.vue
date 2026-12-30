<script setup vapor lang="ts">
import { call } from '@/api/call';
import { commands } from '@/api/bindings';
import { Folder, File, X, ListChecks, Plus } from 'lucide';
import { displayPath } from '@/stores/cleanupReview';
import { useCollection } from '@/stores/collection';
import { useDisk } from '@/stores/disk';
import { formatSize } from '@/model/format';
import LucideIcon from './LucideIcon.vue';
const list = useCollection();
const disk = useDisk();
async function recheck(path:string) {
  list.busy = true;
  try {
    const row = await call(commands.diskInspect(path));
    if (row.protected || row.path !== path) throw new Error('The location changed or is protected.');
    list.items = list.items.map(r => r.path===path ? row : r);
    list.checked.delete(path);
    list.outcomes = list.outcomes.filter(item=>item.path!==path);
    list.status = 'Updated. Check the item again to include it.';
  } catch(e) {
    list.status = e instanceof Error ? e.message : String(e);
  } finally { list.busy = false; }
}
</script>

<template>
  <section
    data-disk
    class="flex min-h-0 flex-1 flex-col"
    aria-label="Cleanup list"
    @keydown.esc="list.open=false"
  >
    <header class="flex min-h-12 items-center gap-3 border-b border-line px-4">
      <LucideIcon
        :icon="ListChecks"
        class="text-accent"
      />
      <strong>Cleanup list</strong>
      <span class="flex-1 text-sm text-fg-muted">This session only</span>
      <button
        v-if="!disk.visible"
        data-button
        :disabled="list.busy"
        @click="list.fromFiles()"
      >
        <LucideIcon :icon="Plus" /> Collect from active pane
      </button>
      <button
        v-else
        data-button
        @click="list.open=false"
      >
        Back to {{ disk.tool }}
      </button>
    </header>
    <div class="min-h-0 flex-1 overflow-y-auto">
      <div
        v-if="list.items.length"
        class="flex items-center gap-3 border-b border-line bg-surface px-4 py-2 text-sm text-fg-muted"
      >
        <input
          type="checkbox"
          aria-label="Select all"
          :disabled="list.busy"
          :checked="list.checked.size===list.items.length"
          :indeterminate="list.checked.size>0 && list.checked.size<list.items.length"
          @change="list.all(list.checked.size!==list.items.length)"
        >
        <span class="flex-1">{{ list.items.length }} collected</span><span class="pr-10">On disk</span>
      </div>
      <div
        v-for="item in list.items"
        :key="item.path"
        class="flex items-center gap-3 border-b border-line px-4 py-2 hover:bg-surface"
      >
        <label class="flex min-w-0 flex-1 items-center gap-3">
          <input
            v-model="list.checked"
            type="checkbox"
            :value="item.path"
            :disabled="list.busy"
            :aria-label="item.name"
          >
          <LucideIcon
            :icon="item.folder ? Folder : File"
            class="text-accent"
          />
          <span
            class="flex min-w-0 flex-1 flex-col"
            :title="displayPath(item.path)"
          >
            <span class="truncate font-medium whitespace-pre">{{ displayPath(item.name) }}</span>
            <span class="text-sm wrap-anywhere whitespace-pre-wrap text-fg-muted">{{ displayPath(item.path) }}</span>
            <span
              v-if="list.keepers.has(item.path)"
              class="truncate text-sm text-accent"
            >Keeping {{ list.keepers.get(item.path)?.path }}</span>
          </span>
          <span>{{ formatSize(item.disk) }}</span>
        </label>
        <button
          data-button
          :disabled="list.busy"
          @click="recheck(item.path)"
        >
          Scan again
        </button>
        <button
          data-tool
          :aria-label="'Remove '+item.name+' from list'"
          :disabled="list.busy"
          @click="list.drop(item.path)"
        >
          <LucideIcon :icon="X" />
        </button>
      </div>
      <div
        v-if="!list.items.length"
        class="mx-auto flex max-w-96 flex-col items-center gap-3 px-4 py-12 text-center"
      >
        <LucideIcon
          :icon="ListChecks"
          class="text-accent"
        />
        <strong>Collect files and folders for review</strong>
        <p class="text-fg-muted">
          Choose Collect in Disk Explorer or Files. Items stay where they are until you confirm an action.
        </p>
      </div>
      <div
        v-if="list.outcomes.length"
        class="px-4 py-4"
      >
        <strong>Last results</strong>
        <div
          v-for="(entry,i) in list.outcomes"
          :key="i"
          class="flex justify-between gap-4 border-b border-line py-2 text-sm"
        >
          <span class="min-w-0 flex-1 wrap-anywhere">{{ entry.path }}</span>
          <span class="max-w-96 wrap-anywhere text-fg-muted">{{ entry.result }}</span>
        </div>
      </div>
    </div>
    <p
      v-if="list.selection.conflict"
      class="border-t border-line px-4 py-2 text-danger"
    >
      Unchecked item inside a selected folder · {{ list.selection.conflict }}
    </p>
    <footer class="flex flex-wrap items-center gap-2 border-t border-line bg-surface px-4 py-3">
      <div class="flex min-w-0 flex-1 flex-col gap-1">
        <span v-if="list.status">{{ list.status }}</span>
        <strong>{{ list.selection.roots.length+' selected · '+formatSize(list.bytes)+' on disk' }}</strong>
        <span class="text-sm text-fg-muted">Shared data may free less space. Trash keeps the data.</span>
      </div>
      <button
        data-button
        :disabled="list.busy || !list.checked.size || !!list.selection.conflict"
        @click="list.submit('move')"
      >
        Move…
      </button>
      <button
        data-button
        data-primary
        :disabled="list.busy || !list.checked.size || !!list.selection.conflict"
        @click="list.submit('trash')"
      >
        Move to Trash…
      </button>
      <button
        data-button
        :disabled="list.busy || !list.checked.size || !!list.selection.conflict"
        @click="list.submit('permanent')"
      >
        <span class="text-danger">Delete permanently…</span>
      </button>
    </footer>
  </section>
</template>
