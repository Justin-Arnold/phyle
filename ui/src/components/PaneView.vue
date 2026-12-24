<script setup vapor lang="ts">
import { computed, ref } from 'vue';
import { formatSize } from '@/model/format';
import { isHistoryButton } from '@/interaction/history';
import { usePane, type PaneId } from '@/stores/pane';
import { useLibrary } from '@/stores/library';
import { useWorkspace } from '@/stores/workspace';
import FileList from './FileList.vue';
import PathBar from './PathBar.vue';
import TabStrip from './TabStrip.vue';

const props = defineProps<{ paneId: PaneId }>();

const pane = usePane(props.paneId);
const workspace = useWorkspace();
const library = useLibrary();
/** Counts up each time Ctrl+L asks the path bar to become a field. */
const editRequest = ref(0);

const isActive = computed(() => workspace.activePane === props.paneId);

const itemCount = (count: number) => (count === 1 ? '1 item' : `${count.toLocaleString()} items`);

/** The item count and the files' total size, and with a selection, how many and how big. */
const status = computed(() => {
  const items = itemCount(pane.visible.length);
  const picked = pane.selection.picked;
  let total = 0;
  let selected = 0;
  for (const entry of pane.visible) {
    if (entry.kind !== 'directory') {
      const size = entry.size ?? 0;
      total += size;
      if (picked.has(entry.path)) {
        selected += size;
      }
    }
  }
  if (picked.size === 0) {
    return total > 0 ? `${items}, ${formatSize(total)}` : items;
  }
  const size = selected > 0 ? `, ${formatSize(selected)} of ${formatSize(total)}` : '';
  return `${picked.size.toLocaleString()} of ${items} selected${size}`;
});

/** While a folder is still arriving, how much of it has come. */
const loadingText = computed(() => (pane.streaming ? `Loading… ${itemCount(pane.visible.length)}` : 'Loading…'));

function onPointerDown(event: PointerEvent): void {
  if (isHistoryButton(event)) {
    // Leave the usual mousedown in place but keep focus off the list.
    event.stopPropagation();
    return;
  }
  workspace.activate(props.paneId);
}

// Wry sends mousedown and mouseup for side buttons, without pointerdown.
// A GTK double or triple press also sends an extra down with detail > 1.
function onMouseDown(event: MouseEvent): void {
  if (!isHistoryButton(event)) {
    return;
  }
  event.preventDefault();
  event.stopPropagation();
  if ((!event.isTrusted && event.detail > 1) || document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"]')) {
    return;
  }
  void (event.button === 3 ? pane.goBack() : pane.goForward());
}

function openTyped(path: string): void {
  void pane.open(path);
  workspace.focusPane(props.paneId);
}

// When editing ends with Enter or Escape the field goes away while it has
// focus, so the list takes it back. After a click elsewhere, focus stays there.
function onEditing(on: boolean): void {
  const nothingFocused = document.activeElement === null || document.activeElement === document.body;
  if (!on && nothingFocused) {
    workspace.focusPane(props.paneId);
  }
}

</script>

<template>
  <section
    class="flex min-w-0 flex-1 flex-col"
    :aria-label="paneId === 'left' ? 'Left pane' : 'Right pane'"
    :data-history-pane="paneId"
    @pointerdown.capture="onPointerDown"
    @mousedown.capture="onMouseDown"
  >
    <!-- The active pane's accent bar: the top bar's controls act on this pane. -->
    <div
      class="h-0.5 shrink-0"
      :class="isActive ? 'bg-accent' : ''"
      data-active-bar
      aria-hidden="true"
    />
    <TabStrip :pane-id="paneId" />
    <div class="flex h-9 shrink-0 items-center px-2">
      <PathBar
        class="min-w-0 flex-1"
        :location="pane.location"
        :home="workspace.home"
        :tags="library.tags"
        :active="isActive"
        :edit-request="editRequest"
        @open="openTyped"
        @editing="onEditing"
      />
    </div>
    <FileList
      :pane-id="paneId"
      @focus-filter="workspace.requestFilter()"
      @edit-path="editRequest += 1"
    />
    <footer class="flex h-7 shrink-0 items-center px-3 text-xs text-fg-faint">
      {{ pane.loading ? loadingText : status }}
    </footer>
  </section>
</template>
