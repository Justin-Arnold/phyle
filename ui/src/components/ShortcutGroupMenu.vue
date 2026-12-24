<script setup vapor lang="ts">
import { computed } from 'vue';
import {
  ContextMenuItem,
  ContextMenuPortal,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from 'reka-ui/vapor';
import { fullLocation } from '@/model/paths';
import { DEFAULT_GROUP_ID, useLibrary } from '@/stores/library';
import { useWorkspace } from '@/stores/workspace';

const props = defineProps<{ paths: readonly string[]; moveFrom?: string }>();
const emit = defineEmits<{ pick: [id: string | null] }>();
const library = useLibrary();
const workspace = useWorkspace();
const destinations = computed(() => library.grouped
  .filter(({ group }) => group.id !== (props.moveFrom ?? DEFAULT_GROUP_ID))
  .map(({ group, favorites }) => {
    const paths = new Set(favorites.map((row) => fullLocation(row.path, workspace.home)));
    return { group, saved: props.paths.every((path) => paths.has(fullLocation(path, workspace.home))) };
  }));
const item = 'flex h-7 items-center justify-between gap-6 rounded-sm px-2 outline-none data-highlighted:bg-selection data-disabled:opacity-50';
</script>

<template>
  <ContextMenuSub>
    <ContextMenuSubTrigger :class="item">
      {{ moveFrom ? 'Move to group' : 'Add to group' }} <span aria-hidden="true">›</span>
    </ContextMenuSubTrigger>
    <ContextMenuPortal>
      <ContextMenuSubContent
        class="z-(--layer-popover) min-w-48 rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none"
      >
        <ContextMenuItem
          v-for="{ group, saved } in destinations"
          :key="group.id"
          :class="item"
          :disabled="saved"
          @select="emit('pick', group.id)"
        >
          <span class="max-w-64 truncate">{{ group.name }}</span>
          <span
            v-if="saved"
            aria-label="Already saved"
          >✓</span>
        </ContextMenuItem>
        <ContextMenuSeparator
          v-if="destinations.length"
          class="my-1 h-px bg-line"
        />
        <ContextMenuItem
          :class="item"
          @select="emit('pick', null)"
        >
          New group…
        </ContextMenuItem>
      </ContextMenuSubContent>
    </ContextMenuPortal>
  </ContextMenuSub>
</template>
