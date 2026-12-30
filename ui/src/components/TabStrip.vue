<script setup vapor lang="ts">
import { computed, ref } from 'vue';
import {
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuPortal,
  ContextMenuRoot,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from 'reka-ui/vapor';
import { holdTextSelection } from '@/interaction/drag';
import { tabDrop, tabDropAt } from '@/interaction/tabDrag';
import { passedDragThreshold } from '@/model/drop';
import { formatName, formatPath } from '@/model/format';
import { ICONS } from '@/model/icons';
import { tagFill } from '@/model/tags';
import { useLibrary } from '@/stores/library';
import { usePane, type PaneId } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import LucideIcon from './LucideIcon.vue';

const props = defineProps<{ paneId: PaneId }>();

const pane = usePane(props.paneId);
const workspace = useWorkspace();
const library = useLibrary();
const otherId = computed<PaneId>(() => (props.paneId === 'left' ? 'right' : 'left'));

/** The tab the menu was opened on, or null for the strip's empty space. */
const menuTab = ref<string | null>(null);

interface Press {
  readonly id: string;
  readonly x: number;
  readonly y: number;
  readonly pointerId: number;
  readonly button: number;
  dragging: boolean;
}
let press: Press | null = null;

function focusHere(): void {
  workspace.focusPane(props.paneId);
}

function onPointerDown(event: PointerEvent, id: string): void {
  if (event.button === 2) {
    menuTab.value = id;
    return;
  }
  press = { id, x: event.clientX, y: event.clientY, pointerId: event.pointerId, button: event.button, dragging: false };
  holdTextSelection();
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}

function onPointerMove(event: PointerEvent): void {
  if (!press || event.pointerId !== press.pointerId || press.button !== 0) {
    return;
  }
  if (!press.dragging && !passedDragThreshold(press.x, press.y, event.clientX, event.clientY)) {
    return;
  }
  press.dragging = true;
  const drop = tabDropAt(event.clientX, event.clientY);
  // A pane keeps its last tab, so its only tab can't be dragged out.
  const leaving = drop !== null && drop.pane !== props.paneId;
  tabDrop.value = leaving && pane.tabList.length === 1 ? null : drop;
}

/** Moves a dragged tab within this strip, or into the other pane's. */
function dropTab(id: string): void {
  const drop = tabDrop.value;
  tabDrop.value = null;
  if (!drop) {
    return;
  }
  if (drop.pane === props.paneId) {
    const from = pane.tabList.findIndex((tab) => tab.id === id);
    pane.reorder(id, drop.index > from ? drop.index - 1 : drop.index);
    return;
  }
  const seed = pane.seedOf(id);
  // The other pane may be full, and then the tab stays where it is.
  if (seed && usePane(drop.pane).newTab(seed, { at: drop.index }) !== null) {
    pane.closeTab(id);
    workspace.focusPane(drop.pane);
  }
}

function onPointerUp(event: PointerEvent): void {
  if (!press || event.pointerId !== press.pointerId) {
    return;
  }
  const { id, dragging, button } = press;
  press = null;
  if (dragging) {
    dropTab(id);
  } else if (button === 1) {
    pane.closeTab(id);
  } else if (button === 0) {
    pane.showTab(id);
    focusHere();
  }
}

/** The pane that gets focus once the menu has closed, if not this one. */
let focusAfterMenu: PaneId | null = null;

// The menu holds focus while it's open, so focus moves only once it has closed.
function onCloseAutoFocus(event: Event): void {
  event.preventDefault();
  const target = focusAfterMenu ?? props.paneId;
  focusAfterMenu = null;
  requestAnimationFrame(() => workspace.focusPane(target));
}

function onPointerCancel(): void {
  press = null;
  tabDrop.value = null;
}

function newTab(): void {
  pane.newTab();
  focusHere();
}

function closeTab(id: string): void {
  pane.closeTab(id);
  focusHere();
}

function copyPath(id: string): void {
  const path = pane.seedOf(id)?.path;
  if (path) {
    void navigator.clipboard?.writeText(path).catch(() => {});
  }
}

function duplicate(id: string): void {
  const seed = pane.seedOf(id);
  if (seed) {
    pane.newTab(seed);
  }
}

function sendToOtherPane(id: string, move: boolean): void {
  const seed = pane.seedOf(id);
  if (!seed) {
    return;
  }
  if (usePane(otherId.value).newTab(seed) === null) {
    return;
  }
  if (move) {
    pane.closeTab(id);
  }
  focusAfterMenu = otherId.value;
}

const dropIndex = computed(() => (tabDrop.value?.pane === props.paneId ? tabDrop.value.index : -1));

const item = 'flex h-7 items-center rounded-sm px-2 outline-none data-highlighted:bg-selection data-disabled:text-fg-faint';
</script>

<template>
  <ContextMenuRoot @update:open="(open: boolean) => !open && (menuTab = null)">
    <!-- A wrapping element rather than as-child, which Vapor's interop handles poorly. -->
    <ContextMenuTrigger
      as="div"
      class="shrink-0"
    >
      <div
        role="tablist"
        :aria-label="paneId === 'left' ? 'Left pane tabs' : 'Right pane tabs'"
        :data-tab-strip="paneId"
        class="flex h-10 shrink-0 items-center gap-1 overflow-x-auto px-2 pt-1"
        @dblclick.self="newTab"
        @pointerdown.self="(event: PointerEvent) => event.button === 2 && (menuTab = null)"
      >
        <div
          v-for="(tab, index) in pane.tabList"
          :key="tab.id"
          role="tab"
          :aria-selected="tab.active"
          :data-tab-index="index"
          :title="formatPath(tab.location)"
          class="group flex h-7 max-w-48 min-w-24 shrink-0 cursor-default items-center gap-1.5 rounded-md pr-1 pl-2.5 text-sm select-none"
          :class="[
            tab.active ? 'bg-elevated text-fg' : 'text-fg-muted hover:bg-bg-subtle hover:text-fg',
            dropIndex === index ? 'border-l-2 border-l-accent' : '',
          ]"
          @pointerdown="onPointerDown($event, tab.id)"
          @pointermove="onPointerMove"
          @pointerup="onPointerUp"
          @pointercancel="onPointerCancel"
        >
          <span
            v-if="tagFill(library.tagOf(tab.location))"
            class="size-1.5 shrink-0 rounded-full"
            :class="tagFill(library.tagOf(tab.location))"
            aria-hidden="true"
          />
          <span
            v-if="tab.loading"
            class="size-1.5 shrink-0 rounded-full bg-accent"
            aria-hidden="true"
          />
          <span class="min-w-0 flex-1 truncate">{{ formatName(tab.title) }}</span>
          <button
            v-if="pane.tabList.length > 1"
            type="button"
            tabindex="-1"
            :aria-label="`Close ${tab.title}`"
            class="grid size-5 shrink-0 place-items-center rounded-sm text-fg-faint hover:bg-line hover:text-fg"
            :class="tab.active ? '' : 'opacity-0 group-hover:opacity-100'"
            @pointerdown.stop
            @click.stop="closeTab(tab.id)"
          >
            <LucideIcon :icon="ICONS.x" />
          </button>
        </div>
        <div
          v-if="dropIndex === pane.tabList.length"
          class="h-5 w-0.5 shrink-0 bg-accent"
          aria-hidden="true"
        />
        <button
          v-if="pane.canAddTab"
          type="button"
          tabindex="-1"
          aria-label="New tab"
          title="New tab (Ctrl+T)"
          class="grid size-7 shrink-0 place-items-center rounded-md text-fg-faint hover:bg-bg-subtle hover:text-fg"
          @click="newTab"
        >
          <LucideIcon :icon="ICONS.plus" />
        </button>
      </div>
    </ContextMenuTrigger>
    <ContextMenuPortal>
      <ContextMenuContent
        class="z-(--layer-popover) min-w-48 rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none"
        @close-auto-focus="onCloseAutoFocus"
      >
        <ContextMenuItem
          :class="item"
          @select="newTab"
        >
          New Tab
        </ContextMenuItem>
        <template v-if="menuTab">
          <ContextMenuItem
            :class="item"
            @select="copyPath(menuTab)"
          >
            Copy Path
          </ContextMenuItem>
          <ContextMenuItem
            :class="item"
            @select="duplicate(menuTab)"
          >
            Duplicate Tab
          </ContextMenuItem>
          <ContextMenuItem
            :class="item"
            @select="sendToOtherPane(menuTab, false)"
          >
            Open in Other Pane
          </ContextMenuItem>
          <ContextMenuItem
            :class="item"
            :disabled="pane.tabList.length === 1"
            @select="sendToOtherPane(menuTab, true)"
          >
            Move to Other Pane
          </ContextMenuItem>
          <ContextMenuSeparator class="my-1 h-px bg-line" />
          <ContextMenuItem
            :class="item"
            :disabled="pane.tabList.length === 1"
            @select="closeTab(menuTab)"
          >
            Close Tab
          </ContextMenuItem>
          <ContextMenuItem
            :class="item"
            :disabled="pane.tabList.length === 1"
            @select="pane.closeOthers(menuTab)"
          >
            Close Other Tabs
          </ContextMenuItem>
        </template>
      </ContextMenuContent>
    </ContextMenuPortal>
  </ContextMenuRoot>
</template>
