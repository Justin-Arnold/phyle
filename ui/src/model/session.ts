// The new interface's session, as kept under the backend key `ui:session`:
// every pane's tabs, hidden panes included, the layout and the saved
// workspaces. Panes are a list, so a session can hold more than two. Reading
// a session never throws. Anything missing or invalid is replaced with its
// default or dropped, and every pane always ends up with at least one tab.

import { HISTORY_LIMIT, historyStart, type History } from './history';
import type { SortDirection, SortKey } from './sorting';
import { TAB_LIMIT } from './tabs';

export type ViewMode = 'list' | 'grid' | 'columns';

export interface TabSession {
  readonly path: string;
  readonly view: ViewMode;
  readonly sortKey: SortKey;
  readonly sortDirection: SortDirection;
  readonly history: History;
}

export interface PaneSession {
  readonly tabs: readonly TabSession[];
  readonly active: number;
}

/** How the shown panes sit: in a row, or one above the other. */
export type PaneArrangement = 'side-by-side' | 'stacked';

export interface LayoutSession {
  readonly sidebarVisible: boolean;
  readonly sidebarWidth: number;
  readonly previewVisible: boolean;
  readonly previewWidth: number;
  /** How many panes are shown, counting from the first. The others keep their tabs, hidden. */
  readonly shownPanes: number;
  readonly arrangement: PaneArrangement;
  /** The first pane's share of the space as a percent, when two are shown. */
  readonly split: number;
}

export interface Workspace {
  readonly id: string;
  readonly name: string;
  readonly panes: readonly PaneSession[];
  /** The active pane's index in `panes`. */
  readonly activePane: number;
  readonly createdAt: number;
  readonly updatedAt: number;
}

export interface Session {
  readonly version: 1;
  /** The panes in order, hidden ones included, within PANE_LIMITS. */
  readonly panes: readonly PaneSession[];
  /** The active pane's index in `panes`; always a shown pane. */
  readonly activePane: number;
  readonly layout: LayoutSession;
  readonly workspaces: readonly Workspace[];
  readonly activeWorkspace: string | null;
}

/** The most tabs a pane keeps, the most workspaces, and the longest workspace name. */
export const SESSION_LIMITS = {
  tabs: TAB_LIMIT,
  workspaces: 32,
  workspaceName: 80,
} as const;

/**
 * How many panes a session keeps. With at least two, a pane that's hidden
 * while one is shown keeps its tabs.
 */
export const PANE_LIMITS = { min: 2, max: 4 } as const;

/** The sidebar and preview widths in pixels, and the split between the panes as a percent. */
export const LAYOUT_LIMITS = {
  sidebarWidth: { min: 280, max: 420, initial: 310 },
  previewWidth: { min: 340, max: 560, initial: 340 },
  split: { min: 28, max: 72, initial: 48 },
} as const;

export const defaultLayout: LayoutSession = {
  sidebarVisible: true,
  sidebarWidth: LAYOUT_LIMITS.sidebarWidth.initial,
  previewVisible: true,
  previewWidth: LAYOUT_LIMITS.previewWidth.initial,
  shownPanes: 2,
  arrangement: 'side-by-side',
  split: LAYOUT_LIMITS.split.initial,
};

const ARRANGEMENTS: readonly PaneArrangement[] = ['side-by-side', 'stacked'];
const VIEW_MODES: readonly ViewMode[] = ['list', 'grid', 'columns'];
const SORT_KEYS: readonly SortKey[] = ['name', 'extension', 'size', 'modified', 'none'];
const SORT_DIRECTIONS: readonly SortDirection[] = ['asc', 'desc'];

/** A session with two panes of one tab at `home`, the default layout and no workspaces. */
export function defaultSession(home: string): Session {
  return {
    version: 1,
    panes: [singleTabPane(home), singleTabPane(home)],
    activePane: 0,
    layout: defaultLayout,
    workspaces: [],
    activeWorkspace: null,
  };
}

/**
 * A session from whatever was saved under `ui:session`. Missing or invalid
 * parts are filled with defaults or dropped; an empty pane gets one tab at
 * `home`. The saved `version` isn't checked.
 */
export function readSession(saved: unknown, home: string): Session {
  const fields = asFields(saved);
  const panes = readPanes(fields.panes, home);
  const layout = readLayout(fields.layout, panes.length);
  const workspaces = readWorkspaces(fields.workspaces, home);
  return {
    version: 1,
    panes,
    activePane: readActivePane(fields.activePane, layout.shownPanes),
    layout,
    workspaces,
    activeWorkspace: readActiveWorkspace(fields.activeWorkspace, workspaces),
  };
}

/**
 * The session the current interface saved in the webview's `phyle.settings`,
 * carried over once when the new interface has none. `raw` is that key's
 * parsed object or its JSON text; anything unreadable gives the defaults. A
 * pane without saved tabs opens at its saved `leftPath` or `rightPath`, then
 * at `home`. The current interface doesn't save which pane was active, so the
 * left one is.
 */
export function sessionFromCurrentUi(raw: unknown, home: string): Session {
  const fields = asFields(typeof raw === 'string' ? parseJson(raw) : raw);
  const workspaces = readWorkspaces(listOf(fields.workspaces).map(workspaceFromCurrentUi), home);
  return {
    version: 1,
    panes: [paneFromCurrentUi(fields, 'left', home), paneFromCurrentUi(fields, 'right', home)],
    activePane: 0,
    layout: readLayout(
      {
        sidebarVisible: fields.sidebarVisible,
        sidebarWidth: fields.sidebarWidth,
        previewVisible: fields.previewPanelVisible,
        previewWidth: fields.previewPanelWidth,
        split: fields.paneSplitPercent,
      },
      2,
    ),
    workspaces,
    activeWorkspace: readActiveWorkspace(fields.activeWorkspaceId, workspaces),
  };
}

type Fields = Record<string, unknown>;

/** `value` if it is a plain object, or an empty one. */
function asFields(value: unknown): Fields {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Fields) : {};
}

function listOf(value: unknown): readonly unknown[] {
  return Array.isArray(value) ? value : [];
}

/** A path is any non-empty string; whether it exists isn't checked here. */
function isPath(value: unknown): value is string {
  return typeof value === 'string' && value !== '';
}

function oneOf<T extends string>(value: unknown, allowed: readonly T[], fallback: T): T {
  return typeof value === 'string' && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/** A number clamped to its limits, or the initial value for anything that isn't a finite number. */
function within(value: unknown, limits: { min: number; max: number; initial: number }): number {
  return typeof value === 'number' && Number.isFinite(value) ? clamp(value, limits.min, limits.max) : limits.initial;
}

function integerOr(value: unknown, fallback: number): number {
  return Number.isInteger(value) ? (value as number) : fallback;
}

function parseJson(text: string): unknown {
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return null;
  }
}

/**
 * The items of `list` that `read` accepts, and where the item at `index` now
 * is among them. When that item was dropped, the index is that of the next
 * item kept. The index isn't clamped to the items.
 */
function readList<T>(list: unknown, index: number, read: (value: unknown) => T | null): { items: T[]; index: number } {
  const items: T[] = [];
  let before = 0;
  listOf(list).forEach((value, position) => {
    const item = read(value);
    if (item !== null) {
      items.push(item);
      if (position < index) {
        before += 1;
      }
    }
  });
  return { items, index: before };
}

function singleTab(path: string): TabSession {
  return { path, view: 'list', sortKey: 'name', sortDirection: 'asc', history: historyStart(path) };
}

function singleTabPane(path: string): PaneSession {
  return { tabs: [singleTab(path)], active: 0 };
}

/** A tab, or null when it has no path. */
function readTab(value: unknown): TabSession | null {
  const fields = asFields(value);
  if (!isPath(fields.path)) {
    return null;
  }
  return {
    path: fields.path,
    view: oneOf(fields.view, VIEW_MODES, 'list'),
    sortKey: oneOf(fields.sortKey, SORT_KEYS, 'name'),
    sortDirection: oneOf(fields.sortDirection, SORT_DIRECTIONS, 'asc'),
    history: readHistory(fields.history, fields.path),
  };
}

/**
 * The history of a tab at `path`. Entries that aren't paths are dropped, and
 * a missing index means the newest entry. A history whose current entry isn't
 * `path` becomes one holding only `path`. Past HISTORY_LIMIT the oldest
 * entries go, unless that would drop the current one; then the newest go.
 */
function readHistory(value: unknown, path: string): History {
  const fields = asFields(value);
  const saved = listOf(fields.entries);
  const read = readList(saved, integerOr(fields.index, saved.length - 1), (entry) => (isPath(entry) ? entry : null));
  const index = clamp(read.index, 0, read.items.length - 1);
  if (read.items[index] !== path) {
    return historyStart(path);
  }
  const start = clamp(read.items.length - HISTORY_LIMIT, 0, index);
  return { entries: read.items.slice(start, start + HISTORY_LIMIT), index: index - start };
}

/**
 * A pane's tabs, at most SESSION_LIMITS.tabs of them, with the active one
 * still active when tabs before it are dropped. A pane left without tabs gets
 * one at `fallbackPath`.
 */
function readPane(value: unknown, fallbackPath: string): PaneSession {
  const fields = asFields(value);
  const read = readList(fields.tabs, integerOr(fields.active, 0), readTab);
  const tabs = read.items.slice(0, SESSION_LIMITS.tabs);
  if (tabs.length === 0) {
    return singleTabPane(fallbackPath);
  }
  return { tabs, active: clamp(read.index, 0, tabs.length - 1) };
}

/**
 * The panes in order. Each entry is read as a pane, so one that can't be read
 * becomes a pane at `home` and the others keep their places. Panes past
 * PANE_LIMITS.max are dropped, and a list shorter than PANE_LIMITS.min gets
 * panes at `home` added.
 */
function readPanes(value: unknown, home: string): PaneSession[] {
  const panes = listOf(value)
    .slice(0, PANE_LIMITS.max)
    .map((pane) => readPane(pane, home));
  while (panes.length < PANE_LIMITS.min) {
    panes.push(singleTabPane(home));
  }
  return panes;
}

/** `value` when it is the index of one of the first `count` panes, or the first pane. */
function readActivePane(value: unknown, count: number): number {
  return Number.isInteger(value) && (value as number) >= 0 && (value as number) < count ? (value as number) : 0;
}

/** The layout of a session with `paneCount` panes; at most that many are shown. */
function readLayout(value: unknown, paneCount: number): LayoutSession {
  const fields = asFields(value);
  return {
    sidebarVisible: typeof fields.sidebarVisible === 'boolean' ? fields.sidebarVisible : defaultLayout.sidebarVisible,
    sidebarWidth: within(fields.sidebarWidth, LAYOUT_LIMITS.sidebarWidth),
    previewVisible: typeof fields.previewVisible === 'boolean' ? fields.previewVisible : defaultLayout.previewVisible,
    previewWidth: within(fields.previewWidth, LAYOUT_LIMITS.previewWidth),
    shownPanes: Number.isInteger(fields.shownPanes)
      ? clamp(fields.shownPanes as number, 1, paneCount)
      : Math.min(defaultLayout.shownPanes, paneCount),
    arrangement: oneOf(fields.arrangement, ARRANGEMENTS, defaultLayout.arrangement),
    split: within(fields.split, LAYOUT_LIMITS.split),
  };
}

/** A workspace name on one line, trimmed and cut to SESSION_LIMITS.workspaceName characters. */
function readName(value: unknown): string {
  if (typeof value !== 'string') {
    return '';
  }
  return value.replace(/\s+/g, ' ').trim().slice(0, SESSION_LIMITS.workspaceName).trimEnd();
}

function readTimestamp(value: unknown, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback;
}

/**
 * A workspace, or null when it has no name. One without an id is given
 * `workspace-<n>`, `n` counting from 1 by its place in the list. A missing
 * creation time is 0, and a missing update time is the creation time.
 */
function readWorkspace(value: unknown, position: number, home: string): Workspace | null {
  const fields = asFields(value);
  const name = readName(fields.name);
  if (name === '') {
    return null;
  }
  const panes = readPanes(fields.panes, home);
  const createdAt = readTimestamp(fields.createdAt, 0);
  return {
    id: typeof fields.id === 'string' && fields.id !== '' ? fields.id : `workspace-${position + 1}`,
    name,
    panes,
    activePane: readActivePane(fields.activePane, panes.length),
    createdAt,
    updatedAt: readTimestamp(fields.updatedAt, createdAt),
  };
}

/**
 * The workspaces with a name, at most SESSION_LIMITS.workspaces of them. An
 * id used before gets `-2`, `-3` and so on added until it is unique.
 */
function readWorkspaces(value: unknown, home: string): Workspace[] {
  const workspaces: Workspace[] = [];
  const ids = new Set<string>();
  listOf(value).forEach((item, position) => {
    if (workspaces.length === SESSION_LIMITS.workspaces) {
      return;
    }
    const workspace = readWorkspace(item, position, home);
    if (workspace === null) {
      return;
    }
    let id = workspace.id;
    for (let suffix = 2; ids.has(id); suffix += 1) {
      id = `${workspace.id}-${suffix}`;
    }
    ids.add(id);
    workspaces.push(id === workspace.id ? workspace : { ...workspace, id });
  });
  return workspaces;
}

/** `value` when it is the id of one of `workspaces`, or null. */
function readActiveWorkspace(value: unknown, workspaces: readonly Workspace[]): string | null {
  return typeof value === 'string' && workspaces.some((workspace) => workspace.id === value) ? value : null;
}

// The current interface's format, rewritten in the new one's shape so the
// readers above can clean it.

/** A current-interface tab, `{ path, viewMode, sortKey, sortDirection, history, historyIndex }`. */
function tabFromCurrentUi(value: unknown): unknown {
  const fields = asFields(value);
  return {
    // Saved tabs name the path `path`; the store's live tabs call it `currentPath`.
    path: isPath(fields.path) ? fields.path : fields.currentPath,
    view: fields.viewMode,
    // The current interface calls the modified-time sort `modifiedAt`.
    sortKey: fields.sortKey === 'modifiedAt' ? 'modified' : fields.sortKey,
    sortDirection: fields.sortDirection,
    history: { entries: fields.history, index: fields.historyIndex },
  };
}

/** A current-interface pane, `{ activeIndex, tabs }`. */
function paneFromSaved(value: unknown): unknown {
  const fields = asFields(value);
  return { tabs: listOf(fields.tabs).map(tabFromCurrentUi), active: fields.activeIndex };
}

/** A pane from the top-level `<pane>Tabs`, `<pane>ActiveTabIndex` and `<pane>Path` fields. */
function paneFromCurrentUi(fields: Fields, pane: 'left' | 'right', home: string): PaneSession {
  const path = fields[`${pane}Path`];
  return readPane(
    paneFromSaved({ tabs: fields[`${pane}Tabs`], activeIndex: fields[`${pane}ActiveTabIndex`] }),
    isPath(path) ? path : home,
  );
}

/** A current-interface workspace, `{ id, name, createdAt, updatedAt, activePaneId, left, right }`. */
function workspaceFromCurrentUi(value: unknown): unknown {
  const fields = asFields(value);
  return {
    id: fields.id,
    name: fields.name,
    panes: [paneFromSaved(fields.left), paneFromSaved(fields.right)],
    activePane: fields.activePaneId === 'right' ? 1 : 0,
    createdAt: fields.createdAt,
    updatedAt: fields.updatedAt,
  };
}
