import { shallowRef } from 'vue';
import { commands } from '@/api/bindings';
import { call } from '@/api/call';
import { canDropInto, dropMode, type DropMode, type DropModifiers } from '@/model/drop';
import { nameOf, parseLocation } from '@/model/paths';
import type { PaneId } from '@/stores/pane';

/** Where a drag would drop: a folder shown in one of the panes, or a place in the sidebar. */
export interface DropTarget {
  readonly pane: PaneId | 'sidebar';
  readonly folder: string;
  readonly label: string;
  /** The sidebar row it's over, as its `data-drop-key` names it, so only that row shows the drop. */
  readonly key?: string;
}

/**
 * The attributes that make an element a place to drop into, outside the
 * panes: the folder, the name the drag's label shows, and a key naming the
 * element, since two sidebar rows can be the same folder.
 */
export const DROP_FOLDER_ATTRIBUTE = 'data-drop-folder';

/**
 * The middle part of a favourite's row, which drops into its folder. The
 * edges above and below it add dragged items to the favourites instead, as
 * dropping between two favourites does in other file managers.
 */
const INTO_ROW = { from: 0.25, to: 0.75 } as const;

/** Whether a point is over the middle of a drop row, rather than its edges. */
function inRowMiddle(row: HTMLElement, y: number): boolean {
  const box = row.getBoundingClientRect();
  const at = (y - box.top) / box.height;
  return at >= INTO_ROW.from && at <= INTO_ROW.to;
}

/** A favourites group in the sidebar, which dropped items are added to. */
export interface GroupTarget {
  readonly id: string;
  /** A heading appends, including when its rows are folded. */
  readonly index: number | null;
  readonly beforeId: string | null;
  readonly name: string;
}

/** A drag in progress, from a pane or from another app. */
export interface DragState {
  readonly paths: readonly string[];
  readonly source: PaneId | 'outside';
  readonly x: number;
  readonly y: number;
  readonly target: DropTarget | null;
  /** Set instead of `target` over a favourites group, when the items can be saved. */
  readonly group?: GroupTarget | null;
  readonly mode: DropMode;
}

/** All shortcut drops share the same insertion points. Only real files can transfer into a folder. */
export function groupTargetAt(x: number, y: number, draggedId?: string): GroupTarget | null {
  const under = document.elementFromPoint(x, y);
  // A file favourite has no transfer target, but its centre still belongs to the row.
  const row = under?.closest<HTMLElement>('[data-favorite-id]');
  if (row && (draggedId ? row.dataset.favoriteId === draggedId : inRowMiddle(row, y))) {
    return null;
  }
  const element = under?.closest<HTMLElement>('[data-favorite-group]');
  const id = element?.dataset.favoriteGroup;
  if (!element || !id) {
    return null;
  }
  const name = element.dataset.groupName ?? id;
  if (under?.closest('header')) {
    return { id, name, index: null, beforeId: null };
  }
  const rows = [...element.querySelectorAll<HTMLElement>('[data-favorite-id]')]
    .filter((item) => item.dataset.favoriteId !== draggedId);
  const aboveMiddle = (item: HTMLElement) => {
    const box = item.getBoundingClientRect();
    return y < box.top + box.height / 2;
  };
  // In the gap between rows the pointer is on the section itself.
  const before = row ? rows.indexOf(row) + (aboveMiddle(row) ? 0 : 1) : rows.findIndex(aboveMiddle);
  return { id, name, index: rows[before] ? before : null, beforeId: rows[before]?.dataset.favoriteId ?? null };
}

export const activeDrag = shallowRef<DragState | null>(null);

/** Whether the dragged items share a device with each folder they've been over. */
const sameDevice = new Map<string, boolean>();
let devicesFor: readonly string[] | null = null;

const isLocal = (path: string) => parseLocation(path)?.kind === 'local';

/**
 * Copy or move for dropping `paths` into `folder` with `modifiers`. Whether
 * they share a device is asked of the backend once per folder while a drag
 * lasts, remote items too. Until it answers, local items are taken to share
 * one and remote ones not, and the drag is updated when the answer comes.
 */
export function dragMode(paths: readonly string[], folder: string, modifiers: DropModifiers): DropMode {
  if (devicesFor !== paths) {
    sameDevice.clear();
    devicesFor = paths;
  }
  const known = sameDevice.get(folder);
  if (known === undefined) {
    sameDevice.set(folder, paths.every(isLocal) && isLocal(folder));
    void call(commands.pathsSameDevice([...paths], folder))
      .then((answer) => {
        sameDevice.set(folder, answer);
        const drag = activeDrag.value;
        if (drag && drag.paths === paths && drag.target?.folder === folder) {
          activeDrag.value = { ...drag, mode: dropMode(modifiers, answer) };
        }
      })
      .catch(() => {});
  }
  return dropMode(modifiers, sameDevice.get(folder) ?? false);
}


/**
 * The folder under a point: a place in the sidebar, a folder row, or else
 * the folder the pane, or the column of column view, under it shows. Null
 * where nothing may be dropped.
 */
export function dropTargetAt(
  x: number,
  y: number,
  paths: readonly string[],
  folderOf: (pane: PaneId) => string,
): DropTarget | null {
  const element = document.elementFromPoint(x, y);
  const place = element?.closest<HTMLElement>(`[${DROP_FOLDER_ATTRIBUTE}]`);
  const placeFolder = place?.dataset.dropFolder;
  if (place && placeFolder) {
    return canDropInto(placeFolder, paths)
      ? { pane: 'sidebar', folder: placeFolder, label: place.dataset.dropLabel || nameOf(placeFolder) || placeFolder, key: place.dataset.dropKey }
      : null;
  }
  // A pane's own list, or one of the columns to its right in column view.
  const area = element?.closest<HTMLElement>('[data-pane], [data-column-pane]');
  const pane = area?.dataset.pane ?? area?.dataset.columnPane;
  if (!element || !area || (pane !== 'left' && pane !== 'right')) {
    return null;
  }
  const row = element.closest<HTMLElement>('[data-folder][data-path]');
  // A file inside a folder open in place drops into that folder.
  const holder = element.closest<HTMLElement>('[data-in-folder]')?.dataset.inFolder;
  const folder = row?.dataset.path ?? holder ?? area.dataset.columnFolder ?? folderOf(pane);
  if (!canDropInto(folder, paths)) {
    return null;
  }
  return { pane, folder, label: nameOf(folder) || folder };
}

/**
 * Keeps a held press from selecting the page's text, until the next release
 * or cancel. Otherwise a drag highlights the text it crosses, and the next
 * press on that highlight starts the webview's own drag of the text, which
 * swallows the release, so that drop never happens.
 */
export function holdTextSelection(): void {
  const block = (event: Event) => event.preventDefault();
  const release = () => {
    window.removeEventListener('selectstart', block, true);
    window.removeEventListener('pointerup', release, true);
    window.removeEventListener('pointercancel', release, true);
  };
  window.addEventListener('selectstart', block, true);
  window.addEventListener('pointerup', release, true);
  window.addEventListener('pointercancel', release, true);
}

/** A small drag image for other apps: the number of items on a badge. */
export function dragImage(count: number): string {
  const canvas = document.createElement('canvas');
  canvas.width = 64;
  canvas.height = 32;
  const context = canvas.getContext('2d');
  if (context) {
    const styles = getComputedStyle(document.documentElement);
    context.fillStyle = styles.getPropertyValue('--palette-accent').trim() || 'gray';
    context.beginPath();
    context.roundRect(0, 0, 64, 32, 8);
    context.fill();
    context.fillStyle = styles.getPropertyValue('--palette-on-accent').trim() || 'black';
    context.font = '600 14px system-ui, sans-serif';
    context.textAlign = 'center';
    context.textBaseline = 'middle';
    context.fillText(count === 1 ? '1 item' : `${count} items`, 32, 16);
  }
  return canvas.toDataURL('image/png');
}
