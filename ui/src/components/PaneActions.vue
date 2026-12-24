<script setup vapor lang="ts">
import { computed } from 'vue';
import { ChevronDown, ChevronRight, Link2, Link2Off, Menu } from 'lucide';
import {
  DropdownMenuContent,
  DropdownMenuCheckboxItem,
  DropdownMenuItem,
  DropdownMenuItemIndicator,
  DropdownMenuPortal,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from 'reka-ui/vapor';
import { paneKeymap } from '@/commands/pane';
import { ICONS } from '@/model/icons';
import { keysFor } from '@/model/keymap';
import { SORT_LABELS } from '@/model/sorting';
import { useLibrary } from '@/stores/library';
import { usePane, type ViewMode } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import IconButton from './IconButton.vue';
import LucideIcon from './LucideIcon.vue';
import SortMenu from './SortMenu.vue';

defineProps<{ compact: boolean }>();

const workspace = useWorkspace();
const linkIcon = computed(() => workspace.waitingForMatch ? Link2Off : Link2);
const linkLabel = computed(() => workspace.waitingForMatch ? 'Browse in step (waiting for a match)' : 'Browse in step');
const linkTone = computed(() => workspace.waitingForMatch ? 'text-tag-yellow' : workspace.browsingInStep ? 'text-accent' : undefined);
const library = useLibrary();
const pane = computed(() => usePane(workspace.activePane));
const currentSort = computed(() => SORT_LABELS[pane.value.sortKey]);
const favorite = computed(() => library.favoriteAt(pane.value.location, workspace.home) !== null);
const favoriteLabel = computed(() => favorite.value ? 'Remove from Favorites' : 'Add to Favorites');

// Use the same view choices, shortcuts and actions in both layouts.
const views = [
  { id: 'list', label: 'List', title: 'Show as a list', icon: ICONS.list },
  { id: 'columns', label: 'Columns', title: 'Show as columns', icon: ICONS['columns-3'] },
  { id: 'grid', label: 'Grid', title: 'Show as a grid', icon: ICONS['layout-grid'] },
] as const;
const viewKeys = (id: ViewMode) => keysFor(paneKeymap, `view.${id}`);

function focusPane(): void {
  workspace.focusPane(workspace.activePane);
}

function toggleFavorite(): void {
  if (pane.value.location) {
    void library.toggleFavorite(pane.value.location, workspace.home);
  }
}

function onCloseAutoFocus(event: Event): void {
  event.preventDefault();
  focusPane();
}

const content = 'z-(--layer-popover) min-w-52 rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none';
const item = 'flex h-7 items-center gap-2 rounded-sm px-2 outline-none data-highlighted:bg-selection data-[state=open]:bg-selection';
</script>

<template>
  <template v-if="!compact">
    <div class="mr-2 flex shrink-0 items-center gap-0.5">
      <IconButton
        v-for="view in views"
        :key="view.id"
        :icon="view.icon"
        :label="view.title"
        :keys="viewKeys(view.id)"
        :pressed="pane.view === view.id"
        @press="pane.setView(view.id); focusPane()"
      />
    </div>
    <IconButton
      :icon="linkIcon"
      :label="linkLabel"
      :pressed="workspace.browsingInStep"
      :tone="linkTone"
      :disabled="!workspace.browsingInStep && !workspace.canLink"
      @press="workspace.toggleBrowsing(); focusPane()"
    />
    <IconButton
      :icon="ICONS.star"
      :label="favoriteLabel"
      :filled="favorite"
      :tone="favorite ? 'text-tag-yellow' : undefined"
      @press="toggleFavorite(); focusPane()"
    />
  </template>
  <DropdownMenuRoot>
    <DropdownMenuTrigger
      class="flex h-7 shrink-0 items-center justify-center rounded-sm text-sm text-fg-muted outline-none hover:bg-elevated hover:text-fg focus-visible:outline-1 focus-visible:outline-accent data-[state=open]:bg-elevated data-[state=open]:text-fg"
      :class="compact ? 'mr-0.75 gap-0.5 px-1.5' : 'gap-1.5 px-2'"
      :aria-label="compact ? 'Folder actions' : `Sort by ${currentSort}`"
      :title="compact ? workspace.browsingInStep ? linkLabel : 'Folder actions' : 'Sorting and hidden files'"
    >
      <LucideIcon
        v-if="compact && workspace.browsingInStep"
        :icon="linkIcon"
        :class="linkTone"
      />
      <LucideIcon
        v-else
        :icon="compact ? Menu : ICONS['arrow-up-down']"
      />
      <LucideIcon
        v-if="compact"
        :icon="ChevronDown"
        class="size-[13px]! stroke-2"
      />
      <span v-else>{{ currentSort }}</span>
    </DropdownMenuTrigger>
    <DropdownMenuPortal>
      <DropdownMenuContent
        :align="compact ? 'end' : 'start'"
        :side-offset="6"
        :class="content"
        @close-auto-focus="onCloseAutoFocus"
      >
        <SortMenu v-if="!compact" />
        <template v-else>
          <DropdownMenuRadioGroup
            :model-value="pane.view"
            @update:model-value="(view: unknown) => pane.setView(view as ViewMode)"
          >
            <DropdownMenuRadioItem
              v-for="view in views"
              :key="view.id"
              :value="view.id"
              :aria-label="view.label"
              :class="item"
            >
              <LucideIcon
                :icon="view.icon"
                :class="{ 'text-accent': pane.view === view.id }"
              />
              <span>{{ view.label }}</span>
              <span class="flex-1 text-accent">
                <DropdownMenuItemIndicator>✓</DropdownMenuItemIndicator>
              </span>
              <kbd class="font-sans text-xs text-fg-muted">{{ viewKeys(view.id)[0] }}</kbd>
            </DropdownMenuRadioItem>
          </DropdownMenuRadioGroup>
          <DropdownMenuSeparator class="my-1 h-px bg-line" />
          <DropdownMenuSub>
            <DropdownMenuSubTrigger :class="item">
              <LucideIcon :icon="ICONS['arrow-up-down']" />
              <span class="flex-1">Sort by</span>
              <span class="text-fg-muted">{{ currentSort }}</span>
              <LucideIcon :icon="ChevronRight" />
            </DropdownMenuSubTrigger>
            <DropdownMenuPortal>
              <DropdownMenuSubContent :class="content">
                <SortMenu />
              </DropdownMenuSubContent>
            </DropdownMenuPortal>
          </DropdownMenuSub>
          <DropdownMenuSeparator class="my-1 h-px bg-line" />
          <DropdownMenuCheckboxItem
            :model-value="workspace.browsingInStep"
            :disabled="!workspace.browsingInStep && !workspace.canLink"
            :class="[item, 'data-disabled:text-fg-faint']"
            @update:model-value="workspace.toggleBrowsing()"
          >
            <LucideIcon
              :icon="linkIcon"
              :class="linkTone"
            />
            <span class="flex-1">{{ linkLabel }}</span>
            <DropdownMenuItemIndicator class="text-accent">
              ✓
            </DropdownMenuItemIndicator>
          </DropdownMenuCheckboxItem>
          <DropdownMenuItem
            :class="item"
            @select="toggleFavorite"
          >
            <LucideIcon
              :icon="ICONS.star"
              :filled="favorite"
              :class="{ 'text-tag-yellow': favorite }"
            />
            {{ favoriteLabel }}
          </DropdownMenuItem>
        </template>
      </DropdownMenuContent>
    </DropdownMenuPortal>
  </DropdownMenuRoot>
</template>
