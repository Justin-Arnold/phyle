// The undo and redo history of file operations on local files. Each function
// returns a new history and leaves the one it was given as it was.
//
// A store records an operation once it has run, and on undo or redo runs the
// action it gets back. It keeps the new history only once that action has
// run, so a failed undo leaves the history as it was.

import type {
  BatchItem_Deserialize,
  BatchReport_Serialize,
  Disposal,
  ItemReport_Serialize,
  Symlinks,
} from '../api/bindings';
import { nameOf, parseLocation } from './paths';

/** How many operations the history keeps; the oldest are dropped past this. */
export const UNDO_LIMIT = 50;

/**
 * An operation that has run, as a store records it: the items it sent to the
 * backend and, for a batch, the backend's report. Without a report every item
 * counts as completed.
 */
export type DoneOperation =
  | { readonly kind: 'move'; readonly items: readonly BatchItem_Deserialize[]; readonly report?: BatchReport_Serialize }
  | { readonly kind: 'copy'; readonly items: readonly BatchItem_Deserialize[]; readonly report?: BatchReport_Serialize }
  | { readonly kind: 'rename'; readonly from: string; readonly to: string }
  | {
      readonly kind: 'delete';
      readonly disposal: Disposal;
      readonly paths: readonly string[];
      readonly report?: BatchReport_Serialize;
    };

/** One item that went from one path to another. */
export interface Relocation {
  readonly from: string;
  readonly to: string;
  readonly symlinkMode?: Symlinks;
}

/** What one entry of the history can undo and redo. */
export type HistoryEntry =
  | {
      readonly kind: 'move' | 'rename';
      readonly items: readonly Relocation[];
      /** The reports of the items a partly failed batch didn't complete. */
      readonly pending: readonly ItemReport_Serialize[];
    }
  | {
      readonly kind: 'copy';
      readonly items: readonly Relocation[];
      /** Where copies replaced an existing item. Undo leaves these, since what they replaced is gone. */
      readonly overwritten: readonly string[];
      readonly pending: readonly ItemReport_Serialize[];
    }
  | {
      readonly kind: 'delete';
      /** The items' paths before they went to the Trash. */
      readonly paths: readonly string[];
      readonly pending: readonly ItemReport_Serialize[];
    };

/**
 * What to run to undo or redo an entry:
 * - `move`: `commands.itemsMove(items, …)`;
 * - `trash`: `commands.itemsDelete(paths, 'trash', …)`;
 * - `restore`: `commands.itemsRestore(paths)`, which takes the paths the items had before the Trash.
 */
export type HistoryAction =
  | { readonly kind: 'move'; readonly items: BatchItem_Deserialize[] }
  | { readonly kind: 'trash'; readonly paths: string[] }
  | { readonly kind: 'restore'; readonly paths: string[] };

export interface UndoHistory {
  /** What can be undone, oldest first; the last is undone next. */
  readonly undo: readonly HistoryEntry[];
  /** What can be redone; the last is redone next. */
  readonly redo: readonly HistoryEntry[];
}

export interface HistoryStep {
  readonly state: UndoHistory;
  /** What to run. */
  readonly inverse: HistoryAction;
}

export const emptyUndoHistory: UndoHistory = { undo: [], redo: [] };

/**
 * The history after `operation` ran, with the redo list cleared. Only the
 * items a partly failed batch completed are kept; the rest stay in the
 * entry's `pending`. Copies that replaced an existing item are left out of
 * what undo does and listed in `overwritten`. Returns `history` itself for an
 * operation that leaves nothing to undo: a permanent delete, one that touches
 * a path that isn't local, or one where no item completed.
 */
export function historyRecord(history: UndoHistory, operation: DoneOperation): UndoHistory {
  const entry = entryFor(operation);
  if (entry === null) {
    return history;
  }
  return { undo: capped([...history.undo, entry]), redo: [] };
}

/** The history after undoing its newest entry, and what to run to undo it; null when there is nothing to undo. */
export function historyUndo(history: UndoHistory): HistoryStep | null {
  const entry = history.undo.at(-1);
  if (entry === undefined) {
    return null;
  }

  return {
    state: { undo: history.undo.slice(0, -1), redo: [...history.redo, entry] },
    inverse: undoAction(entry),
  };
}

/**
 * The history after redoing the entry undone last, and what to run to redo
 * it; null when there is nothing to redo. A delete is redone only while
 * `deleteMode` is still `trash`.
 */
export function historyRedo(history: UndoHistory, deleteMode: Disposal): HistoryStep | null {
  const entry = history.redo.at(-1);
  if (entry === undefined || !canRedoEntry(entry, deleteMode)) {
    return null;
  }

  return {
    state: { undo: capped([...history.undo, entry]), redo: history.redo.slice(0, -1) },
    inverse: redoAction(entry),
  };
}

export function canUndo(history: UndoHistory): boolean {
  return history.undo.length > 0;
}

export function canRedo(history: UndoHistory, deleteMode: Disposal): boolean {
  const entry = history.redo.at(-1);
  return entry !== undefined && canRedoEntry(entry, deleteMode);
}

/** The Undo menu item and toast text, such as "Undo Move of 3 items"; plain "Undo" when there is nothing to undo. */
export function undoLabel(history: UndoHistory): string {
  const entry = history.undo.at(-1);
  return entry === undefined ? 'Undo' : `Undo ${describe(entry)}`;
}

/** The Redo menu item and toast text, such as "Redo Rename"; plain "Redo" when nothing can be redone. */
export function redoLabel(history: UndoHistory, deleteMode: Disposal): string {
  const entry = history.redo.at(-1);
  return entry === undefined || !canRedoEntry(entry, deleteMode) ? 'Redo' : `Redo ${describe(entry)}`;
}

const VERBS: Record<HistoryEntry['kind'], string> = {
  move: 'Move',
  rename: 'Rename',
  copy: 'Copy',
  delete: 'Delete',
};

/** "Rename", or the verb and what it acted on: "Move of “a.txt”", "Copy of 3 items". */
function describe(entry: HistoryEntry): string {
  const verb = VERBS[entry.kind];
  if (entry.kind === 'rename') {
    return verb;
  }

  const paths = entry.kind === 'delete' ? entry.paths : entry.items.map((item) => item.from);
  const [only] = paths;
  return paths.length === 1 && only !== undefined ? `${verb} of “${nameOf(only)}”` : `${verb} of ${paths.length} items`;
}

/** Undo moves items back, sends copies to the Trash and brings deleted items back from it. */
function undoAction(entry: HistoryEntry): HistoryAction {
  switch (entry.kind) {
    case 'move':
    case 'rename':
      return { kind: 'move', items: entry.items.map((item) => ({ from: item.to, to: item.from })) };
    case 'copy':
      return { kind: 'trash', paths: entry.items.map((item) => item.to) };
    case 'delete':
      return { kind: 'restore', paths: entry.paths.slice() };
  }
}

/** Redo moves items again, brings trashed copies back and sends deleted items to the Trash again. */
function redoAction(entry: HistoryEntry): HistoryAction {
  switch (entry.kind) {
    case 'move':
    case 'rename':
      return { kind: 'move', items: entry.items.map(batchItem) };
    case 'copy':
      return { kind: 'restore', paths: entry.items.map((item) => item.to) };
    case 'delete':
      return { kind: 'trash', paths: entry.paths.slice() };
  }
}

function canRedoEntry(entry: HistoryEntry, deleteMode: Disposal): boolean {
  return entry.kind !== 'delete' || deleteMode === 'trash';
}

/** The entry for an operation, or null when it leaves nothing to undo. */
function entryFor(operation: DoneOperation): HistoryEntry | null {
  switch (operation.kind) {
    case 'rename':
      if (!allLocal([operation.from, operation.to])) {
        return null;
      }
      return { kind: 'rename', items: [{ from: operation.from, to: operation.to }], pending: [] };

    case 'move':
    case 'copy': {
      if (!allLocal(operation.items.flatMap((item) => [item.from, item.to]))) {
        return null;
      }

      const { completed, pending } = splitByReport(operation.items, operation.report);
      const done = completed.map(({ item, report }): { relocation: Relocation; overwrite: boolean } => ({
        relocation: relocation(item, report?.to ?? item.to),
        overwrite: item.overwrite === true,
      }));

      if (operation.kind === 'move') {
        const items = done.map((each) => each.relocation);
        return items.length === 0 ? null : { kind: 'move', items, pending };
      }

      const items = done.filter((each) => !each.overwrite).map((each) => each.relocation);
      const overwritten = done.filter((each) => each.overwrite).map((each) => each.relocation.to);
      return items.length === 0 ? null : { kind: 'copy', items, overwritten, pending };
    }

    case 'delete': {
      if (operation.disposal !== 'trash' || !allLocal(operation.paths)) {
        return null;
      }

      const { completed, pending } = splitByReport(
        operation.paths.map((path) => ({ from: path, to: null })),
        operation.report,
      );
      const paths = completed.map(({ item }) => item.from);
      return paths.length === 0 ? null : { kind: 'delete', paths, pending };
    }
  }
}

/**
 * Splits a batch's items by its report: those that completed, each with its
 * own report, and the reports of the rest. With no report every item
 * completed; an item the report leaves out counts as not started.
 */
function splitByReport<Item extends { readonly from: string; readonly to: string | null }>(
  items: readonly Item[],
  report: BatchReport_Serialize | undefined,
): { completed: { item: Item; report: ItemReport_Serialize | null }[]; pending: ItemReport_Serialize[] } {
  if (report === undefined) {
    return { completed: items.map((item) => ({ item, report: null })), pending: [] };
  }

  const reports = new Map(report.items.map((itemReport) => [itemReport.index, itemReport]));
  const completed: { item: Item; report: ItemReport_Serialize | null }[] = [];
  const pending: ItemReport_Serialize[] = [];

  items.forEach((item, index) => {
    const itemReport = reports.get(index) ?? {
      index,
      from: item.from,
      to: item.to,
      status: 'notStarted',
      affected: false,
      errors: [],
    };
    if (itemReport.status === 'completed') {
      completed.push({ item, report: itemReport });
    } else {
      pending.push(itemReport);
    }
  });

  return { completed, pending };
}

function relocation(item: BatchItem_Deserialize, to: string): Relocation {
  return item.symlinkMode === undefined ? { from: item.from, to } : { from: item.from, to, symlinkMode: item.symlinkMode };
}

/** A relocation to send again. It never overwrites: anything now at its destination arrived since. */
function batchItem(item: Relocation): BatchItem_Deserialize {
  return item.symlinkMode === undefined
    ? { from: item.from, to: item.to }
    : { from: item.from, to: item.to, symlinkMode: item.symlinkMode };
}

function allLocal(paths: readonly string[]): boolean {
  return paths.every((path) => parseLocation(path)?.kind === 'local');
}

function capped(entries: readonly HistoryEntry[]): readonly HistoryEntry[] {
  return entries.length > UNDO_LIMIT ? entries.slice(entries.length - UNDO_LIMIT) : entries;
}
