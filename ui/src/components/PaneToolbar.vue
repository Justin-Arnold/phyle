<script setup vapor lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from 'vue';
import { paneKeymap } from '@/commands/pane';
import { markInput, markPainted } from '@/diagnostics/latency';
import { formatName } from '@/model/format';
import { ICONS } from '@/model/icons';
import { keysFor } from '@/model/keymap';
import { nameOf } from '@/model/paths';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import BarDivider from './BarDivider.vue';
import IconButton from './IconButton.vue';
import LucideIcon from './LucideIcon.vue';
import PaneActions from './PaneActions.vue';

// The title bar's controls, which all act on the active pane: back and
// forward, the folder's name, the view, the favourite star, sorting and the
// filter. Activating the other pane moves them to it.
const workspace = useWorkspace();
const pane = computed(() => usePane(workspace.activePane));
const filter = useTemplateRef<HTMLInputElement>('filter');

const name = computed(() => (pane.value.location ? nameOf(pane.value.location) || pane.value.location : ''));
const keys = (id: string) => keysFor(paneKeymap, id);

/** Runs an action on the active pane, then hands the keyboard back to it. */
function act(action: () => unknown): void {
  void action();
  workspace.focusPane(workspace.activePane);
}

// The sidebar and window buttons can change width without a window resize.
// Observe the space left for the pane, independent of which controls it shows.
const toolbar = useTemplateRef<HTMLElement>('toolbar');
const FULL_TOOLBAR_WIDTH = 606;
const width = ref(FULL_TOOLBAR_WIDTH);
const compact = computed(() => width.value < FULL_TOOLBAR_WIDTH);
// Desktop scaling can leave less than the compact controls' combined minimum.
// Drop the gaps before shortening the folder name and keep Search usable.
const tight = computed(() => width.value < 290);
let resize: ResizeObserver | null = null;
onMounted(() => {
  const bar = toolbar.value;
  if (!bar) {
    return;
  }
  const measure = () => {
    width.value = bar.clientWidth;
  };
  measure();
  resize = new ResizeObserver(measure);
  resize.observe(bar);
});
onBeforeUnmount(() => resize?.disconnect());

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
    ref="toolbar"
    class="flex min-w-0 flex-1 items-center self-stretch"
    :class="{ 'gap-1': !tight }"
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
      class="shrink truncate pl-1.5 text-md font-semibold text-fg"
      :class="tight ? 'min-w-0' : 'min-w-14'"
      data-window-drag
    >{{ formatName(name) }}</span>
    <!-- The space between the pane's two sides moves the window, as the bar's own space does. -->
    <span
      class="flex-1 self-stretch"
      :class="tight ? 'min-w-1' : 'min-w-4'"
      data-window-drag
      data-bar-space
    />
    <PaneActions :compact="compact" />
    <BarDivider v-if="!compact" />
    <label
      class="flex h-7 min-w-24 shrink items-center gap-2 rounded-sm bg-bg px-2 text-fg-faint focus-within:outline-1 focus-within:outline-accent"
      :class="tight ? 'w-24' : compact ? 'w-36' : 'w-52'"
    >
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
