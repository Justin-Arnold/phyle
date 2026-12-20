<script setup vapor lang="ts">
import { nextTick, onBeforeUnmount, onMounted, watch } from 'vue';
import { applyAppearance } from '@/theme/appearance';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { preventWebHistory } from '@/interaction/history';
import { inDesktopApp } from '@/api/window';
import { probePort, runProbe } from '@/diagnostics/probe';
import TimingOverlay from '@/diagnostics/TimingOverlay.vue';
import { activeDrag, dropTargetAt, groupTargetAt } from '@/interaction/drag';
import { folderSource, SYNTHETIC_ROOT } from '@/sources';
import { usePane } from '@/stores/pane';
import { useSession } from '@/stores/session';
import { startShows } from '@/stores/shows';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';
import { useSurface } from '@/stores/surface';
import { useDisk, diskBuild } from '@/stores/disk';
import DiskExplorer from './components/DiskExplorer.vue';
import DuplicateFinder from './components/DuplicateFinder.vue';
import JunkFinder from './components/JunkFinder.vue';
import NixStorage from './components/NixStorage.vue';
import AppInventory from './components/AppInventory.vue';
import SimilarMedia from './components/SimilarMedia.vue';
import CleanupList from './components/CleanupList.vue';
import { useCollection } from '@/stores/collection';
import { useJobs } from '@/stores/jobs';
import { useNotices } from '@/stores/notices';
import { useTransfers } from '@/stores/transfers';
import { useToolRuns } from '@/stores/toolRuns';
import { useLaunching } from '@/stores/launching';
import { useLibrary } from '@/stores/library';
import { useDrives } from '@/stores/drives';
import { useLayout } from '@/stores/layout';
import { useWindowButtons } from '@/stores/windowButtons';
import { useNetwork } from '@/stores/network';
import { useSignIn } from '@/stores/signIn';
import { useQuitting } from '@/stores/quitting';
import { appCommandById, appKeymap, commandAvailable } from '@/commands/app';
import { appCommandContext } from '@/commands/appContext';
import { chordFromEvent, resolve } from '@/model/keymap';
import CommandPalette from './components/CommandPalette.vue';
import DialogHost from './components/DialogHost.vue';
import ResizeHandles from './components/ResizeHandles.vue';
import TitleBar from './components/TitleBar.vue';
import DragLabel from './components/DragLabel.vue';
import JobStrip from './components/JobStrip.vue';
import PaneSplitter from './components/PaneSplitter.vue';
import PaneView from './components/PaneView.vue';
import SidebarPanel from './components/sidebar/SidebarPanel.vue';
import WidthHandle from './components/WidthHandle.vue';
import PreviewPanel from './components/preview/PreviewPanel.vue';
import QuickLook from './components/QuickLook.vue';
import SearchDialog from './components/SearchDialog.vue';
import CreateArchiveDialog from './components/CreateArchiveDialog.vue';
import ShortcutsDialog from './components/ShortcutsDialog.vue';
import BatchRenameDialog from './components/BatchRenameDialog.vue';
import RemoteDialog from './components/RemoteDialog.vue';
import PermissionsDialog from './components/PermissionsDialog.vue';
import FolderCompare from './components/FolderCompare.vue';
import SettingsWindow from './components/settings/SettingsWindow.vue';
import { LAYOUT_LIMITS } from '@/model/session';

const workspace = useWorkspace();
const disk = useDisk();
const surface = useSurface();
watch(() => surface.files, async (files) => {
  if (files) {
    await nextTick();
    workspace.focusPane(workspace.activePane);
  }
});
const collection = useCollection();
const notices = useNotices();
const jobs = useJobs();
const layout = useLayout();
const transfers = useTransfers();
const left = usePane('left');
const right = usePane('right');

const folderOf = (id: 'left' | 'right') => (id === 'left' ? left.location : right.location);
let stopDrops: (() => void) | null = null;

/**
 * Files dragged in from other apps. WebKitGTK gives a page no file paths in
 * a drop, so they come from Tauri's own drag-and-drop events instead.
 */
async function acceptDropsFromOtherApps(): Promise<void> {
  let paths: readonly string[] = [];
  stopDrops = await getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type === 'leave') {
      activeDrag.value = null;
      return;
    }
    if (payload.type === 'enter' || payload.type === 'drop') {
      paths = payload.paths;
    }
    const scale = window.devicePixelRatio || 1;
    const x = payload.position.x / scale;
    const y = payload.position.y / scale;
    const group = groupTargetAt(x, y);
    const target = group ? null : dropTargetAt(x, y, paths, folderOf);
    if (payload.type === 'drop') {
      activeDrag.value = null;
      if (group) {
        void useLibrary().dropExternalFavorites(paths, group.id, group.index);
        return;
      }
      // Files from other apps are copied, never moved out from under them.
      if (target) {
        void transfers.transfer(paths, target.folder, 'copy');
      } else {
        notices.show('Drop from another app ignored');
      }
      return;
    }
    activeDrag.value = { paths, source: 'outside', x, y, target, group, mode: 'copy' };
  });
}

const settings = useSettings();
const session = useSession();

const measure = () => { layout.windowWidth = window.innerWidth; };
onMounted(async () => {
  measure();
  window.addEventListener('resize', measure);
  if (inDesktopApp()) {
    void acceptDropsFromOtherApps();
  }
  void jobs.start();
  void useQuitting().start();
  useLaunching().start();
  void useLibrary().load();
  useDrives().start();
  useWindowButtons().start();
  useSignIn().start();
  await settings.load();
  if (diskBuild && inDesktopApp()) useToolRuns().start();
  // After the settings, so Network turned off never looks, even for a moment.
  useNetwork().start();
  // The accent and light or dark follow the settings as they change.
  watch(() => settings.settings, (next) => applyAppearance(next), { immediate: true });
  const home = await folderSource()
    .home()
    .catch(() => SYNTHETIC_ROOT);
  if (probePort() === null) {
    await session.restore(home);
    // Folders other apps asked to show open over the restored tabs.
    startShows();
  }

  const port = probePort();
  if (port !== null) {
    void runProbe(port, `${SYNTHETIC_ROOT}/50000-items`, probeHooks);
  }
});

const listOf = (pane: 'left' | 'right') => document.querySelector<HTMLElement>(`[role=listbox][data-pane=${pane}]`);

const probeHooks = {
  async openBoth(folder: string) {
    await Promise.all([left.open(folder), right.open(folder)]);
    workspace.focusPane('left');
  },
  async reopen(folder: string) {
    await left.open(`${SYNTHETIC_ROOT}/200-items`);
    await left.open(folder);
  },
  list: () => listOf('left') ?? document.body,
  filter: () => document.querySelector<HTMLInputElement>('[aria-label="Left pane"] input[type=search]') ?? document.createElement('input'),
};


/** Whether a key press happened while typing, where app-wide keys mostly stand aside. */
function typingIn(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName));
}

/** App-wide keys, for presses nothing closer to the focus handled. */
function onKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.isComposing) {
    return;
  }
  // While a dialog is open, its own keys are the only ones that count.
  if (document.querySelector('[role="dialog"]')) {
    return;
  }
  const chord = chordFromEvent(event);
  const contexts = new Set(typingIn(event.target) ? ['input'] : []);
  const id = chord ? resolve(appKeymap, chord, contexts) : null;
  const command = id ? appCommandById.get(id) : undefined;
  if (!surface.files && !['sidebar.toggle', 'preview.toggle', 'app.settings'].includes(id ?? '')) return;
  if (command && commandAvailable(command, settings.settings.features)) {
    event.preventDefault();
    command.run(appCommandContext());
  }
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown);
  window.addEventListener('mouseup', preventWebHistory, true);
});

onBeforeUnmount(() => {
  window.removeEventListener('resize', measure);
  stopDrops?.();
  window.removeEventListener('keydown', onKeydown);
  window.removeEventListener('mouseup', preventWebHistory, true);
});
</script>

<template>
  <main class="flex h-screen flex-col bg-bg font-sans text-base text-fg">
    <TitleBar />
    <div class="relative flex min-h-0 flex-1">
      <aside
        v-if="layout.sidebarVisible"
        class="flex shrink-0 flex-col bg-surface"
        :style="{ width: `${layout.sidebarWidth}px` }"
      >
        <SidebarPanel />
      </aside>
      <WidthHandle
        v-if="layout.sidebarVisible"
        :width="layout.sidebarWidth"
        :limits="LAYOUT_LIMITS.sidebarWidth"
        side="left"
        label="Sidebar width"
        @resize="(width: number) => layout.setSidebarWidth(width)"
      />
      <div
        v-if="diskBuild"
        v-show="!surface.files"
        class="flex min-h-0 min-w-0 flex-1 flex-col overflow-x-auto"
      >
        <CleanupList v-if="collection.open" />
        <SimilarMedia
          v-show="disk.visible && disk.tool==='Similar Media' && !collection.open"
        />
        <AppInventory
          v-show="disk.visible && disk.tool==='Applications' && !collection.open"
        />
        <NixStorage
          v-show="disk.visible && disk.tool==='Nix' && !collection.open"
        />
        <DuplicateFinder
          v-show="disk.visible && disk.tool==='Duplicate Finder' && !collection.open"
        />
        <JunkFinder
          v-show="disk.visible && disk.tool==='Junk Finder' && !collection.open"
        />
        <DiskExplorer
          v-show="disk.visible && disk.tool==='Disk Explorer' && !collection.open"
        />
      </div>
      <div
        v-show="surface.files"
        class="flex min-w-0 flex-1"
      >
        <div
          class="flex min-w-0"
          :style="{ flex: `0 0 ${layout.split}%` }"
        >
          <PaneView pane-id="left" />
        </div>
        <PaneSplitter />
        <div class="flex min-w-0 flex-1 border-l border-line">
          <PaneView pane-id="right" />
        </div>
      </div>
      <template v-if="layout.previewVisible">
        <WidthHandle
          v-if="!layout.overlay"
          :width="layout.previewWidth"
          :limits="LAYOUT_LIMITS.previewWidth"
          side="right"
          label="Preview panel width"
          @resize="(width: number) => layout.setPreviewWidth(width)"
        />
        <PreviewPanel :class="{ 'absolute inset-y-0 right-0 z-(--layer-raised) border-l border-line shadow-overlay': layout.overlay }" />
      </template>
    </div>
    <JobStrip />
    <DragLabel />
    <DialogHost />
    <QuickLook />
    <SearchDialog />
    <CreateArchiveDialog />
    <ShortcutsDialog />
    <BatchRenameDialog />
    <RemoteDialog />
    <PermissionsDialog />
    <FolderCompare />
    <SettingsWindow />
    <CommandPalette />
    <ResizeHandles />
    <TimingOverlay :get-scroll-target="() => listOf(workspace.activePane)" />
  </main>
</template>
