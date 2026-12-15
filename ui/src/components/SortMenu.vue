<script setup vapor lang="ts">
import { computed } from 'vue';
import {
  DropdownMenuCheckboxItem,
  DropdownMenuItemIndicator,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
} from 'reka-ui/vapor';
import { SORT_LABELS, type SortKey } from '@/model/sorting';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';

// Shared by the full toolbar dropdown and the compact Sort by submenu.
const workspace = useWorkspace();
const pane = computed(() => usePane(workspace.activePane));

const item =
  'flex h-7 items-center gap-2 rounded-sm px-2 outline-none data-highlighted:bg-selection data-disabled:text-fg-faint';
</script>

<template>
  <DropdownMenuLabel class="px-2 py-1 text-xs font-medium text-fg-faint">
    Sort by
  </DropdownMenuLabel>
  <DropdownMenuRadioGroup
    :model-value="pane.sortKey"
    @update:model-value="(key: unknown) => pane.setSort(key as SortKey, pane.sortDirection)"
  >
    <DropdownMenuRadioItem
      v-for="(label, key) in SORT_LABELS"
      :key="key"
      :value="key"
      :class="item"
    >
      <span class="w-3 text-accent">
        <DropdownMenuItemIndicator>•</DropdownMenuItemIndicator>
      </span>
      {{ label }}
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
</template>
