<script setup vapor lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { PanelLeft, PanelRight, SlidersHorizontal } from 'lucide';
import { FolderTree, Columns2, ListChecks } from 'lucide';
import { useCollection } from '@/stores/collection';
import { useDisk, diskBuild } from '@/stores/disk';
import {
  PopoverContent,
  PopoverPortal,
  PopoverRoot,
  PopoverTrigger,
  TooltipContent,
  TooltipPortal,
  TooltipProvider,
  TooltipRoot,
  TooltipTrigger,
} from 'reka-ui/vapor';
import { inDesktopApp, windowActions } from '@/api/window';
import { appCommandById, appKeymap } from '@/commands/app';
import { appCommandContext } from '@/commands/appContext';
import { windowDragHandlers } from '@/interaction/windowDrag';
import { ICONS } from '@/model/icons';
import { keysFor } from '@/model/keymap';
import { useLayout } from '@/stores/layout';
import { useSettings } from '@/stores/settings';
import { useWindowButtons } from '@/stores/windowButtons';
import BarDivider from './BarDivider.vue';
import IconButton from './IconButton.vue';
import LucideIcon from './LucideIcon.vue';
import PaneToolbar from './PaneToolbar.vue';
import { TOOLTIP_DELAY_MS } from './tooltips';
import SidebarPanel from './sidebar/SidebarPanel.vue';
import WindowControls from './WindowControls.vue';
import WorkspaceMenu from './WorkspaceMenu.vue';

const windowButtons = useWindowButtons();
const disk = useDisk();
const collection = useCollection();
const layout = useLayout();
const settings = useSettings();
const buttonStyle = computed(() => settings.settings.windowButtonStyle);
const desktop = inDesktopApp();
const drag = windowDragHandlers();
const maximized = ref(false);

const buttonsLeft = computed(() => (desktop ? windowButtons.buttons.left : []));
const buttonsRight = computed(() => (desktop ? windowButtons.buttons.right : []));

/**
 * With the sidebar open, the left part reaches from the window's edge to the
 * sidebar's, so its last divider sits on that edge. The divider's own space
 * after it (8px) reaches over the panes, as the tabs' does below.
 */
const DIVIDER_SPACE = 8;
const startStyle = computed(() => {
  if (!layout.sidebarVisible || disk.visible) {
    return undefined;
  }
  return { width: `${layout.sidebarWidth + DIVIDER_SPACE}px` };
});

/** The keys bound to an app command, for its button's tooltip. */
const keysOf = (id: string) => keysFor(appKeymap, id);

/** Runs an app command, as its keys would. */
function run(id: string): void {
  appCommandById.get(id)?.run(appCommandContext());
}

let stopWatching: (() => void) | null = null;

onMounted(() => {
  const refresh = () => {
    void windowActions.isMaximized().then((value) => {
      maximized.value = value;
    });
  };
  refresh();
  stopWatching = windowActions.onResized(refresh);
});

onBeforeUnmount(() => stopWatching?.());
</script>

<template>
  <TooltipProvider :delay-duration="TOOLTIP_DELAY_MS">
    <!-- Dragging the bar's own space moves the window, and a double click maximizes it. -->
    <header
      class="flex h-11 shrink-0 items-center bg-surface select-none"
      :class="{ 'pr-2': buttonStyle !== 'windows' || !buttonsRight.length }"
      @pointerdown="drag.onPointerdown"
      @pointermove="drag.onPointermove"
      @pointerup="drag.onPointerup"
      @pointercancel="drag.onPointercancel"
      @dblclick="drag.onDblclick"
    >
      <!--
        The left part: the window's buttons and what acts on the whole window.
        The pane's controls start at the sidebar edge, even in compact mode.
      -->
      <div
        class="flex shrink-0 items-center self-stretch"
        :class="{ 'pl-2': buttonStyle !== 'windows' || !buttonsLeft.length }"
        data-bar-start
        :style="startStyle"
      >
        <WindowControls
          v-if="buttonsLeft.length > 0"
          :buttons="buttonsLeft"
          :variant="buttonStyle"
          :maximized="maximized"
        />
        <BarDivider v-if="buttonsLeft.length > 0" />
        <button
          v-if="diskBuild"
          class="flex h-7 shrink-0 items-center gap-2 rounded-sm px-2 text-accent hover:bg-elevated"
          @click="collection.open=false; disk.visible=!disk.visible"
        >
          <LucideIcon :icon="disk.visible ? Columns2 : FolderTree" />
          {{ disk.visible ? 'Files' : 'Disk' }}
        </button>
        <div
          v-if="!disk.visible"
          class="flex min-w-0 items-center gap-1"
        >
          <IconButton
            :icon="PanelLeft"
            :label="layout.sidebarVisible ? 'Hide the sidebar' : 'Show the sidebar'"
            :keys="keysOf('sidebar.toggle')"
            :pressed="layout.sidebarVisible"
            @press="run('sidebar.toggle')"
          />
          <!-- With the sidebar hidden, its places, and the workspaces when they're on, are a click away here. -->
          <PopoverRoot v-if="!layout.sidebarVisible">
            <!-- A wrapping element rather than as-child, which Vapor's interop handles poorly. -->
            <TooltipRoot>
              <TooltipTrigger
                as="span"
                class="flex"
              >
                <PopoverTrigger
                  class="grid size-7 shrink-0 place-items-center rounded-sm text-fg-muted outline-none hover:bg-elevated hover:text-fg focus-visible:outline-1 focus-visible:outline-accent data-[state=open]:bg-elevated data-[state=open]:text-fg"
                  aria-label="Places"
                >
                  <LucideIcon :icon="ICONS['map-pin']" />
                </PopoverTrigger>
              </TooltipTrigger>
              <TooltipPortal>
                <TooltipContent
                  side="bottom"
                  :side-offset="6"
                  :collision-padding="8"
                  class="z-(--layer-popover) rounded-sm border border-line bg-elevated px-2 py-1 text-sm text-fg shadow-overlay"
                >
                  Places
                </TooltipContent>
              </TooltipPortal>
            </TooltipRoot>
            <PopoverPortal>
              <PopoverContent
                align="start"
                :side-offset="4"
                class="z-(--layer-popover) flex max-h-160 w-72 flex-col rounded-md border border-line bg-surface shadow-overlay outline-none"
              >
                <SidebarPanel :workspaces="false" />
              </PopoverContent>
            </PopoverPortal>
          </PopoverRoot>
          <WorkspaceMenu
            v-if="!layout.sidebarVisible && settings.settings.features.workspaces"
            class="w-48"
          />
        </div>
        <span
          v-if="layout.sidebarVisible && !disk.visible"
          data-window-drag
          class="min-w-0 flex-1 self-stretch"
        />
        <BarDivider />
      </div>
      <div
        v-if="disk.visible"
        class="flex min-w-0 flex-1 items-center gap-2 px-2 font-semibold"
        data-window-drag
      >
        <LucideIcon
          :icon="FolderTree"
          class="text-accent"
        /><span class="truncate">Phyle Disk</span>
      </div>
      <PaneToolbar v-else />
      <nav
        v-if="disk.visible && !collection.open"
        aria-label="Disk tools"
        class="mr-3 flex shrink-0 items-center gap-1 text-sm"
      >
        <button
          v-for="tool in disk.tools"
          :key="tool"
          class="rounded-sm px-2 py-1 text-fg-muted hover:bg-elevated"
          :aria-pressed="disk.tool===tool"
          :class="{'bg-elevated text-fg':disk.tool===tool}"
          @click="disk.tool=tool"
        >
          {{ tool }}
        </button>
      </nav>
      <button
        v-if="diskBuild && !disk.visible && !collection.open"
        class="mr-1 shrink-0 rounded-sm px-2 py-1 text-fg-muted hover:bg-elevated"
        :disabled="collection.busy"
        @click="collection.fromFiles()"
      >
        Collect
      </button>
      <button
        v-if="diskBuild"
        class="mr-2 flex shrink-0 items-center gap-2 rounded-sm px-2 py-1 text-accent hover:bg-elevated"
        :aria-pressed="collection.open"
        @click="collection.open=!collection.open"
      >
        <LucideIcon :icon="ListChecks" /> Cleanup list · {{ collection.items.length }}
      </button>
      <BarDivider />
      <!-- The panel toggle sits at the edge, above the panel, as the sidebar's does on the left. -->
      <div class="flex shrink-0 items-center gap-1">
        <IconButton
          :icon="SlidersHorizontal"
          label="Open settings"
          :keys="keysOf('app.settings')"
          @press="run('app.settings')"
        />
        <IconButton
          v-if="!disk.visible"
          :icon="PanelRight"
          :label="layout.previewVisible ? 'Hide the preview panel' : 'Show the preview panel'"
          :keys="keysOf('preview.toggle')"
          :pressed="layout.previewVisible"
          @press="run('preview.toggle')"
        />
      </div>
      <BarDivider v-if="buttonsRight.length > 0" />
      <WindowControls
        v-if="buttonsRight.length > 0"
        :buttons="buttonsRight"
        :variant="buttonStyle"
        :maximized="maximized"
      />
    </header>
  </TooltipProvider>
</template>
