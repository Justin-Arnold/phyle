<script setup vapor lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef, watch } from 'vue';
import { ContextMenuRoot, ContextMenuTrigger, TooltipProvider } from 'reka-ui/vapor';
import { useDrives } from '@/stores/drives';
import { useSession } from '@/stores/session';
import { DEFAULT_GROUP_ID, useLibrary } from '@/stores/library';
import { addedAs, useNetwork } from '@/stores/network';
import { fullLocation, shortcutName } from '@/model/paths';
import { creationKinds, type CreateTarget } from '@/stores/creation';
import { useOperations } from '@/stores/operations';
import { useNotices } from '@/stores/notices';
import { useRemoteDialog } from '@/stores/remoteDialog';
import { usePane } from '@/stores/pane';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';
import { TOOLTIP_DELAY_MS } from '../tooltips';
import WorkspaceMenu from '../WorkspaceMenu.vue';
import DevicesSection from './DevicesSection.vue';
import { openFavorite } from './openFavorite';
import FavoritesSection from './FavoritesSection.vue';
import NetworkSection from './NetworkSection.vue';
import type { MenuTarget, SidebarItemKind } from './kinds';
import RecentSection from './RecentSection.vue';
import RemotesSection from './RemotesSection.vue';
import SidebarMenu from './SidebarMenu.vue';
import SidebarRow from './SidebarRow.vue';
import { useDisk } from '@/stores/disk';
import { diskBuild, useSurface } from '@/stores/surface';
import ToolsSection from './ToolsSection.vue';

withDefaults(
  defineProps<{
    /** Shows the workspaces menu in a footer, when the feature is on; the title bar's Places popover has its own beside it. */
    workspaces?: boolean;
  }>(),
  { workspaces: true },
);

const emit = defineEmits<{ chosen: [] }>();
const settings = useSettings();
const drives = useDrives();
const library = useLibrary();
const session = useSession();
const network = useNetwork();
const notices = useNotices();
const workspace = useWorkspace();
const operations = useOperations();
const left = usePane('left');
const right = usePane('right');
const here = computed(() => usePane(workspace.activePane).location);

const target = shallowRef<MenuTarget | null>(null);
const editing = shallowRef<Pick<MenuTarget, 'kind' | 'id'> | null>(null);
watch(() => session.sidebarWorkspace?.id, () => { editing.value = null; });
/** The row the menu was opened on, which gets focus back when it closes. */
let targetRow: HTMLElement | null = null;
/** The action picked in the menu, run once it has closed so a dialog it opens keeps focus. */
let afterMenu: string | null = null;

// Recent folders are read again once browsing settles, as the panes record them.
let recentsTimer: ReturnType<typeof setTimeout> | null = null;
watch(
  () => [left.location, right.location],
  () => {
    if (recentsTimer !== null) {
      clearTimeout(recentsTimer);
    }
    recentsTimer = setTimeout(() => {
      recentsTimer = null;
      void library.loadRecents().catch(() => {});
    }, 600);
  },
);

// The app loads the library at start; a sidebar shown later catches up on recent folders.
onMounted(() => {
  void library.loadRecents().catch(() => {});
});
onBeforeUnmount(() => {
  if (recentsTimer !== null) {
    clearTimeout(recentsTimer);
  }
});

function onContextMenu(event: MouseEvent): void {
  if (event.target instanceof HTMLInputElement) {
    return;
  }
  const row = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-sidebar-item]') : null;
  targetRow = row ?? event.currentTarget as HTMLElement;
  target.value = {
    kind: (row?.dataset.sidebarItem as SidebarItemKind | undefined) ?? 'background',
    id: row?.dataset.itemId ?? '',
    folder: useSurface().files ? here.value :
      useDisk().tool==='Disk Explorer' && !useSurface().cleanup ? useDisk().folder?.path ?? '' : '',
  };
}

// The pane's F2 bindings remain in the pane. Only rename the focused row.
function onKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.isComposing || event.target instanceof HTMLInputElement) {
    return;
  }
  const row = document.activeElement?.closest<HTMLElement>('[data-sidebar-item], nav');
  if (!row) {
    return;
  }
  if (event.key === 'F2' && !event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey) {
    const { sidebarItem, itemId } = row.dataset;
    if (itemId && (sidebarItem === 'favorite' || (sidebarItem === 'group' && itemId !== DEFAULT_GROUP_ID))) {
      event.preventDefault();
      editing.value = { kind: sidebarItem, id: itemId };
    }
    return;
  }
  if (!((event.key === 'F10' && event.shiftKey) || event.key === 'ContextMenu')) {
    return;
  }
  event.preventDefault();
  const box = row.getBoundingClientRect();
  row.dispatchEvent(
    new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: box.left + 24, clientY: box.top + box.height / 2 }),
  );
}

function onCloseAutoFocus(event: Event): void {
  event.preventDefault();
  const action = afterMenu;
  const chosen = target.value;
  const row = targetRow;
  const createIn = creationTarget.value;
  const originalPane = usePane(workspace.activePane);
  afterMenu = null;
  requestAnimationFrame(() => {
    const trigger = chosen?.kind === 'background' ? row : row?.querySelector<HTMLElement>('button, [tabindex]');
    trigger?.focus({ preventScroll: true });
    if (createIn && (action === 'new-file' || action === 'new-folder')) {
      void operations.create(originalPane, action === 'new-file' ? 'file' : 'folder', createIn);
    } else if (action && chosen) {
      void run(action, chosen);
    }
  });
}

/** The path a row stands for, if it has one. */
function pathOf(chosen: MenuTarget): string | null {
  switch (chosen.kind) {
    case 'location':
    case 'recent':
      return chosen.id;
    case 'favorite':
      return library.favorites.find((favorite) => favorite.id === chosen.id)?.path ?? null;
    case 'remote':
      return drives.remotes.find((remote) => remote.id === chosen.id)?.drive.path ?? null;
    case 'device':
      return drives.devices.find((drive) => (drive.devicePath ?? drive.path) === chosen.id)?.path || null;
    case 'group':
    case 'network':
      return null;
  }
  return null;
}

const creationTarget = computed<CreateTarget | null>(() => {
  const chosen = target.value;
  if (!chosen) {
    return null;
  }
  if (chosen.kind === 'remote' || chosen.kind === 'network') {
    const server = network.servers.find((each) => each.id === chosen.id);
    const id = chosen.kind === 'remote' ? chosen.id : server && addedAs(server);
    const remote = drives.remotes.find((each) => each.id === id);
    return remote ? { folder: remote.drive.path, useRemoteHome: true } : null;
  }
  if (chosen.kind === 'favorite' && library.favorites.find((item) => item.id === chosen.id)?.isFile) {
    return null;
  }
  if (chosen.kind === 'device') {
    const drive = drives.devices.find((item) => (item.devicePath ?? item.path) === chosen.id);
    if (!drive?.isMounted || drive.needsUnlock) {
      return null;
    }
  }
  const path = pathOf(chosen);
  return path ? { folder: fullLocation(path, workspace.home) } : null;
});
const newItems = computed(() => creationTarget.value ? creationKinds(creationTarget.value.folder) : []);

async function run(action: string, chosen: MenuTarget): Promise<void> {
  const device = drives.devices.find((drive) => (drive.devicePath ?? drive.path) === chosen.id);
  const path = pathOf(chosen);
  switch (action) {
    case 'show':
    case 'open':
    case 'new-tab':
      if (chosen.kind === 'favorite') {
        const favorite = library.favorites.find((item) => item.id === chosen.id);
        if (favorite) {
          openFavorite(favorite, action);
        }
      } else if (chosen.kind === 'device' && device) {
        await drives.open(device, action === 'new-tab');
      } else if (chosen.kind === 'network') {
        await network.connect(chosen.id, null, action === 'new-tab');
      } else if (chosen.kind === 'remote') {
        const remote = drives.remotes.find((each) => each.id === chosen.id);
        if (remote) {
          await drives.openRemote(remote, action === 'new-tab');
        }
      } else if (path) {
        workspace.openHere(path, action === 'new-tab');
      }
      return;
    case 'copy-path':
      if (path) {
        await navigator.clipboard?.writeText(path).catch(() => {});
        notices.show('Copied the path');
      }
      return;
    case 'eject':
      if (device) {
        await drives.eject(device);
      }
      return;
    case 'expand':
    case 'collapse':
      session.setCollapsed([chosen.kind === 'group' ? 'group:' + chosen.id : chosen.id], action === 'collapse');
      return;
    case 'expand-all':
    case 'collapse-all':
      session.setCollapsed([
        'network', 'devices', 'recent', 'remotes',
        ...(diskBuild ? ['tools'] : []),
        ...library.groups.map((group) => 'group:' + group.id),
      ], action === 'collapse-all');
      return;
    case 'add-current':
      return library.dropFavorites([{ path: chosen.folder, kind: 'directory' }], chosen.kind === 'group' ? chosen.id : DEFAULT_GROUP_ID);
    case 'connect':
      return useRemoteDialog().open();
    case 'clear-recent':
      return library.clearRecents();
    case 'rename-group':
    case 'rename-favorite':
      editing.value = chosen;
      return;
    case 'reset-favorite':
      if (path) {
        await library.renameFavorite(chosen.id, shortcutName(path, workspace.home));
      }
      return;
    case 'remove-favorite':
      return library.removeFavorite(chosen.id);
    case 'new-group':
      await library.addGroup();
      return;
    case 'remove-group':
      return library.removeGroup(chosen.id);
    case 'remove-recent':
      return library.removeRecent(chosen.id);
    case 'check':
      return drives.check(chosen.id);
    case 'trust':
      return drives.trust(chosen.id);
    case 'sign-in':
      await drives.signIn(chosen.id);
      return;
    case 'edit':
      return useRemoteDialog().edit(chosen.id);
    case 'disconnect': {
      const remote = drives.remotes.find((each) => each.id === chosen.id);
      return remote ? drives.disconnect(remote) : undefined;
    }
    case 'connect-smb':
    case 'connect-sftp':
      return network.connect(chosen.id, action === 'connect-smb' ? 'smb' : 'sftp');
    case 'copy-address':
      return network.copyAddress(chosen.id);
  }
  if (action.startsWith('move-to:') || action.startsWith('add-to:')) {
    const groupId = action.slice(action.indexOf(':') + 1) || await library.addGroup();
    if (groupId) {
      const count = library.favorites.filter((favorite) => favorite.groupId === groupId).length;
      if (action.startsWith('add-to:')) {
        await library.copyFavorite(chosen.id, groupId, count);
      } else {
        await library.moveFavorite(chosen.id, groupId, count);
      }
    }
  }
}
</script>

<template>
  <TooltipProvider :delay-duration="TOOLTIP_DELAY_MS">
    <div class="flex min-h-0 flex-1 flex-col">
      <ContextMenuRoot>
        <ContextMenuTrigger
          as="nav"
          aria-label="Sidebar"
          tabindex="0"
          class="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-2 py-3"
          @contextmenu.capture="onContextMenu"
          @keydown="onKeydown"
        >
          <SidebarRow
            class="shrink-0"
            kind="location"
            item-id="/"
            label="File System"
            icon="hard-drive"
            :current="here === '/'"
            hint="/"
            drop-folder="/"
            @activate="(inNewTab: boolean) => workspace.openHere('/', inNewTab)"
          />
          <NetworkSection />
          <DevicesSection />
          <FavoritesSection
            :editing="editing"
            @finish="editing = null"
          />
          <ToolsSection
            v-if="diskBuild"
            @chosen="emit('chosen')"
          />
          <RecentSection />
          <RemotesSection />
        </ContextMenuTrigger>
        <SidebarMenu
          :target="target"
          :new-items="newItems"
          @run="(action: string) => (afterMenu = action)"
          @close-auto-focus="onCloseAutoFocus"
        />
      </ContextMenuRoot>
      <footer
        v-if="workspaces && settings.settings.features.workspaces"
        class="flex shrink-0 flex-col border-t border-line p-2"
      >
        <WorkspaceMenu class="w-full" />
      </footer>
    </div>
  </TooltipProvider>
</template>
