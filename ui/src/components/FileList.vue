<script setup vapor lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from 'vue';
import { ContextMenuRoot, ContextMenuTrigger } from 'reka-ui/vapor';
import { startDrag } from '@crabnebula/tauri-plugin-drag';
import { inDesktopApp } from '@/api/window';
import { appCommandById } from '@/commands/app';
import { appCommandContext } from '@/commands/appContext';
import { paneCommandById, paneKeymap, type PaneCommandContext } from '@/commands/pane';
import { cancelInput, markInput, markPainted, type LatencyKind } from '@/diagnostics/latency';
import { activeDrag, dragImage, dragMode, dropTargetAt, groupTargetAt, holdTextSelection } from '@/interaction/drag';
import { itemCount } from '@/model/batch';
import { passedDragThreshold } from '@/model/drop';
import type { Entry } from '@/model/entry';
import type { SortKey } from '@/model/sorting';
import { chordFromEvent, resolve } from '@/model/keymap';
import { clickRow, moveCursor, type ClickOptions } from '@/model/selection';
import { isHistoryButton } from '@/interaction/history';
import { fitColumns } from '@/model/settings';
import { isTypeAheadKey } from '@/model/typeAhead';
import { gridLayout, gridScrollToReveal, gridWindow, listWindow, scrollToReveal } from '@/model/virtualWindow';
import { parentOf } from '@/model/paths';
import { SYNTHETIC_ROOT } from '@/sources';
import { useNotices } from '@/stores/notices';
import { type OpenWithPick, useLaunching } from '@/stores/launching';
import type { FavoriteChange } from '@/api/bindings';
import { useLibrary, type ListedItem } from '@/stores/library';
import { useArchives } from '@/stores/archives';
import { useBatchRename } from '@/stores/batchRename';
import { usePermissions } from '@/stores/permissions';
import { useLayout } from '@/stores/layout';
import { creationKinds } from '@/stores/creation';
import { useOperations } from '@/stores/operations';
import { useQuickLook } from '@/stores/quickLook';
import { useTransfers } from '@/stores/transfers';
import { usePane, type PaneId } from '@/stores/pane';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';
import FileCard from './FileCard.vue';
import FileMenu from './FileMenu.vue';
import ChildColumns from './ChildColumns.vue';
import ListHeader from './ListHeader.vue';
import FileRow from './FileRow.vue';
import { ICONS } from '@/model/icons';
import LucideIcon from './LucideIcon.vue';

const props = defineProps<{ paneId: PaneId }>();
const emit = defineEmits<{ focusFilter: []; editPath: [] }>();

/** One row's height in pixels; the rows read it as --row-height. */
const ROW_HEIGHT = 28;
const OVERSCAN = 10;
/** A grid card's size and spacing, in pixels. */
const CARD = { minWidth: 112, height: 136, gap: 8, padding: 12 } as const;
const GRID_OVERSCAN_ROWS = 2;
const SKELETON_ROWS = 8;

const pane = usePane(props.paneId);
const workspace = useWorkspace();
const notices = useNotices();
const operations = useOperations();
const launching = useLaunching();
const library = useLibrary();
const transfers = useTransfers();
const scroller = useTemplateRef<HTMLElement>('scroller');
const scrollTop = ref(0);
const viewportHeight = ref(0);
const viewportWidth = ref(0);
const settings = useSettings();
const widths = computed(() => fitColumns(viewportWidth.value, settings.settings.columnWidths[props.paneId]));

const isGrid = computed(() => pane.view === 'grid');
const isColumns = computed(() => pane.view === 'columns');
/** The selected items, for the file menu's tools. */
const selectedEntries = computed(() => {
  const wanted = new Set(pane.selectedPaths);
  return pane.visible.filter((entry) => wanted.has(entry.path));
});
const grid = computed(() =>
  gridLayout({ width: viewportWidth.value, minCardWidth: CARD.minWidth, gap: CARD.gap, padding: CARD.padding }),
);
/** The folder a ".." row at the top of a list opens, or null when there's none. */
const parentFolder = computed(() => (pane.view !== 'list' || !pane.location ? null : parentOf(pane.location)));
/** How far the rows start below the top: one row, when the ".." row is there. */
const lead = computed(() => (parentFolder.value === null ? 0 : ROW_HEIGHT));

const isActive = computed(() => workspace.activePane === props.paneId);
const rowId = (index: number) => `${props.paneId}-row-${index}`;

const window_ = computed(() => {
  if (isGrid.value) {
    const shown = gridWindow({
      scrollTop: scrollTop.value,
      viewportHeight: viewportHeight.value,
      rowHeight: CARD.height + CARD.gap,
      count: pane.visible.length,
      columns: grid.value.columns,
      overscanRows: GRID_OVERSCAN_ROWS,
    });
    return { ...shown, totalHeight: shown.totalHeight + CARD.padding };
  }
  const shown = listWindow({
    scrollTop: Math.max(0, scrollTop.value - lead.value),
    viewportHeight: viewportHeight.value,
    rowHeight: ROW_HEIGHT,
    count: pane.visible.length,
    overscan: OVERSCAN,
  });
  return { ...shown, totalHeight: shown.totalHeight + lead.value, offsetTop: shown.offsetTop + lead.value };
});

/** How far the cursor keys move: a row of the list, or a row of the grid's cards; a page is what's in view. */
function step(): { line: number; page: number } {
  if (isGrid.value) {
    const columns = grid.value.columns;
    return { line: columns, page: columns * Math.max(1, Math.floor(viewportHeight.value / (CARD.height + CARD.gap))) };
  }
  return { line: 1, page: Math.max(1, Math.floor(viewportHeight.value / ROW_HEIGHT) - 1) };
}

const rows = computed(() => {
  const { start, end } = window_.value;
  const picked = pane.selection.picked;
  const cursor = pane.selection.cursor;
  const levels = pane.levels;
  const expanded = pane.expanded;
  return pane.visible.slice(start, end).map((entry, offset) => {
    const index = start + offset;
    const level = levels[index] ?? 0;
    return {
      entry,
      index,
      focused: index === cursor,
      selected: picked.size > 0 ? picked.has(entry.path) : index === cursor,
      striped: settings.settings.alternateRows && index % 2 === 1,
      level,
      expanded: expanded.has(entry.path),
      inFolder: level > 0 ? (parentOf(entry.path) ?? undefined) : undefined,
    };
  });
});

// Where a drag in progress would drop, if into this pane.
const dropFolder = computed(() => {
  const target = activeDrag.value?.target;
  return target && target.pane === props.paneId ? target.folder : null;
});
const dropsHere = computed(() => dropFolder.value !== null && dropFolder.value === pane.location);

const activeDescendant = computed(() => (pane.selection.cursor >= 0 ? rowId(pane.selection.cursor) : undefined));

const emptyText = computed(() => {
  if (pane.loading) {
    return '';
  }
  if (pane.error) {
    return pane.error;
  }
  if (pane.visible.length === 0) {
    return pane.query ? 'No matching items' : pane.entries.length > 0 ? 'Only hidden items' : 'Empty folder';
  }
  return '';
});

function onScroll(): void {
  scrollTop.value = scroller.value?.scrollTop ?? 0;
  pane.rememberScroll(scrollTop.value);
}

// Keep the cursor's row in view when it moves to another item, or the order or view changes.
// A folder opening above it, or rows arriving, leave the view where it is.
// Runs after the render, so the list has its new height to scroll in.
watch(
  () => [pane.focused?.path, pane.sortKey, pane.sortDirection, pane.query, pane.view] as const,
  () => {
    const cursor = pane.selection.cursor;
    const element = scroller.value;
    if (!element || cursor < 0) {
      return;
    }
    let next: number | null;
    if (isGrid.value) {
      next = gridScrollToReveal({
        index: cursor,
        scrollTop: element.scrollTop,
        viewportHeight: element.clientHeight,
        rowHeight: CARD.height + CARD.gap,
        count: pane.visible.length,
        columns: grid.value.columns,
      });
    } else {
      const inRows = scrollToReveal({
        index: cursor,
        scrollTop: Math.max(0, element.scrollTop - lead.value),
        viewportHeight: element.clientHeight,
        rowHeight: ROW_HEIGHT,
        count: pane.visible.length,
      });
      // The first row brings the ".." row above it into view too.
      next = inRows === null ? null : cursor === 0 ? 0 : inRows + lead.value;
    }
    if (next !== null) {
      element.scrollTop = next;
      // Read it back, since the browser won't scroll past the end.
      scrollTop.value = element.scrollTop;
    }
  },
  { flush: 'post' },
);

// Each tab keeps its scroll position; a new folder in a tab starts at the top.
watch(
  () => [pane.activeTabId, pane.location] as const,
  ([tabId], [previousTab]) => {
    const top = tabId === previousTab ? 0 : pane.scrollTop();
    if (scroller.value) {
      scroller.value.scrollTop = top;
      scrollTop.value = scroller.value.scrollTop;
    } else {
      scrollTop.value = top;
    }
  },
  { flush: 'post' },
);

function openEntry(): void {
  const entry = pane.focused;
  if (!entry) {
    return;
  }
  // A local archive opens as a folder. Open With… still hands it to an app.
  if (entry.kind === 'directory') {
    void pane.open(entry.path);
  } else if (!useArchives().browse(pane, entry)) {
    void launching.open(entry);
  }
}

/** Runs `action` on the focused item, if there is one. */
function focusedEntry(action: (entry: Entry) => Promise<void>): void {
  const entry = pane.focused;
  if (entry) {
    void action(entry);
  }
}

function openMenu(): void {
  const element = scroller.value;
  const row = element?.querySelector<HTMLElement>(`#${rowId(pane.selection.cursor)}`) ?? element;
  if (!row) {
    return;
  }
  const box = row.getBoundingClientRect();
  row.dispatchEvent(
    new MouseEvent('contextmenu', {
      bubbles: true,
      cancelable: true,
      clientX: box.left + 24,
      clientY: box.top + box.height / 2,
    }),
  );
}

const commandContext: PaneCommandContext = {
  pane,
  step,
  quickLook: () => useQuickLook().show(props.paneId),
  openFocused: () => {
    const entry = pane.focused;
    if (entry?.kind === 'directory') {
      void pane.open(entry.path);
    } else if (entry) {
      useArchives().browse(pane, entry);
    }
  },
  createArchive: () => useArchives().startCreate(pane),
  batchRename: () => useBatchRename().open(selectedEntries.value, pane.location),
  permissions: () => {
    const entry = pane.focused;
    if (entry) {
      usePermissions().open(entry);
    }
  },
  checksum: () => {
    const entry = pane.focused;
    if (!entry) {
      return;
    }
    if (entry.kind === 'directory') {
      notices.show('Checksums are for files, not folders');
    } else if (pane.selectedPaths.length > 1) {
      notices.show('Pick one file to see its checksum');
    } else {
      useLayout().showChecksum(entry.path);
    }
  },
  extract: () => void useArchives().extract(pane),
  openTerminal: () => void launching.openTerminal(pane.location),
  switchPane: () => workspace.switchPane(),
  focusPane: (id) => workspace.focusPane(id),
  focusFilter: () => emit('focusFilter'),
  openMenu,
  rename: () => void operations.rename(pane),
  create: (kind) => void operations.create(pane, kind),
  createInOther: () => void operations.create(otherPane(), 'folder'),
  remove: () => void operations.remove(pane),
  toOtherPane: (mode) => void transfers.toOtherPane(pane, otherPane(), mode),
  duplicate: () => void transfers.duplicate(pane),
  toClipboard: (mode) => void transfers.toClipboard(pane, mode),
  paste: () => void transfers.paste(pane),
  copyText: (what) => {
    const entry = pane.focused;
    const text = what === 'folder' ? pane.location : what === 'name' ? entry?.name : entry?.path;
    if (text) {
      void navigator.clipboard?.writeText(text).catch(() => {});
    }
  },
  openWith: () => void launching.openWith(selectedEntries.value),
  edit: () => focusedEntry(launching.edit),
  reveal: () => focusedEntry(launching.reveal),
  openEntry,
  toggleHidden: () => workspace.toggleHidden(),
  editPath: () => emit('editPath'),
  openInPane: (id, path) => {
    if (path) {
      void usePane(id).open(path);
      workspace.focusPane(id);
    }
  },
};

const contexts = computed(() => new Set(['pane', pane.view]));

/** The commands whose time to the screen is measured. */
function measuredKind(command: string): LatencyKind | null {
  if (command === 'cursor.next' || command === 'cursor.previous' || command.startsWith('extend.')) {
    return 'arrow';
  }
  return command === 'select.all' ? 'select-all' : null;
}

function onKeydown(event: KeyboardEvent): void {
  if (event.isComposing) {
    return;
  }
  if (activeDrag.value && event.key === 'Escape') {
    event.preventDefault();
    onPointerCancel();
    return;
  }
  const chord = chordFromEvent(event);
  const id = chord ? resolve(paneKeymap, chord, contexts.value) : null;
  const command = id ? paneCommandById.get(id) : undefined;
  if (command) {
    event.preventDefault();
    const kind = measuredKind(command.id);
    if (kind) {
      markInput(kind, event);
    }
    const before = pane.selection;
    command.run(commandContext);
    if (kind) {
      // A key that changes nothing paints nothing new, so it isn't timed.
      if (pane.selection === before) {
        cancelInput(kind);
      } else {
        void markPainted(kind);
      }
    }
    return;
  }
  const plain = !event.ctrlKey && !event.altKey && !event.metaKey;
  if (plain && isTypeAheadKey(event.key) && pane.typeToSelect(event.key, event.timeStamp)) {
    event.preventDefault();
  }
}

function rowIndexAt(target: EventTarget | null): number | null {
  const row = target instanceof Element ? target.closest<HTMLElement>('[data-index]') : null;
  const index = row ? Number(row.dataset.index) : Number.NaN;
  return Number.isInteger(index) ? index : null;
}

/** A pointer press on a row that may turn into a drag. */
interface Press {
  x: number;
  y: number;
  index: number;
  pointerId: number;
  /** Whether the pressed row was part of the selection, which a drag from it then carries. */
  inSelection: boolean;
  /**
   * The click a release makes when no drag followed: a plain press on a
   * selected row selects it alone, and Ctrl and Shift pick as a click does.
   * Null when the press already picked its row.
   */
  onRelease: ClickOptions | null;
}

let press: Press | null = null;

/** Whether a press is on a folder's chevron, which opens or closes the folder and does nothing else. */
const onDisclosure = (target: EventTarget | null) => target instanceof Element && target.closest('[data-disclosure]') !== null;

function onPointerDown(event: PointerEvent): void {
  if (isHistoryButton(event)) {
    return;
  }
  workspace.activate(props.paneId);
  scroller.value?.focus({ preventScroll: true });
  const index = rowIndexAt(event.target);
  if (index === null) {
    return;
  }
  if (onDisclosure(event.target)) {
    const entry = pane.visible[index];
    if (event.button === 0 && entry) {
      void pane.toggleExpanded(entry.path);
    }
    return;
  }
  const path = pane.paths[index];
  const alreadySelected = path !== undefined && pane.selectedPaths.includes(path);
  if (event.button === 0) {
    const plain = !event.shiftKey && !event.ctrlKey;
    // A plain press on a row outside the selection picks it at once. Ctrl and
    // Shift pick only as a click, on a release with no drag, so a drag with
    // them held carries the row pressed: Ctrl to copy it, Shift to move it.
    if (plain && !alreadySelected) {
      pane.select((sel, paths) => clickRow(sel, paths, index));
    }
    press = {
      x: event.clientX,
      y: event.clientY,
      index,
      pointerId: event.pointerId,
      inSelection: alreadySelected,
      onRelease: plain ? (alreadySelected ? {} : null) : { shift: event.shiftKey, ctrl: event.ctrlKey },
    };
    holdTextSelection();
    // The window follows the pointer, so a quick flick out of the list still starts a drag.
    window.addEventListener('pointermove', onPointerMove);
    window.addEventListener('pointerup', onPointerUp);
    window.addEventListener('pointercancel', onPointerCancel);
  } else if (event.button === 2 && !alreadySelected) {
    // A right click on a row outside the selection selects that row first.
    pane.select((sel, paths) => clickRow(sel, paths, index));
  }
}

const folderOf = (id: PaneId) => usePane(id).location;
const otherPane = () => usePane(props.paneId === 'left' ? 'right' : 'left');
const modifiersOf = (event: PointerEvent) => ({ ctrl: event.ctrlKey, alt: event.altKey, shift: event.shiftKey });

function endDrag(): void {
  if (press && scroller.value?.hasPointerCapture(press.pointerId)) {
    scroller.value.releasePointerCapture(press.pointerId);
  }
  press = null;
  activeDrag.value = null;
  window.removeEventListener('pointermove', onPointerMove);
  window.removeEventListener('pointerup', onPointerUp);
  window.removeEventListener('pointercancel', onPointerCancel);
}

/** Hands the drag to the desktop once the pointer leaves the window. */
function dragOutOfWindow(paths: readonly string[]): void {
  endDrag();
  if (!inDesktopApp() || paths.some((path) => path.startsWith(SYNTHETIC_ROOT))) {
    notices.show('Only real files can be dragged to other apps.');
    return;
  }
  void startDrag({ item: [...paths], icon: dragImage(paths.length) }, (result) => {
    notices.show(result.result === 'Dropped' ? `Dragged ${itemCount(paths.length)} to another app` : 'Drag out cancelled');
  }).catch(() => {
    notices.show('Dragging out of Phyle failed.', 'error');
  });
}

function onPointerMove(event: PointerEvent): void {
  if (!press || event.pointerId !== press.pointerId) {
    return;
  }
  const drag = activeDrag.value;
  if (!drag) {
    if (!passedDragThreshold(press.x, press.y, event.clientX, event.clientY)) {
      return;
    }
    scroller.value?.setPointerCapture(event.pointerId);
    // A drag from a row outside the selection carries that row alone.
    const pressed = press;
    if (!pressed.inSelection) {
      pane.select((sel, paths) => clickRow(sel, paths, pressed.index));
    }
  }
  const paths = drag?.paths ?? pane.selectedPaths;
  const outside =
    event.clientX < 0 || event.clientY < 0 || event.clientX >= window.innerWidth || event.clientY >= window.innerHeight;
  if (outside) {
    dragOutOfWindow(paths);
    return;
  }
  const group = groupTargetAt(event.clientX, event.clientY);
  const target = group ? null : dropTargetAt(event.clientX, event.clientY, paths, folderOf);
  activeDrag.value = {
    paths,
    source: props.paneId,
    x: event.clientX,
    y: event.clientY,
    target,
    group,
    mode: target ? dragMode(paths, target.folder, modifiersOf(event)) : 'copy',
  };
}

function onPointerUp(event: PointerEvent): void {
  if (!press || event.pointerId !== press.pointerId) {
    return;
  }
  const drag = activeDrag.value;
  const pressed = press;
  endDrag();
  if (drag) {
    // A drop happens only on a release over a folder that takes it.
    if (drag.group) {
      const items = selectedEntries.value;
      if (items.length === drag.paths.length && items.every((entry, index) => entry.path === drag.paths[index])) {
        void library.dropFavorites(items, drag.group.id, drag.group.index);
      } else {
        notices.show('The selection changed. Drag the items again.', 'error');
      }
    } else if (drag.target) {
      void transfers.drop(drag.paths, drag.target.folder, modifiersOf(event), pane.visible);
    } else {
      notices.show('Drag cancelled: nothing moved');
    }
  } else if (pressed.onRelease) {
    const click = pressed.onRelease;
    pane.select((sel, paths) => clickRow(sel, paths, pressed.index, click));
  }
}

function onPointerCancel(): void {
  if (activeDrag.value) {
    notices.show('Drag cancelled: nothing moved');
  }
  endDrag();
}

function onDoubleClick(event: MouseEvent): void {
  const index = rowIndexAt(event.target);
  if (index !== null && !onDisclosure(event.target)) {
    pane.select((sel, paths) => moveCursor(sel, paths, index));
    openEntry();
  }
}

/** Which menu a right click opens: an item's, or the folder's for its empty space. */
const menuKind = ref<'entry' | 'background' | 'column'>('entry');
// Capture the row itself. Focus can be elsewhere by the time the menu closes.
const menuFolder = ref<string | null>(null);
const newItems = computed(() => menuFolder.value ? creationKinds(menuFolder.value) : []);
/** The command picked in the menu, run once the menu has closed. */
const shortcutEntries = computed<readonly ListedItem[]>(() => menuKind.value === 'entry'
  ? selectedEntries.value
  : [{ path: menuFolder.value ?? pane.location, kind: 'directory' }]);
const favoriteChange = computed(() => library.menuChange(shortcutEntries.value, workspace.home));
let afterMenu: string | FavoriteChange | (() => Promise<void>) | null = null;

function pickApp(pick: OpenWithPick): void {
  const entries = selectedEntries.value;
  afterMenu = () => launching.openWith(entries, { pick });
}

function pickCommand(id: string): void {
  if (id.startsWith('add-to:')) {
    const items = shortcutEntries.value;
    afterMenu = async () => {
      const group = id.slice('add-to:'.length) || await library.addGroup();
      if (group) {
        await library.dropFavorites(items, group);
      }
    };
    return;
  }
  afterMenu = id === 'favorite' ? favoriteChange.value : id;
}

function onContextMenu(event: MouseEvent): void {
  const target = event.target instanceof Element ? event.target : null;
  const folder = target?.closest<HTMLElement>('[data-folder]')?.dataset.path;
  menuFolder.value = null;
  if (target?.closest('[data-child-columns]')) {
    // Child columns have independent selections and no pane commands.
    const multiple = target.closest('[data-multiple] [aria-selected=true]');
    if (!folder || multiple || !creationKinds(folder).length) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    menuKind.value = 'column';
    menuFolder.value = folder;
    return;
  }
  menuKind.value = rowIndexAt(event.target) === null ? 'background' : 'entry';
  if (menuKind.value === 'background') {
    menuFolder.value = pane.location;
  } else if (folder && pane.selectedPaths.length <= 1) {
    menuFolder.value = folder;
  }
}

// The menu holds focus while it's open, so focus returns to the list, and the
// picked command runs, only once it has closed. A dialog it opens then keeps focus.
function onMenuCloseAutoFocus(event: Event): void {
  event.preventDefault();
  const id = afterMenu;
  const folder = menuKind.value === 'background' ? null : menuFolder.value;
  afterMenu = null;
  requestAnimationFrame(() => {
    scroller.value?.focus({ preventScroll: true });
    if (typeof id === 'function') {
      void id();
      return;
    }
    if (id && typeof id !== 'string') {
      void library.changeFavorites(id);
      return;
    }
    if (folder && (id === 'entry.new-folder' || id === 'entry.new-file')) {
      void operations.create(pane, id === 'entry.new-folder' ? 'folder' : 'file', { folder });
      return;
    }
    if (id?.startsWith('tool:')) {
      const tool = settings.settings.customTools.find((each) => each.id === id.slice('tool:'.length));
      if (tool && isActive.value) {
        void launching.runTool(tool, selectedEntries.value, pane.location);
      }
      return;
    }
    if (id?.startsWith('tag:')) {
      const color = id.slice('tag:'.length);
      void library.setTag(pane.selectedPaths, color === '' ? null : color);
      return;
    }
    const command = id ? paneCommandById.get(id) : undefined;
    if (command) {
      command.run(commandContext);
    } else if (id) {
      appCommandById.get(id)?.run(appCommandContext());
    }
  });
}

let resize: ResizeObserver | null = null;
let stopFocus: (() => void) | null = null;
let stopCommands: (() => void) | null = null;

onMounted(() => {
  const element = scroller.value;
  if (!element) {
    return;
  }
  viewportHeight.value = element.clientHeight;
  viewportWidth.value = element.clientWidth;
  resize = new ResizeObserver(() => {
    viewportHeight.value = element.clientHeight;
    viewportWidth.value = element.clientWidth;
  });
  resize.observe(element);
  stopFocus = workspace.registerFocus(props.paneId, () => element.focus({ preventScroll: true }));
  stopCommands = workspace.registerCommands(props.paneId, commandContext);
});

onBeforeUnmount(() => {
  endDrag();
  resize?.disconnect();
  stopFocus?.();
  stopCommands?.();
});
</script>

<template>
  <ContextMenuRoot>
    <ContextMenuTrigger
      as="div"
      class="relative flex min-h-0 flex-1 flex-col"
      :style="{
        '--col-size': `${widths.size}px`,
        '--col-modified': `${widths.modified}px`,
      }"
      @contextmenu.capture="onContextMenu"
    >
      <ListHeader
        v-if="pane.view === 'list'"
        :pane-id="paneId"
        :widths="widths"
        :style="{ width: `${viewportWidth}px` }"
        :sort-key="pane.sortKey"
        :sort-direction="pane.sortDirection"
        @sort="(key: SortKey) => pane.setSort(key)"
      />
      <!-- In column view the pane's own list is the first column, with the folders picked in it to its right. -->
      <div class="flex min-h-0 flex-1">
        <div
          ref="scroller"
          tabindex="0"
          role="listbox"
          :data-pane="paneId"
          aria-multiselectable="true"
          :aria-label="pane.location || 'Folder'"
          :aria-activedescendant="activeDescendant"
          class="min-h-0 overflow-y-auto outline-none"
          :class="[dropsHere ? 'bg-bg-subtle' : '', isColumns ? 'w-64 shrink-0' : 'flex-1']"
          :style="{ '--row-height': `${ROW_HEIGHT}px` }"
          @scroll.passive="onScroll"
          @keydown="onKeydown"
          @focus="workspace.activate(paneId)"
          @pointerdown="onPointerDown"
          @dblclick="onDoubleClick"
        >
          <div
            class="relative"
            :style="{ height: `${window_.totalHeight}px` }"
          >
            <!-- The ".." row opens the parent folder on a double click, and takes drops. -->
            <div
              v-if="parentFolder !== null"
              class="flex h-(--row-height) items-center gap-2 px-3 text-base text-fg-muted select-none"
              :class="dropFolder === parentFolder ? 'bg-elevated outline-2 -outline-offset-2 outline-accent' : ''"
              :data-path="parentFolder"
              data-folder=""
              title="Parent folder (Backspace)"
              @dblclick.stop="pane.goParent()"
            >
              <!-- The rows' chevron column, so its icon lines up with theirs. -->
              <span
                class="w-4 shrink-0"
                aria-hidden="true"
              />
              <LucideIcon
                :icon="ICONS['folder-up']"
                class="text-fg-faint"
                data-icon="folder-up"
              />
              ..
            </div>
            <div
              v-if="isGrid"
              class="absolute inset-x-0 top-0 flex flex-wrap content-start px-(--grid-padding) pt-(--grid-padding)"
              :style="{
                transform: `translateY(${window_.offsetTop}px)`,
                gap: `${CARD.gap}px`,
                '--grid-padding': `${CARD.padding}px`,
              }"
            >
              <FileCard
                v-for="row in rows"
                :key="row.entry.path"
                :entry="row.entry"
                :index="row.index"
                :row-id="rowId(row.index)"
                :selected="row.selected"
                :focused="row.focused"
                :active="isActive"
                :drop-target="dropFolder === row.entry.path"
                :width="grid.cardWidth"
                :height="CARD.height"
              />
            </div>
            <div
              v-else
              class="absolute inset-x-0 top-0"
              :style="{ transform: `translateY(${window_.offsetTop}px)` }"
            >
              <FileRow
                v-for="row in rows"
                :key="row.entry.path"
                :entry="row.entry"
                :index="row.index"
                :row-id="rowId(row.index)"
                :selected="row.selected"
                :focused="row.focused"
                :active="isActive"
                :striped="row.striped"
                :compact="isColumns"
                :widths="widths"
                :outline="pane.view === 'list'"
                :level="row.level"
                :expanded="row.expanded"
                :in-folder="row.inFolder"
                :drop-target="dropFolder === row.entry.path"
              />
            </div>
          </div>
          <div
            v-if="pane.loading && pane.visible.length === 0"
            class="flex flex-col"
            aria-hidden="true"
          >
            <div
              v-for="line in SKELETON_ROWS"
              :key="line"
              class="flex h-(--row-height) items-center gap-2 px-3"
            >
              <span
                class="h-3 rounded-sm bg-elevated"
                :style="{ width: `${30 + ((line * 37) % 45)}%` }"
              />
            </div>
          </div>
          <span
            v-if="pane.loading"
            class="sr-only"
            role="status"
          >Loading folder</span>
        </div>
        <ChildColumns
          v-if="isColumns"
          :pane-id="paneId"
        />
      </div>
      <div
        v-if="emptyText"
        class="pointer-events-none absolute inset-x-0 top-12 flex flex-col items-center gap-3 px-4 text-center text-sm"
      >
        <p :class="pane.error ? 'text-danger' : 'text-fg-faint'">
          {{ emptyText }}
        </p>
        <button
          v-if="pane.denied && !pane.loading"
          type="button"
          class="pointer-events-auto h-7 rounded-md border border-line px-3 text-sm text-fg outline-none hover:bg-elevated focus-visible:border-accent"
          @click="pane.openAsAdministrator()"
        >
          Open with sudo
        </button>
        <button
          v-if="pane.untrusted && !pane.loading"
          type="button"
          class="pointer-events-auto h-7 rounded-md border border-line px-3 text-sm text-fg outline-none hover:bg-elevated focus-visible:border-accent"
          @click="pane.trustServerKey()"
        >
          Trust server key…
        </button>
        <button
          v-if="pane.signInNeeded && !pane.loading"
          type="button"
          class="pointer-events-auto h-7 rounded-md border border-line px-3 text-sm text-fg outline-none hover:bg-elevated focus-visible:border-accent"
          @click="pane.signIn()"
        >
          Sign in…
        </button>
      </div>
    </ContextMenuTrigger>
    <FileMenu
      :kind="menuKind"
      :folder="pane.location"
      :new-items="newItems"
      :entry="menuKind === 'entry' ? pane.focused : null"
      :entries="menuKind === 'entry' ? selectedEntries : []"
      :favorite-action="favoriteChange?.action"
      :shortcut-paths="shortcutEntries.map((each) => each.path)"
      @run="pickCommand"
      @open-with="pickApp"
      @close-auto-focus="onMenuCloseAutoFocus"
    />
  </ContextMenuRoot>
</template>
