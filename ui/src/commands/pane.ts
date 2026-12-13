import { createKeymap } from '@/model/keymap';
import {
  clearSelection,
  invertSelection,
  moveBy,
  moveToEnd,
  moveToStart,
  selectAll,
  selectByExtension,
  toggleAndAdvance,
} from '@/model/selection';
import { extensionOf } from '@/model/paths';
import type { SortKey } from '@/model/sorting';
import type { PaneId, PaneStore, ViewMode } from '@/stores/pane';

/** What a pane command can act on. */
export interface PaneCommandContext {
  pane: PaneStore;
  switchPane(): void;
  focusPane(id: PaneId): void;
  focusFilter(): void;
  openMenu(): void;
  /** Renames the focused item. */
  rename(): void;
  /** Makes a new folder or file in this pane's folder. */
  create(kind: 'folder' | 'file'): void;
  /** Makes a new folder in the other pane's folder. */
  createInOther(): void;
  /** Deletes the selection, to the Trash or for good as the settings say. */
  remove(): void;
  /** Copies or moves the selection into the other pane's folder. */
  toOtherPane(mode: 'copy' | 'move'): void;
  /** Copies the focused item here under a new name. */
  duplicate(): void;
  /** Puts the selection on the clipboard, to copy or to move. */
  toClipboard(mode: 'copy' | 'move'): void;
  paste(): void;
  /** Shows the focused item large, in Quick Look. */
  quickLook(): void;
  /** Opens the focused folder, or browses the focused archive as a folder. */
  openFocused(): void;
  /** Shows and changes the focused item's permissions. */
  permissions(): void;
  /** Computes the focused file's checksum in the preview panel, to copy, verify or compare. */
  checksum(): void;
  /** Renames the selected items together, by rules. */
  batchRename(): void;
  /** Packs the selection into a new archive, asking how. */
  createArchive(): void;
  /** Extracts the selected archives beside themselves. */
  extract(): void;
  /** Opens a terminal in the pane's folder. */
  openTerminal(): void;
  /** How far the cursor moves: a line is one row of a list or of a grid's cards, a page what's in view. */
  step(): { line: number; page: number };
  /** Puts the focused item's name or full path, or the folder's path, on the clipboard as text. */
  copyText(what: 'name' | 'path' | 'folder'): void;
  /** Asks which app to open the focused file with. */
  openWith(): void;
  /** Opens the focused item in the editor. */
  edit(): void;
  /** Shows the focused item in the desktop's file manager. */
  reveal(): void;
  openEntry(): void;
  toggleHidden(): void;
  /** Turns the path bar into a field for typing a path. */
  editPath(): void;
  /** Opens `path` in the pane `id`, focusing that pane. */
  openInPane(id: PaneId, path: string): void;
}

export interface PaneCommand {
  readonly id: string;
  readonly title: string;
  readonly keys: readonly string[];
  readonly when?: string;
  run(context: PaneCommandContext): void;
}

const inPane = 'pane';

const move = (id: string, title: string, keys: string[], step: (pane: PaneStore) => void): PaneCommand => ({
  id,
  title,
  keys,
  when: inPane,
  run: ({ pane }) => step(pane),
});

/** A cursor move by one item, one line or one page of the view, extending the selection or not. */
const stepped = (
  id: string,
  title: string,
  keys: string[],
  by: 'item' | 'line' | 'page',
  sign: 1 | -1,
  extend = false,
): PaneCommand => ({
  id,
  title,
  keys,
  when: inPane,
  run: (c) => {
    const distance = by === 'item' ? 1 : c.step()[by];
    c.pane.select((s, l) => moveBy(s, l, sign * distance, { extend }));
  },
});

const viewAs = (view: ViewMode, title: string, keys: string[]): PaneCommand => ({
  id: `view.${view}`,
  title,
  keys,
  when: inPane,
  run: ({ pane }) => pane.setView(view),
});

const sortBy = (key: SortKey, title: string, chord: string): PaneCommand => ({
  id: `sort.${key}`,
  title,
  keys: [chord],
  when: inPane,
  run: ({ pane }) => pane.setSort(key, 'asc'),
});

/** The keyboard commands of a file pane. */
export const paneCommands: readonly PaneCommand[] = [
  stepped('cursor.next', 'Next item', ['ArrowDown'], 'line', 1),
  stepped('cursor.previous', 'Previous item', ['ArrowUp'], 'line', -1),
  stepped('cursor.page-down', 'Page down', ['PageDown'], 'page', 1),
  stepped('cursor.page-up', 'Page up', ['PageUp'], 'page', -1),
  { ...stepped('cursor.right', 'Next card', ['ArrowRight'], 'item', 1), when: 'pane && grid' },
  { ...stepped('cursor.left', 'Previous card', ['ArrowLeft'], 'item', -1), when: 'pane && grid' },
  { id: 'outline.expand', title: 'Expand the folder', keys: ['ArrowRight'], when: 'pane && list', run: ({ pane }) => pane.expandFocused() },
  { id: 'outline.collapse', title: 'Collapse the folder', keys: ['ArrowLeft'], when: 'pane && list', run: ({ pane }) => pane.collapseFocused() },
  move('cursor.first', 'First item', ['Home'], (p) => p.select((s, l) => moveToStart(s, l))),
  move('cursor.last', 'Last item', ['End'], (p) => p.select((s, l) => moveToEnd(s, l))),
  stepped('extend.next', 'Extend selection down', ['Shift+ArrowDown'], 'line', 1, true),
  stepped('extend.previous', 'Extend selection up', ['Shift+ArrowUp'], 'line', -1, true),
  stepped('extend.page-down', 'Extend selection a page down', ['Shift+PageDown'], 'page', 1, true),
  stepped('extend.page-up', 'Extend selection a page up', ['Shift+PageUp'], 'page', -1, true),
  { ...stepped('extend.right', 'Extend selection right', ['Shift+ArrowRight'], 'item', 1, true), when: 'pane && grid' },
  { ...stepped('extend.left', 'Extend selection left', ['Shift+ArrowLeft'], 'item', -1, true), when: 'pane && grid' },
  move('extend.first', 'Extend selection to the first item', ['Shift+Home'], (p) =>
    p.select((s, l) => moveToStart(s, l, { extend: true })),
  ),
  move('extend.last', 'Extend selection to the last item', ['Shift+End'], (p) =>
    p.select((s, l) => moveToEnd(s, l, { extend: true })),
  ),
  move('select.toggle', 'Select and move down', ['Insert'], (p) => p.select((s, l) => toggleAndAdvance(s, l))),
  move('select.all', 'Select all', ['Ctrl+A', 'Num+', '+'], (p) => p.select((s, l) => selectAll(s, l))),
  move('select.none', 'Select none', ['Num-', 'Num/', '-', '/'], (p) => p.select((s) => clearSelection(s))),
  move('select.invert', 'Invert selection', ['Num*', '*'], (p) => p.select((s, l) => invertSelection(s, l))),
  move('select.same-extension', 'Select files with this extension', ['Alt+Num+'], (p) => {
    const name = p.focused?.name;
    if (name !== undefined) {
      p.select((s, l) => selectByExtension(s, filesOnly(p, l), extensionOf(name), 'add'));
    }
  }),
  move('deselect.same-extension', 'Deselect files with this extension', ['Alt+Num-'], (p) => {
    const name = p.focused?.name;
    if (name !== undefined) {
      p.select((s, l) => selectByExtension(s, filesOnly(p, l), extensionOf(name), 'remove'));
    }
  }),
  { id: 'entry.open', title: 'Open', keys: ['Enter'], when: inPane, run: (c) => c.openEntry() },
  move('folder.parent', 'Parent folder', ['Backspace', 'Ctrl+PageUp'], (p) => void p.goParent()),
  move('history.back', 'Back', ['Alt+ArrowLeft', 'Ctrl+['], (p) => void p.goBack()),
  move('history.forward', 'Forward', ['Alt+ArrowRight', 'Ctrl+]'], (p) => void p.goForward()),
  move('folder.refresh', 'Refresh', ['Ctrl+R'], (p) => void p.refresh()),
  { id: 'view.hidden', title: 'Show or hide hidden files', keys: ['Ctrl+.'], when: inPane, run: (c) => c.toggleHidden() },
  viewAs('grid', 'Show as a grid', ['Ctrl+F1']),
  viewAs('list', 'Show as a list', ['Ctrl+F2']),
  viewAs('columns', 'Show as columns', []),
  { id: 'filter.focus', title: 'Search this folder', keys: ['Ctrl+F', 'Ctrl+S', 'Alt+F7'], when: inPane, run: (c) => c.focusFilter() },
  { id: 'pane.switch', title: 'Switch pane', keys: ['Tab'], when: inPane, run: (c) => c.switchPane() },
  move('tab.new', 'New tab', ['Ctrl+T'], (p) => void p.newTab()),
  move('tab.close', 'Close tab', ['Ctrl+W'], (p) => void p.closeTab(p.activeTabId)),
  move('tab.next', 'Next tab', ['Ctrl+Tab'], (p) => p.nextTab()),
  move('tab.previous', 'Previous tab', ['Ctrl+Shift+Tab'], (p) => p.previousTab()),
  move('tab.focused-folder', 'Open the focused folder in a new tab', ['Ctrl+ArrowUp'], (p) => {
    const entry = p.focused;
    if (entry?.kind === 'directory') {
      p.newTab({ path: entry.path });
    }
  }),
  { id: 'path.edit', title: 'Type a path', keys: ['Ctrl+L'], when: inPane, run: (c) => c.editPath() },
  move('folder.root', 'Go to the root folder', ['Ctrl+\\'], (p) => void p.open('/')),
  {
    id: 'folder.open-focused',
    title: 'Open the focused folder or archive',
    keys: ['Ctrl+PageDown'],
    when: inPane,
    run: (c) => c.openFocused(),
  },
  { id: 'entry.create-archive', title: 'Create archive…', keys: [], when: inPane, run: (c) => c.createArchive() },
  { id: 'entry.batch-rename', title: 'Batch rename…', keys: ['Shift+F2'], when: inPane, run: (c) => c.batchRename() },
  { id: 'entry.permissions', title: 'Permissions…', keys: [], when: inPane, run: (c) => c.permissions() },
  { id: 'entry.checksum', title: 'Verify or compare checksum', keys: [], when: inPane, run: (c) => c.checksum() },
  { id: 'entry.extract', title: 'Extract here', keys: [], when: inPane, run: (c) => c.extract() },
  { id: 'folder.terminal', title: 'Open a terminal here', keys: ['Ctrl+`'], when: inPane, run: (c) => c.openTerminal() },
  {
    id: 'pane.left-focused',
    title: 'Open the focused folder in the left pane',
    keys: ['Ctrl+ArrowLeft'],
    when: inPane,
    run: (c) => c.openInPane('left', focusedFolderOr(c.pane)),
  },
  {
    id: 'pane.right-focused',
    title: 'Open the focused folder in the right pane',
    keys: ['Ctrl+ArrowRight'],
    when: inPane,
    run: (c) => c.openInPane('right', focusedFolderOr(c.pane)),
  },
  sortBy('name', 'Sort by name', 'Ctrl+F3'),
  sortBy('extension', 'Sort by extension', 'Ctrl+F4'),
  sortBy('modified', 'Sort by date modified', 'Ctrl+F5'),
  sortBy('size', 'Sort by size', 'Ctrl+F6'),
  sortBy('none', 'Unsorted', 'Ctrl+F7'),
  move('sort.reverse', 'Reverse the sort order', [], (p) =>
    p.setSort(p.sortKey, p.sortDirection === 'asc' ? 'desc' : 'asc'),
  ),
  { id: 'menu.open', title: 'Menu for the selection', keys: ['Shift+F10', 'ContextMenu'], when: inPane, run: (c) => c.openMenu() },
  { id: 'entry.rename', title: 'Rename', keys: ['F2', 'Shift+F6', 'Ctrl+M'], when: inPane, run: (c) => c.rename() },
  { id: 'entry.new-folder', title: 'New folder', keys: ['F7'], when: inPane, run: (c) => c.create('folder') },
  {
    id: 'entry.new-folder-other',
    title: 'New folder in the other pane',
    keys: ['Shift+F7'],
    when: inPane,
    run: (c) => c.createInOther(),
  },
  { id: 'entry.new-file', title: 'New file', keys: [], when: inPane, run: (c) => c.create('file') },
  { id: 'entry.delete', title: 'Delete', keys: ['Delete', 'F8'], when: inPane, run: (c) => c.remove() },
  { id: 'entry.copy-other', title: 'Copy to the other pane', keys: ['F5'], when: inPane, run: (c) => c.toOtherPane('copy') },
  { id: 'entry.move-other', title: 'Move to the other pane', keys: ['F6'], when: inPane, run: (c) => c.toOtherPane('move') },
  { id: 'entry.duplicate', title: 'Copy here under a new name', keys: ['Shift+F5'], when: inPane, run: (c) => c.duplicate() },
  { id: 'clipboard.copy', title: 'Copy', keys: ['Ctrl+C', 'Ctrl+Insert'], when: inPane, run: (c) => c.toClipboard('copy') },
  { id: 'clipboard.cut', title: 'Cut', keys: ['Ctrl+X'], when: inPane, run: (c) => c.toClipboard('move') },
  { id: 'clipboard.paste', title: 'Paste', keys: ['Ctrl+V', 'Shift+Insert'], when: inPane, run: (c) => c.paste() },
  { id: 'clipboard.name', title: 'Copy the name', keys: ['Ctrl+Enter'], when: inPane, run: (c) => c.copyText('name') },
  {
    id: 'clipboard.path',
    title: 'Copy the full path',
    keys: ['Ctrl+Shift+Enter'],
    when: inPane,
    run: (c) => c.copyText('path'),
  },
  { id: 'clipboard.folder-path', title: 'Copy the folder’s path', keys: [], when: inPane, run: (c) => c.copyText('folder') },
  { id: 'entry.open-with', title: 'Open with…', keys: [], when: inPane, run: (c) => c.openWith() },
  { id: 'entry.edit', title: 'Edit', keys: ['F4'], when: inPane, run: (c) => c.edit() },
  { id: 'entry.quick-look', title: 'Quick Look', keys: ['Space'], when: inPane, run: (c) => c.quickLook() },
  { id: 'entry.reveal', title: 'Show in the file manager', keys: [], when: inPane, run: (c) => c.reveal() },
];

/** The focused folder, or else the folder the pane shows. */
function focusedFolderOr(pane: PaneStore): string {
  const entry = pane.focused;
  return entry?.kind === 'directory' ? entry.path : pane.location;
}

// The paths of the files among `paths`, so extension selection never picks a folder.
function filesOnly(pane: PaneStore, paths: readonly string[]): readonly string[] {
  const folders = new Set(pane.visible.filter((entry) => entry.kind === 'directory').map((entry) => entry.path));
  return paths.filter((path) => !folders.has(path));
}

/** Where a pane command is listed in the palette, by the start of its id. */
export function paneCommandSection(id: string): string {
  const area = id.split('.')[0] ?? '';
  const sections: Record<string, string> = {
    cursor: 'Moving',
    extend: 'Selection',
    select: 'Selection',
    deselect: 'Selection',
    entry: 'Files',
    clipboard: 'Files',
    menu: 'Files',
    folder: 'Going places',
    history: 'Going places',
    filter: 'View',
    view: 'View',
    sort: 'View',
    pane: 'Window',
    tab: 'Tabs',
    path: 'Going places',
  };
  return sections[area] ?? 'Other';
}

/** Commands not worth listing in the palette: they only move the cursor. */
export const unlistedPaneCommands = (id: string) => id.startsWith('cursor.') || id.startsWith('extend.');

const created = createKeymap(paneCommands.map(({ id, keys, when }) => ({ command: id, keys, when })));

export const paneKeymap = created.keymap;
export const paneKeymapConflicts = created.conflicts;
export const paneCommandById: ReadonlyMap<string, PaneCommand> = new Map(paneCommands.map((command) => [command.id, command]));
