<script setup vapor lang="ts">
import { computed, nextTick, onBeforeUnmount, shallowRef, useTemplateRef, watch } from 'vue';
import { activeDrag } from '@/interaction/drag';
import type { Entry } from '@/model/entry';
import { visibleEntries } from '@/model/filter';
import { formatName } from '@/model/format';
import { entryIcon, ICONS } from '@/model/icons';
import { nameOf } from '@/model/paths';
import { clickRow, createSelection, reconcileSelection, type Selection } from '@/model/selection';
import { sortEntries } from '@/model/sorting';
import { tagFill } from '@/model/tags';
import { folderSource } from '@/sources';
import { useArchives } from '@/stores/archives';
import { useLaunching } from '@/stores/launching';
import { usePane, type PaneId } from '@/stores/pane';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';
import LucideIcon from './LucideIcon.vue';

const props = defineProps<{ paneId: PaneId }>();
const pane = usePane(props.paneId);
const settings = useSettings();
const workspace = useWorkspace();
const launching = useLaunching();

/** One column: a folder's items, with a selection of its own. */
interface Column {
  readonly folder: string;
  readonly entries: readonly Entry[];
  readonly selection: Selection;
  readonly error: string | null;
}

const columns = shallowRef<readonly Column[]>([]);
const strip = useTemplateRef<HTMLElement>('strip');
/** The most items a column shows; a bigger folder is better opened in the pane. */
const COLUMN_LIMIT = 2_000;
let request = 0;
/** Stops the column listings under way. */
let listings: AbortController | null = null;

/** Stops the listings under way and gives the signal for the next ones. */
function nextListings(): AbortSignal {
  listings?.abort();
  listings = new AbortController();
  return listings.signal;
}

onBeforeUnmount(() => listings?.abort());

/** A folder's items as the pane shows its own: in its order, hidden ones as the setting says. */
async function listed(folder: string, signal: AbortSignal): Promise<{ entries: readonly Entry[]; error: string | null }> {
  try {
    const listing = await folderSource().list(folder, null, { signal });
    const sorted = sortEntries(listing, pane.sortKey, pane.sortDirection);
    return { entries: visibleEntries(sorted, { showHidden: settings.settings.showHidden, query: '' }), error: null };
  } catch (failure) {
    return { entries: [], error: failure instanceof Error ? failure.message : String(failure) };
  }
}

/** Opens `folder` as column `index`, closing the columns after it. */
async function openColumn(index: number, folder: string): Promise<void> {
  const mine = ++request;
  const { entries, error } = await listed(folder, nextListings());
  if (mine !== request) {
    return;
  }
  const column: Column = { folder, entries, selection: createSelection(entries.map((entry) => entry.path)), error };
  columns.value = [...columns.value.slice(0, index), column];
  await nextTick();
  showLastColumn();
}

/** Scrolls the columns sideways so the last one is all in view, or its start if it's wider than the view. */
function showLastColumn(): void {
  const last = strip.value?.lastElementChild;
  if (!strip.value || !last) {
    return;
  }
  const view = strip.value.getBoundingClientRect();
  const column = last.getBoundingClientRect();
  const past = column.right - view.right;
  if (past > 0) {
    strip.value.scrollLeft += Math.min(past, column.left - view.left);
  }
}

// The first column shows the folder focused in the pane's own list.
watch(
  () => (pane.focused?.kind === 'directory' ? pane.focused.path : null),
  (folder) => {
    request += 1;
    listings?.abort();
    columns.value = [];
    if (folder !== null) {
      void openColumn(0, folder);
    }
  },
  { immediate: true },
);

// When the pane's folder has listed again, so do the columns, each keeping its
// selection. A folder still arriving changes the pane's entries on every batch,
// so the columns follow finished listings only.
watch(
  () => [pane.listed, pane.sortKey, pane.sortDirection, settings.settings.showHidden],
  () => refreshColumns(),
);

// A remote change in a child column need not reload the pane's main folder.
onBeforeUnmount(pane.registerColumns({
  entriesIn: (folder) => columns.value.find((column) => column.folder === folder)?.entries,
  refresh: refreshColumns,
}));

async function refreshColumns(folders?: readonly string[]): Promise<void> {
  const before = columns.value;
  if (!before.some((column) => !folders || folders.includes(column.folder))) {
    return;
  }
  const mine = ++request;
  const signal = nextListings();
  const fresh = await Promise.all(before.map(async (column) => {
    if (folders && !folders.includes(column.folder)) {
      return column;
    }
    const next = await listed(column.folder, signal);
    const paths = next.entries.map((entry) => entry.path);
    const selection = reconcileSelection(column.selection, column.entries.map((entry) => entry.path), paths);
    return { folder: column.folder, entries: next.entries, selection, error: next.error };
  }));
  if (mine === request) {
    columns.value = fresh;
  }
}

function onClick(event: MouseEvent, columnIndex: number, rowIndex: number): void {
  const column = columns.value[columnIndex];
  const entry = column?.entries[rowIndex];
  if (!column || !entry) {
    return;
  }
  workspace.activate(props.paneId);
  const paths = column.entries.map((each) => each.path);
  const selection = clickRow(column.selection, paths, rowIndex, { shift: event.shiftKey, ctrl: event.ctrlKey });
  const kept = [...columns.value.slice(0, columnIndex), { ...column, selection }];
  columns.value = kept;
  // A folder picked on its own opens the next column.
  if (entry.kind === 'directory' && !event.shiftKey && !event.ctrlKey) {
    void openColumn(columnIndex + 1, entry.path);
  } else {
    request += 1;
    listings?.abort();
  }
}

function onDoubleClick(entry: Entry): void {
  // A local archive opens as a folder too.
  if (entry.kind === 'directory') {
    void pane.open(entry.path);
    workspace.focusPane(props.paneId);
  } else if (useArchives().browse(pane, entry)) {
    workspace.focusPane(props.paneId);
  } else {
    void launching.open(entry);
  }
}

const isPicked = (column: Column, index: number, entry: Entry) =>
  column.selection.picked.size > 0 ? column.selection.picked.has(entry.path) : column.selection.cursor === index;

const shown = computed(() => columns.value);

/** The folder a drag in progress would drop into, if it's in this pane. */
const dropFolder = computed(() => {
  const target = activeDrag.value?.target;
  return target && target.pane === props.paneId ? target.folder : null;
});
</script>

<template>
  <div
    ref="strip"
    class="flex min-w-0 flex-1 overflow-x-auto"
    data-child-columns
  >
    <div
      v-for="(column, columnIndex) in shown"
      :key="column.folder"
      role="listbox"
      aria-multiselectable="true"
      :aria-label="nameOf(column.folder) || column.folder"
      :data-column-pane="paneId"
      :data-column-folder="column.folder"
      :data-multiple="column.selection.picked.size > 1 ? '' : undefined"
      class="flex w-60 shrink-0 flex-col overflow-y-auto border-l border-line"
      :class="dropFolder === column.folder ? 'bg-bg-subtle' : ''"
    >
      <p
        v-if="column.error"
        class="p-3 text-sm text-danger"
      >
        {{ column.error }}
      </p>
      <p
        v-else-if="column.entries.length === 0"
        class="p-3 text-sm text-fg-faint"
      >
        Empty folder
      </p>
      <div
        v-for="(entry, rowIndex) in column.entries.slice(0, COLUMN_LIMIT)"
        :key="entry.path"
        role="option"
        :aria-selected="isPicked(column, rowIndex, entry)"
        :data-path="entry.path"
        :data-folder="entry.kind === 'directory' ? '' : undefined"
        class="flex h-7 shrink-0 items-center gap-2 px-3 text-base select-none"
        :class="[
          isPicked(column, rowIndex, entry) ? 'bg-selection text-fg' : 'text-fg',
          entry.isHidden ? 'opacity-60' : '',
          dropFolder === entry.path ? 'bg-elevated outline-2 -outline-offset-2 outline-accent' : '',
        ]"
        :title="entry.path"
        @click="onClick($event, columnIndex, rowIndex)"
        @dblclick="onDoubleClick(entry)"
      >
        <LucideIcon
          :icon="ICONS[entryIcon(entry)]"
          :class="entry.kind === 'directory' ? 'text-info' : 'text-fg-muted'"
          :data-icon="entryIcon(entry)"
        />
        <span class="min-w-0 flex-1 truncate">{{ formatName(entry.name) }}</span>
        <span
          v-if="tagFill(entry.tagColor)"
          class="size-2 shrink-0 rounded-full"
          :class="tagFill(entry.tagColor)"
          aria-hidden="true"
        />
        <span
          v-if="entry.kind === 'directory'"
          class="shrink-0 text-fg-faint"
          aria-hidden="true"
        >›</span>
      </div>
      <p
        v-if="column.entries.length > COLUMN_LIMIT"
        class="p-3 text-xs text-fg-faint"
      >
        And {{ (column.entries.length - COLUMN_LIMIT).toLocaleString() }} more. Double-click the folder to see them all.
      </p>
    </div>
  </div>
</template>
