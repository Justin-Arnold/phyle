<script setup vapor lang="ts">
import { computed } from 'vue';
import {
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItemIndicator,
  DropdownMenuLabel,
  DropdownMenuPortal,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from 'reka-ui/vapor';
import { ICONS } from '@/model/icons';
import type { SortKey } from '@/model/sorting';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import LucideIcon from './LucideIcon.vue';

// The toolbar's sort menu, for the active pane: what to sort by, which way,
// and whether hidden files show. Its button names the current sort.
const workspace = useWorkspace();
const pane = computed(() => usePane(workspace.activePane));

const SORTS: { id: SortKey; label: string }[] = [
  { id: 'name', label: 'Name' },
  { id: 'extension', label: 'Extension' },
  { id: 'size', label: 'Size' },
  { id: 'modified', label: 'Modified' },
  { id: 'none', label: 'Unsorted' },
];

const current = computed(() => SORTS.find((sort) => sort.id === pane.value.sortKey)?.label ?? 'Sort');

// The menu hands focus back to the pane, not to its button.
function onCloseAutoFocus(event: Event): void {
  event.preventDefault();
  workspace.focusPane(workspace.activePane);
}

const item =
  'flex h-7 items-center gap-2 rounded-sm px-2 outline-none data-highlighted:bg-selection data-disabled:text-fg-faint';
</script>

<template>
  <DropdownMenuRoot>
    <DropdownMenuTrigger
      class="flex h-7 shrink-0 items-center gap-1.5 rounded-sm px-2 text-sm text-fg-muted outline-none hover:bg-elevated hover:text-fg focus-visible:outline-1 focus-visible:outline-accent data-[state=open]:bg-elevated data-[state=open]:text-fg"
      :aria-label="`Sort by ${current}`"
      title="Sorting and hidden files"
    >
      <LucideIcon :icon="ICONS['arrow-up-down']" />
      {{ current }}
    </DropdownMenuTrigger>
    <DropdownMenuPortal>
      <DropdownMenuContent
        align="start"
        :side-offset="6"
        class="z-(--layer-popover) min-w-52 rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none"
        @close-auto-focus="onCloseAutoFocus"
      >
        <DropdownMenuLabel class="px-2 py-1 text-xs font-medium text-fg-faint">
          Sort by
        </DropdownMenuLabel>
        <DropdownMenuRadioGroup
          :model-value="pane.sortKey"
          @update:model-value="(key: unknown) => pane.setSort(key as SortKey, pane.sortDirection)"
        >
          <DropdownMenuRadioItem
            v-for="sort in SORTS"
            :key="sort.id"
            :value="sort.id"
            :class="item"
          >
            <span class="w-3 text-accent">
              <DropdownMenuItemIndicator>•</DropdownMenuItemIndicator>
            </span>
            {{ sort.label }}
          </DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
        <DropdownMenuCheckboxItem
          :model-value="pane.sortDirection === 'desc'"
          :class="item"
          @update:model-value="(down: boolean) => pane.setSort(pane.sortKey, down ? 'desc' : 'asc')"
        >
          <span class="w-3 text-accent">
            <DropdownMenuItemIndicator>✓</DropdownMenuItemIndicator>
          </span>
          Reverse order
        </DropdownMenuCheckboxItem>
        <DropdownMenuSeparator class="my-1 h-px bg-line" />
        <DropdownMenuCheckboxItem
          :model-value="pane.showHidden"
          :class="item"
          @update:model-value="() => workspace.toggleHidden()"
        >
          <span class="w-3 text-accent">
            <DropdownMenuItemIndicator>✓</DropdownMenuItemIndicator>
          </span>
          <span class="flex-1">Hidden files</span>
          <kbd class="font-sans text-xs text-fg-faint">Ctrl+.</kbd>
        </DropdownMenuCheckboxItem>
      </DropdownMenuContent>
    </DropdownMenuPortal>
  </DropdownMenuRoot>
</template>
