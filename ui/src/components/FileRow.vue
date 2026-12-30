<script setup vapor lang="ts">
import { computed } from 'vue';
import type { Entry } from '@/model/entry';
import { formatModified, formatName, formatSize } from '@/model/format';
import type { ColumnWidths } from '@/model/settings';
import { entryIcon, ICONS } from '@/model/icons';
import { tagFill, tagLabel } from '@/model/tags';
import { useSettings } from '@/stores/settings';
import LucideIcon from './LucideIcon.vue';

const props = defineProps<{
  entry: Entry;
  index: number;
  rowId: string;
  selected: boolean;
  focused: boolean;
  /** Whether this row's pane is the active one. */
  active: boolean;
  /** Whether a drag in progress would drop into this folder. */
  dropTarget?: boolean;
  /** Gives the row the alternate background, for zebra stripes. */
  striped?: boolean;
  /** Leaves out the size and date, for a narrow column. */
  compact?: boolean;
  widths: ColumnWidths;
  /** Draws the column for folders' chevrons, in list view, where folders open in place. */
  outline?: boolean;
  /** How far in the row sits: 0 for the folder's own items, 1 inside a folder open in place, and so on. */
  level?: number;
  /** Whether this folder is open in place. */
  expanded?: boolean;
  /** The open folder holding this row, when it's inside one; a drop on it goes there. */
  inFolder?: string;
}>();

/** A row's left padding, and how much further in each level sits: the chevron's column and its gap. */
const PADDING = 12;
const LEVEL_INDENT = 24;

const settings = useSettings();
const isFolder = computed(() => props.entry.kind === 'directory');
const tag = computed(() => tagFill(props.entry.tagColor));
const icon = computed(() => entryIcon(props.entry));
// Cap deep indentation before it can push the whole name out of the pane.
const indent = computed(() => {
  if (!props.level) {
    return undefined;
  }
  const preferred = PADDING + props.level * LEVEL_INDENT;
  const reserve = 96 + props.widths.size + props.widths.modified + 80;
  return { paddingLeft: `clamp(${PADDING}px, 100% - ${reserve}px, ${preferred}px)` };
});
</script>

<template>
  <div
    :id="rowId"
    role="option"
    :aria-selected="selected"
    :data-index="index"
    :data-path="entry.path"
    :data-folder="isFolder ? '' : undefined"
    :data-in-folder="inFolder"
    :data-level="outline ? (level ?? 0) : undefined"
    :aria-expanded="outline && isFolder ? expanded === true : undefined"
    :style="indent"
    class="flex h-(--row-height) items-center gap-2 px-3 text-base select-none"
    :class="[
      selected ? (active ? 'bg-selection text-fg' : 'bg-bg-subtle text-fg') : striped ? 'bg-stripe text-fg' : 'text-fg',
      focused && active ? 'outline-1 -outline-offset-1 outline-accent' : '',
      entry.isHidden ? 'opacity-60' : '',
      dropTarget ? 'bg-elevated outline-2 -outline-offset-2 outline-accent' : '',
    ]"
  >
    <!-- A folder's chevron opens it in place; other rows keep the column, so the icons line up. -->
    <span
      v-if="outline"
      class="grid size-4 shrink-0 place-items-center"
    >
      <span
        v-if="isFolder"
        class="grid size-4 place-items-center rounded-sm text-fg-faint hover:text-fg"
        data-disclosure
        :title="expanded ? 'Collapse (←)' : 'Expand (→)'"
        aria-hidden="true"
      >
        <LucideIcon
          :icon="ICONS['chevron-right']"
          class="transition-transform"
          :class="expanded ? 'rotate-90' : ''"
        />
      </span>
    </span>
    <LucideIcon
      :icon="ICONS[icon]"
      :class="isFolder ? 'text-info' : 'text-fg-muted'"
      :data-icon="icon"
    />
    <span class="min-w-0 flex-1 truncate">{{ formatName(entry.name) }}</span>
    <span class="flex w-3 shrink-0 justify-center">
      <span
        v-if="tag"
        class="size-2 rounded-full"
        :class="tag"
        aria-hidden="true"
      />
      <span
        v-if="tag"
        class="sr-only"
      >, tagged {{ tagLabel(entry.tagColor) }}</span>
    </span>
    <span
      v-if="entry.error"
      class="shrink-0 rounded-sm bg-danger px-1 text-xs text-on-accent"
      :title="entry.error"
    >!<span class="sr-only">, can’t be read: {{ entry.error }}</span></span>
    <template v-if="!compact">
      <span
        v-if="widths.size"
        class="w-(--col-size) shrink-0 text-right text-sm text-fg-muted tabular-nums"
      >
        {{ isFolder ? '' : formatSize(entry.size) }}
      </span>
      <span
        v-if="widths.modified"
        class="w-(--col-modified) shrink-0 truncate pl-3 text-sm text-fg-muted tabular-nums"
      >
        {{ formatModified(entry.modifiedAt, settings.settings.dateFormat) }}
      </span>
    </template>
    <span
      v-else-if="isFolder"
      class="shrink-0 text-fg-faint"
      aria-hidden="true"
    >›</span>
  </div>
</template>
