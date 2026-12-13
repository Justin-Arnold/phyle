<script setup vapor lang="ts">
import { computed, useTemplateRef } from 'vue';
import {
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
  RadioGroupItem,
  RadioGroupRoot,
} from 'reka-ui/vapor';
import type { CompareSide_Serialize } from '@/api/bindings';
import { formatModified, formatSize } from '@/model/format';
import {
  ACTION_LABELS,
  ROW_LIMIT,
  rowKey,
  STATUS_LABELS,
  STATUS_ORDER,
  targetSide,
  type SyncDirection,
  type SyncRow,
} from '@/model/folderSync';
import { useFolderCompare } from '@/stores/folderCompare';
import { useSettings } from '@/stores/settings';

const compare = useFolderCompare();
const settings = useSettings();
const filterField = useTemplateRef<HTMLInputElement>('filterField');

/** The rows rendered: the first ones the filter shows, up to the limit. */
const listed = computed(() => compare.shown.slice(0, ROW_LIMIT));
const unlisted = computed(() => compare.shown.length - listed.value.length);
const identical = computed(() => compare.comparison?.identical ?? 0);

/** The rows shown that can take part in the sync, for the box that includes them all. */
const takingPart = computed(() => compare.shown.filter((row) => compare.actionOf(row) !== null));
const includedShown = computed(() => takingPart.value.filter((row) => compare.included(row)).length);
const allShown = computed(() => takingPart.value.length > 0 && includedShown.value === takingPart.value.length);
const someShown = computed(() => includedShown.value > 0 && !allShown.value);

const target = computed(() => targetSide(compare.direction));

function sizeOf(side: CompareSide_Serialize | null): string {
  if (side === null) {
    return '—';
  }
  return side.isDir ? 'Folder' : formatSize(side.size);
}

function dateOf(side: CompareSide_Serialize | null): string {
  return side === null ? '' : formatModified(side.modifiedAt, settings.settings.dateFormat);
}

function actionText(row: SyncRow): string {
  const action = compare.actionOf(row);
  return action === null ? '' : ACTION_LABELS[action];
}

const isChecked = (event: Event) => (event.target as HTMLInputElement).checked;

// The filter field takes focus, so typing narrows the list at once.
function onOpenAutoFocus(event: Event): void {
  event.preventDefault();
  filterField.value?.focus();
}

const button =
  'h-7 shrink-0 rounded-md border border-line px-3 text-sm text-fg outline-none hover:bg-elevated focus-visible:border-accent disabled:text-fg-faint disabled:hover:bg-transparent';
const primary =
  'h-7 shrink-0 rounded-md bg-accent px-4 text-sm text-on-accent outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-fg disabled:bg-elevated disabled:text-fg-faint';
const segment =
  'h-6 rounded-sm px-3 text-sm text-fg-muted outline-none hover:text-fg focus-visible:outline-1 focus-visible:outline-accent aria-checked:bg-elevated aria-checked:text-fg';
const chip =
  'flex h-6 items-center gap-1 rounded-full border border-line px-2 text-xs text-fg-muted outline-none hover:text-fg focus-visible:border-accent aria-pressed:border-accent aria-pressed:bg-elevated aria-pressed:text-fg';
const cell = 'truncate pr-3';
/** Header cells stay in view while the rows scroll. */
const head = 'sticky top-0 bg-surface font-normal';
</script>

<template>
  <DialogRoot
    :open="compare.isOpen"
    @update:open="(open: boolean) => !open && compare.close()"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/80" />
      <DialogContent
        v-if="compare.folders"
        class="fixed inset-6 z-(--layer-dialog) flex flex-col overflow-hidden rounded-lg border border-line bg-surface shadow-overlay outline-none"
        @open-auto-focus="onOpenAutoFocus"
        @close-auto-focus="(event: Event) => event.preventDefault()"
      >
        <header class="flex shrink-0 flex-col gap-3 border-b border-line px-3 py-2">
          <div class="flex items-start gap-2">
            <div class="min-w-0 flex-1">
              <DialogTitle class="text-md font-semibold text-fg">
                Compare Folders
              </DialogTitle>
              <DialogDescription
                as="div"
                class="mt-1 flex flex-col text-sm"
              >
                <p class="flex gap-2">
                  <span class="w-10 shrink-0 text-fg-muted">Left</span>
                  <span
                    class="min-w-0 truncate text-fg"
                    :title="compare.folders.left"
                  >{{ compare.folders.left }}</span>
                </p>
                <p class="flex gap-2">
                  <span class="w-10 shrink-0 text-fg-muted">Right</span>
                  <span
                    class="min-w-0 truncate text-fg"
                    :title="compare.folders.right"
                  >{{ compare.folders.right }}</span>
                </p>
              </DialogDescription>
            </div>
            <button
              type="button"
              :class="button"
              :disabled="compare.comparing || compare.syncing"
              @click="compare.compare()"
            >
              Compare Again
            </button>
            <button
              type="button"
              :class="button"
              @click="compare.close()"
            >
              Close
            </button>
          </div>
          <div class="flex items-center gap-4">
            <RadioGroupRoot
              :model-value="compare.direction"
              class="flex shrink-0 gap-0.5 rounded-md border border-line p-0.5"
              aria-label="Sync direction"
              orientation="horizontal"
              @update:model-value="(value: unknown) => compare.setDirection(value as SyncDirection)"
            >
              <RadioGroupItem
                value="to-right"
                :class="segment"
              >
                Left → Right
              </RadioGroupItem>
              <RadioGroupItem
                value="to-left"
                :class="segment"
              >
                Right → Left
              </RadioGroupItem>
            </RadioGroupRoot>
            <label
              class="flex shrink-0 items-center gap-2 text-sm text-fg"
              :title="`Items only on the ${target} go to the Trash, so it matches the other side`"
            >
              <input
                type="checkbox"
                class="accent-accent"
                :checked="compare.mirror"
                @change="compare.setMirror(isChecked($event))"
              >
              Mirror
            </label>
            <p
              class="min-w-0 flex-1 truncate text-sm text-fg-muted"
              role="status"
            >
              {{ compare.summary }}
            </p>
            <button
              type="button"
              :class="primary"
              :disabled="!compare.canSync"
              @click="compare.sync()"
            >
              {{ compare.syncing ? 'Syncing…' : 'Sync' }}
            </button>
          </div>
        </header>

        <div class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line px-3 py-2">
          <input
            ref="filterField"
            v-model="compare.query"
            type="search"
            placeholder="Filter by path"
            aria-label="Filter by path"
            spellcheck="false"
            class="h-7 w-56 rounded-sm border border-line bg-bg px-2 text-sm text-fg outline-none placeholder:text-fg-faint focus:border-accent"
          >
          <div
            role="group"
            aria-label="Show only these statuses"
            class="flex flex-wrap gap-1"
          >
            <button
              v-for="status in STATUS_ORDER"
              :key="status"
              type="button"
              :class="chip"
              :aria-pressed="compare.statuses.has(status)"
              @click="compare.toggleStatus(status)"
            >
              {{ STATUS_LABELS[status] }}
              <span class="tabular-nums">{{ compare.counts[status].toLocaleString() }}</span>
            </button>
          </div>
          <span
            class="text-sm text-fg-muted tabular-nums"
            role="status"
          >
            {{ compare.comparing ? 'Comparing…' : `${identical.toLocaleString()} identical` }}
          </span>
          <label
            class="ml-auto flex items-center gap-2 text-sm text-fg"
            title="Reads files of the same size and time to check they hold the same bytes. Slower on big folders."
          >
            <input
              type="checkbox"
              class="accent-accent"
              :checked="compare.compareContents"
              @change="compare.setCompareContents(isChecked($event))"
            >
            Compare contents
          </label>
          <label class="flex items-center gap-2 text-sm text-fg">
            <input
              type="checkbox"
              class="accent-accent"
              :checked="compare.includeHidden"
              @change="compare.setIncludeHidden(isChecked($event))"
            >
            Include hidden items
          </label>
        </div>

        <p
          v-if="compare.comparison?.truncated"
          class="shrink-0 border-b border-line px-3 py-1 text-sm text-warning"
        >
          The comparison stopped early: there were too many differences to list them all. Sync these, then compare
          again for the rest.
        </p>

        <div class="min-h-0 flex-1 overflow-auto">
          <p
            v-if="compare.problem"
            class="p-3 text-sm text-danger"
            role="alert"
          >
            Couldn’t compare the folders: {{ compare.problem }}
          </p>
          <p
            v-else-if="compare.comparison === null"
            class="p-3 text-sm text-fg-muted"
          >
            Comparing the folders…
          </p>
          <p
            v-else-if="compare.rows.length === 0"
            class="p-3 text-sm text-fg-muted"
          >
            The folders match: {{ identical === 1 ? '1 item is' : `${identical.toLocaleString()} items are` }} the same
            on both sides.
          </p>
          <p
            v-else-if="compare.shown.length === 0"
            class="p-3 text-sm text-fg-muted"
          >
            No differences match the filter.
          </p>
          <table
            v-else
            class="w-full table-fixed border-collapse text-sm"
          >
            <colgroup>
              <col class="w-9">
              <col>
              <col class="w-26">
              <col class="w-18">
              <col class="w-20">
              <col class="w-40">
              <col class="w-20">
              <col class="w-40">
            </colgroup>
            <thead class="text-left text-xs text-fg-muted">
              <tr class="h-7">
                <th :class="[head, 'px-3']">
                  <input
                    type="checkbox"
                    class="accent-accent"
                    aria-label="Include every row shown"
                    :checked="allShown"
                    :indeterminate="someShown"
                    :disabled="takingPart.length === 0"
                    @change="compare.includeShown(isChecked($event))"
                  >
                </th>
                <th :class="[head, cell]">
                  Path
                </th>
                <th :class="[head, cell]">
                  Status
                </th>
                <th :class="[head, cell]">
                  Action
                </th>
                <th :class="[head, cell, 'text-right']">
                  Left size
                </th>
                <th :class="[head, cell]">
                  Left changed
                </th>
                <th :class="[head, cell, 'text-right']">
                  Right size
                </th>
                <th :class="[head, cell]">
                  Right changed
                </th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="row in listed"
                :key="rowKey(row)"
                class="h-7 border-t border-line hover:bg-elevated"
                :class="compare.included(row) ? 'text-fg' : 'text-fg-muted'"
              >
                <td class="px-3">
                  <input
                    type="checkbox"
                    class="accent-accent"
                    :aria-label="`Include ${row.relativePath}`"
                    :checked="compare.included(row)"
                    :disabled="compare.actionOf(row) === null"
                    @change="compare.include(row, isChecked($event))"
                  >
                </td>
                <td
                  :class="cell"
                  :title="row.relativePath"
                >
                  {{ row.relativePath }}
                </td>
                <td :class="cell">
                  {{ STATUS_LABELS[row.status] }}
                </td>
                <td :class="cell">
                  {{ actionText(row) }}
                </td>
                <td :class="[cell, 'text-right tabular-nums']">
                  {{ sizeOf(row.left) }}
                </td>
                <td :class="[cell, 'tabular-nums']">
                  {{ dateOf(row.left) }}
                </td>
                <td :class="[cell, 'text-right tabular-nums']">
                  {{ sizeOf(row.right) }}
                </td>
                <td :class="[cell, 'tabular-nums']">
                  {{ dateOf(row.right) }}
                </td>
              </tr>
            </tbody>
          </table>
          <p
            v-if="unlisted > 0"
            class="px-3 py-2 text-sm text-fg-muted"
          >
            and {{ unlisted.toLocaleString() }} more
          </p>
        </div>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
