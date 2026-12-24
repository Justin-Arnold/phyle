<script setup vapor lang="ts">
import { COLUMN_LIMITS, type ColumnWidths } from '@/model/settings';
import type { PaneId } from '@/stores/pane';
import type { SortDirection, SortKey } from '@/model/sorting';
import { useSettings } from '@/stores/settings';

const props = defineProps<{ paneId: PaneId; widths: ColumnWidths; sortKey: SortKey; sortDirection: SortDirection }>();
const emit = defineEmits<{ sort: [key: SortKey] }>();

const settings = useSettings();
const STEP = 12;
const BIG_STEP = 36;

type Column = 'size' | 'modified';

function setWidth(column: Column, width: number): void {
  const { min, max } = COLUMN_LIMITS[column];
  const widths = settings.settings.columnWidths;
  const side = { ...widths[props.paneId], [column]: Math.round(Math.min(max, Math.max(min, width))) };
  settings.update({ columnWidths: { ...widths, [props.paneId]: side } });
}

const resetWidth = (column: Column) => setWidth(column, COLUMN_LIMITS[column].initial);

let drag: { column: Column; pointerId: number; startX: number; startWidth: number } | null = null;

// The handle sits on a column's left edge, so dragging left widens it.
function onPointerDown(event: PointerEvent, column: Column): void {
  if (event.button !== 0) {
    return;
  }
  event.preventDefault();
  drag = { column, pointerId: event.pointerId, startX: event.clientX, startWidth: props.widths[column] };
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}

function onPointerMove(event: PointerEvent): void {
  if (drag && event.pointerId === drag.pointerId) {
    setWidth(drag.column, drag.startWidth - (event.clientX - drag.startX));
  }
}

function onPointerUp(event: PointerEvent): void {
  if (drag && event.pointerId === drag.pointerId) {
    drag = null;
  }
}

function onKeydown(event: KeyboardEvent, column: Column): void {
  const width = props.widths[column];
  const step = event.shiftKey ? BIG_STEP : STEP;
  const keys: Record<string, () => void> = {
    ArrowLeft: () => setWidth(column, width + step),
    ArrowRight: () => setWidth(column, width - step),
    Home: () => setWidth(column, COLUMN_LIMITS[column].min),
    End: () => setWidth(column, COLUMN_LIMITS[column].max),
    Enter: () => resetWidth(column),
  };
  const action = keys[event.key];
  if (action) {
    event.preventDefault();
    action();
  }
}

const NAMES: Record<SortKey, string> = { name: 'Name', extension: 'Extension', size: 'Size', modified: 'Modified', none: 'Unsorted' };

function sortLabel(key: SortKey): string {
  if (props.sortKey !== key) {
    return `Sort by ${NAMES[key].toLowerCase()}`;
  }
  return `${NAMES[key]}, sorted ${props.sortDirection === 'asc' ? 'up' : 'down'}; click to reverse`;
}

const arrow = (key: SortKey) => (props.sortKey === key ? (props.sortDirection === 'asc' ? '▲' : '▼') : '');

const button = 'h-full min-w-0 truncate rounded-sm px-1 outline-none hover:text-fg focus-visible:outline-1 focus-visible:outline-accent';
const handle =
  'absolute top-1 bottom-1 left-0 w-1 cursor-col-resize rounded-full outline-none hover:bg-accent focus-visible:bg-accent';
</script>

<template>
  <div class="flex h-7 shrink-0 items-center gap-2 border-b border-line px-3 text-xs text-fg-faint select-none">
    <!-- As wide as a row's chevron column and icon, so the labels line up with the names. -->
    <span
      class="w-10 shrink-0"
      aria-hidden="true"
    />
    <button
      type="button"
      :class="[button, 'flex-1 text-left']"
      :aria-label="sortLabel('name')"
      @click="emit('sort', 'name')"
    >
      Name {{ arrow('name') }}
    </button>
    <span
      class="w-3 shrink-0"
      aria-hidden="true"
    />
    <div
      v-if="widths.size"
      class="relative flex h-full w-(--col-size) shrink-0 justify-end"
    >
      <span
        role="separator"
        aria-orientation="vertical"
        aria-label="Size column width"
        :aria-valuemin="COLUMN_LIMITS.size.min"
        :aria-valuemax="COLUMN_LIMITS.size.max"
        :aria-valuenow="widths.size"
        tabindex="0"
        :class="handle"
        @pointerdown="onPointerDown($event, 'size')"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @dblclick="resetWidth('size')"
        @keydown="onKeydown($event, 'size')"
      />
      <button
        type="button"
        :class="[button, 'text-right']"
        :aria-label="sortLabel('size')"
        @click="emit('sort', 'size')"
      >
        {{ arrow('size') }} Size
      </button>
    </div>
    <div
      v-if="widths.modified"
      class="relative flex h-full w-(--col-modified) shrink-0"
    >
      <span
        role="separator"
        aria-orientation="vertical"
        aria-label="Modified column width"
        :aria-valuemin="COLUMN_LIMITS.modified.min"
        :aria-valuemax="COLUMN_LIMITS.modified.max"
        :aria-valuenow="widths.modified"
        tabindex="0"
        :class="handle"
        @pointerdown="onPointerDown($event, 'modified')"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @dblclick="resetWidth('modified')"
        @keydown="onKeydown($event, 'modified')"
      />
      <button
        type="button"
        :class="[button, 'pl-2 text-left']"
        :aria-label="sortLabel('modified')"
        @click="emit('sort', 'modified')"
      >
        Modified {{ arrow('modified') }}
      </button>
    </div>
  </div>
</template>
