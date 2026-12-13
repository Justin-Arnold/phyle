<script setup vapor lang="ts">
import { computed, useTemplateRef, watch } from 'vue';
import { paneKeymap } from '@/commands/pane';
import { markInput, markPainted } from '@/diagnostics/latency';
import { ICONS } from '@/model/icons';
import { keysFor } from '@/model/keymap';
import { nameOf } from '@/model/paths';
import { useLibrary } from '@/stores/library';
import { usePane, type ViewMode } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import BarDivider from './BarDivider.vue';
import IconButton from './IconButton.vue';
import LucideIcon from './LucideIcon.vue';
import SortMenu from './SortMenu.vue';

// The title bar's controls, which all act on the active pane: back and
// forward, the folder's name, the view, the favourite star, sorting and the
// filter. Activating the other pane moves them to it.
const workspace = useWorkspace();
const library = useLibrary();
const pane = computed(() => usePane(workspace.activePane));
const filter = useTemplateRef<HTMLInputElement>('filter');

const name = computed(() => (pane.value.location ? nameOf(pane.value.location) || pane.value.location : ''));
const favorite = computed(() => (pane.value.location ? library.favoriteAt(pane.value.location, workspace.home) : null));
const keys = (id: string) => keysFor(paneKeymap, id);

/** Runs an action on the active pane, then hands the keyboard back to it. */
function act(action: () => unknown): void {
  void action();
  workspace.focusPane(workspace.activePane);
}

function setView(view: ViewMode): void {
  act(() => pane.value.setView(view));
}

function toggleFavorite(): void {
  const location = pane.value.location;
  if (location) {
    act(() => library.toggleFavorite(location, workspace.home));
  }
}

// The filter waits for an input method to finish composing a character.
function onFilterInput(event: Event): void {
  if (!(event instanceof InputEvent) || !event.isComposing) {
    markInput('filter', event);
    pane.value.setQuery((event.target as HTMLInputElement).value);
    void markPainted('filter');
  }
}

function onFilterKeydown(event: KeyboardEvent): void {
  if (event.isComposing) {
    return;
  }
  if (event.key === 'Escape' && pane.value.query) {
    event.preventDefault();
    pane.value.setQuery('');
    return;
  }
  if (event.key === 'Escape' || event.key === 'Enter' || event.key === 'ArrowDown') {
    event.preventDefault();
    workspace.focusPane(workspace.activePane);
  }
}

// Ctrl+F in a pane asks for the filter.
watch(
  () => workspace.filterRequest,
  () => {
    filter.value?.focus();
    filter.value?.select();
  },
);
</script>

<template>
  <div
    class="flex min-w-0 flex-1 items-center gap-1 self-stretch"
    role="toolbar"
    :aria-label="workspace.activePane === 'left' ? 'Controls for the left pane' : 'Controls for the right pane'"
  >
    <IconButton
      :icon="ICONS['chevron-left']"
      label="Back"
      :keys="keys('history.back')"
      :disabled="!pane.canGoBack"
      @press="act(() => pane.goBack())"
    />
    <IconButton
      :icon="ICONS['chevron-right']"
      label="Forward"
      :keys="keys('history.forward')"
      :disabled="!pane.canGoForward"
      @press="act(() => pane.goForward())"
    />
    <span
      class="min-w-0 shrink truncate pl-1.5 text-md font-semibold text-fg"
      data-window-drag
    >{{ name }}</span>
    <!-- The space between the pane's two sides moves the window, as the bar's own space does. -->
    <span
      class="min-w-4 flex-1 self-stretch"
      data-window-drag
      data-bar-space
    />
    <div class="flex shrink-0 items-center gap-0.5">
      <IconButton
        :icon="ICONS.list"
        label="Show as a list"
        :keys="keys('view.list')"
        :pressed="pane.view === 'list'"
        @press="setView('list')"
      />
      <IconButton
        :icon="ICONS['columns-3']"
        label="Show as columns"
        :keys="keys('view.columns')"
        :pressed="pane.view === 'columns'"
        @press="setView('columns')"
      />
      <IconButton
        :icon="ICONS['layout-grid']"
        label="Show as a grid"
        :keys="keys('view.grid')"
        :pressed="pane.view === 'grid'"
        @press="setView('grid')"
      />
    </div>
    <div class="ml-2 flex shrink-0 items-center gap-1">
      <IconButton
        :icon="ICONS.star"
        :label="favorite ? 'Remove from Favorites' : 'Add to Favorites'"
        :filled="favorite !== null"
        :tone="favorite ? 'text-tag-yellow' : undefined"
        @press="toggleFavorite()"
      />
      <SortMenu />
    </div>
    <BarDivider />
    <!-- Search narrows the open folder as you type; Ctrl+P and Ctrl+Shift+F search inside its folders. -->
    <label class="flex h-7 w-52 min-w-24 shrink items-center gap-2 rounded-sm bg-bg px-2 text-fg-faint focus-within:outline-1 focus-within:outline-accent">
      <LucideIcon :icon="ICONS.search" />
      <input
        ref="filter"
        type="search"
        placeholder="Search"
        aria-label="Search this folder"
        :value="pane.query"
        class="h-full min-w-0 flex-1 bg-transparent text-sm text-fg outline-none placeholder:text-fg-faint"
        @input="onFilterInput"
        @compositionend="pane.setQuery(($event.target as HTMLInputElement).value)"
        @keydown="onFilterKeydown"
      >
    </label>
  </div>
</template>
