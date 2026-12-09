/**
 * Selection in one file list: the focused row (the cursor), the row a Shift
 * range starts from (the anchor), and the paths picked explicitly.
 *
 * Every function takes the list as it is shown, sorted and filtered, as an
 * array of paths, and returns a new Selection without changing its input.
 * When nothing would change, the same Selection comes back, so a store can
 * skip the update.
 */

/** The selection in one file list. */
export interface Selection {
  /** Index of the focused row, or -1 when the list is empty. */
  readonly cursor: number;
  /** Index a Shift range starts from, or null when none is set. */
  readonly anchor: number | null;
  /** Paths selected explicitly. When empty, the focused row counts as the selection. */
  readonly picked: ReadonlySet<string>;
}

export interface MoveOptions {
  /** Select the range from the anchor to the new cursor, as Shift does. */
  readonly extend?: boolean;
}

export interface PageOptions extends MoveOptions {
  /** How many rows a page moves. */
  readonly pageSize?: number;
}

export interface ClickOptions {
  /** Pick the range from the anchor to the clicked row. */
  readonly shift?: boolean;
  /** Toggle the clicked row and keep the other picks. With shift, add the range to them. */
  readonly ctrl?: boolean;
}

/** Whether selectByExtension adds the matching files or removes them. */
export type ExtensionMode = 'add' | 'remove';

/** How many rows Page Up and Page Down move by default. */
export const PAGE_SIZE = 12;

/** One shared empty set, so clearing allocates nothing. */
const nothingPicked: ReadonlySet<string> = new Set();

/** A selection with the cursor on `focus` if it's in the list, else on the first row. */
export function createSelection(paths: readonly string[], focus?: string): Selection {
  const focusIndex = focus === undefined ? -1 : paths.indexOf(focus);
  const cursor = focusIndex >= 0 ? focusIndex : clampIndex(0, paths.length);
  return { cursor, anchor: null, picked: nothingPicked };
}

/** The path of the focused row, or null when the list is empty. */
export function focusedPath(sel: Selection, paths: readonly string[]): string | null {
  return paths[sel.cursor] ?? null;
}

/**
 * The paths an action works on: the picked paths in list order, or else the
 * focused path, or else nothing.
 */
export function effectiveSelection(sel: Selection, paths: readonly string[]): string[] {
  if (sel.picked.size > 0) {
    return paths.filter((path) => sel.picked.has(path));
  }
  const focused = focusedPath(sel, paths);
  return focused === null ? [] : [focused];
}

/**
 * Moves the cursor to `to`, clamped to the list. With `extend`, picks the
 * range from the anchor to the new cursor, setting the anchor to the old
 * cursor if there was none. Without it, clears the picks and the anchor.
 */
export function moveCursor(
  sel: Selection,
  paths: readonly string[],
  to: number,
  options: MoveOptions = {},
): Selection {
  const cursor = clampIndex(to, paths.length);
  if (cursor < 0 || !options.extend) {
    if (cursor === sel.cursor && sel.anchor === null && sel.picked.size === 0) {
      return sel;
    }
    return { cursor, anchor: null, picked: nothingPicked };
  }
  const anchor = rangeStart(sel, paths.length, cursor);
  return { cursor, anchor, picked: pickRange(paths, anchor, cursor) };
}

/** Moves the cursor by `delta` rows; see moveCursor. */
export function moveBy(
  sel: Selection,
  paths: readonly string[],
  delta: number,
  options: MoveOptions = {},
): Selection {
  return moveCursor(sel, paths, sel.cursor + delta, options);
}

/** Moves the cursor up one page, PAGE_SIZE rows unless `pageSize` says otherwise. */
export function pageUp(sel: Selection, paths: readonly string[], options: PageOptions = {}): Selection {
  return moveBy(sel, paths, -(options.pageSize ?? PAGE_SIZE), options);
}

/** Moves the cursor down one page, PAGE_SIZE rows unless `pageSize` says otherwise. */
export function pageDown(sel: Selection, paths: readonly string[], options: PageOptions = {}): Selection {
  return moveBy(sel, paths, options.pageSize ?? PAGE_SIZE, options);
}

/** Moves the cursor to the first row; see moveCursor. */
export function moveToStart(sel: Selection, paths: readonly string[], options: MoveOptions = {}): Selection {
  return moveCursor(sel, paths, 0, options);
}

/** Moves the cursor to the last row; see moveCursor. */
export function moveToEnd(sel: Selection, paths: readonly string[], options: MoveOptions = {}): Selection {
  return moveCursor(sel, paths, paths.length - 1, options);
}

/**
 * A click on the row at `index`. A plain click picks only that row; Shift
 * picks the range from the anchor; Ctrl toggles the row and keeps the rest;
 * Ctrl+Shift adds the range to the picks. The cursor moves to the row, and
 * the anchor follows plain and Ctrl clicks. A click where there's no row
 * changes nothing.
 */
export function clickRow(
  sel: Selection,
  paths: readonly string[],
  index: number,
  options: ClickOptions = {},
): Selection {
  const path = paths[index];
  if (path === undefined) {
    return sel;
  }
  if (options.shift) {
    const anchor = rangeStart(sel, paths.length, index);
    const picked = pickRange(paths, anchor, index);
    if (options.ctrl) {
      for (const kept of sel.picked) {
        picked.add(kept);
      }
    }
    return { cursor: index, anchor, picked };
  }
  if (options.ctrl) {
    // With nothing picked, the focused row is what shows as selected, so a
    // Ctrl click adds to it rather than dropping it.
    const focused = paths[sel.cursor];
    const shown = sel.picked.size === 0 && focused !== undefined ? new Set([focused]) : sel.picked;
    return { cursor: index, anchor: index, picked: toggled(shown, path) };
  }
  return { cursor: index, anchor: index, picked: new Set([path]) };
}

/**
 * The Insert key: toggles the focused row's pick, moves the anchor there and
 * the cursor down one row (staying put on the last row).
 */
export function toggleAndAdvance(sel: Selection, paths: readonly string[]): Selection {
  const path = paths[sel.cursor];
  if (path === undefined) {
    return sel;
  }
  return {
    cursor: clampIndex(sel.cursor + 1, paths.length),
    anchor: sel.cursor,
    picked: toggled(sel.picked, path),
  };
}

/** Picks every row; the cursor and anchor stay. */
export function selectAll(sel: Selection, paths: readonly string[]): Selection {
  return { ...sel, picked: paths.length > 0 ? new Set(paths) : nothingPicked };
}

/** Clears the picks and the anchor; the cursor stays. */
export function clearSelection(sel: Selection): Selection {
  if (sel.picked.size === 0 && sel.anchor === null) {
    return sel;
  }
  return { cursor: sel.cursor, anchor: null, picked: nothingPicked };
}

/**
 * Picks every row that isn't picked and unpicks the rest. It works on the
 * picks alone: with nothing picked, every row ends up picked, the focused
 * one included.
 */
export function invertSelection(sel: Selection, paths: readonly string[]): Selection {
  const picked = new Set<string>();
  for (const path of paths) {
    if (!sel.picked.has(path)) {
      picked.add(path);
    }
  }
  return { ...sel, picked };
}

/**
 * Adds or removes every path whose name has the extension `ext`, compared
 * case-insensitively; `ext` may start with a dot. It can't tell files from
 * folders, so pass only the paths that may match. An empty `ext` changes
 * nothing.
 */
export function selectByExtension(
  sel: Selection,
  paths: readonly string[],
  ext: string,
  mode: ExtensionMode,
): Selection {
  const wanted = ext.replace(/^\./, '').toLowerCase();
  if (wanted === '') {
    return sel;
  }
  const picked = new Set(sel.picked);
  for (const path of paths) {
    if (extensionOf(nameOf(path)).toLowerCase() !== wanted) {
      continue;
    }
    if (mode === 'add') {
      picked.add(path);
    } else {
      picked.delete(path);
    }
  }
  return { ...sel, picked };
}

/**
 * Carries the selection over to a new list after a re-sort, filter, refresh
 * or reload. The cursor stays on its path if it's still there, or else on
 * the same index, clamped; picks that are gone are dropped; the anchor stays
 * on its path or becomes null.
 */
export function reconcileSelection(
  sel: Selection,
  oldPaths: readonly string[],
  newPaths: readonly string[],
): Selection {
  const cursorIndex = newIndexOf(oldPaths[sel.cursor], sel.cursor, newPaths);
  const cursor = cursorIndex >= 0 ? cursorIndex : clampIndex(sel.cursor, newPaths.length);
  const anchorIndex = sel.anchor === null ? -1 : newIndexOf(oldPaths[sel.anchor], sel.anchor, newPaths);
  const anchor = anchorIndex >= 0 ? anchorIndex : null;
  const picked = keepPresent(sel.picked, newPaths);
  if (cursor === sel.cursor && anchor === sel.anchor && picked === sel.picked) {
    return sel;
  }
  return { cursor, anchor, picked };
}

/** `index` clamped to the rows of a list of `length`, or -1 for an empty list. */
function clampIndex(index: number, length: number): number {
  if (length === 0) {
    return -1;
  }
  return Math.min(Math.max(index, 0), length - 1);
}

/** Where a range starts: the anchor, else the cursor, else `fallback`, clamped to the list. */
function rangeStart(sel: Selection, length: number, fallback: number): number {
  const start = sel.anchor ?? (sel.cursor >= 0 ? sel.cursor : fallback);
  return clampIndex(start, length);
}

/** The paths from index `from` to `to`, inclusive, in either direction. */
function pickRange(paths: readonly string[], from: number, to: number): Set<string> {
  return new Set(paths.slice(Math.min(from, to), Math.max(from, to) + 1));
}

/** A copy of `picked` with `path` added if it was missing, or removed if it was there. */
function toggled(picked: ReadonlySet<string>, path: string): Set<string> {
  const next = new Set(picked);
  if (next.has(path)) {
    next.delete(path);
  } else {
    next.add(path);
  }
  return next;
}

/** The index of `path` in `paths`, trying `hint` first; -1 when it's missing. */
function newIndexOf(path: string | undefined, hint: number, paths: readonly string[]): number {
  if (path === undefined) {
    return -1;
  }
  return paths[hint] === path ? hint : paths.indexOf(path);
}

/** The picks that are still in `paths`; the same set when none are gone. */
function keepPresent(picked: ReadonlySet<string>, paths: readonly string[]): ReadonlySet<string> {
  if (picked.size === 0) {
    return picked;
  }
  const kept = new Set<string>();
  for (const path of paths) {
    if (picked.has(path)) {
      kept.add(path);
    }
  }
  return kept.size === picked.size ? picked : kept;
}

/** The last part of a path, ignoring trailing slashes. */
function nameOf(path: string): string {
  const trimmed = path.replace(/\/+$/, '');
  return trimmed.slice(trimmed.lastIndexOf('/') + 1);
}

/** The text after a name's last dot, or '' when there's none or the only dot leads the name. */
function extensionOf(name: string): string {
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1) : '';
}
