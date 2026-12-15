// The order of entries in a listing. Folders always come first, then files,
// symlinks and other items, whatever the direction; within each group the
// entries are sorted by the chosen key, with ties broken by name.

import type { Entry, EntryKind } from './entry';
import { extensionOf } from './paths';

export type SortKey = 'name' | 'extension' | 'size' | 'modified' | 'none';
export type SortDirection = 'asc' | 'desc';

export const SORT_LABELS: Record<SortKey, string> = {
  name: 'Name',
  extension: 'Extension',
  size: 'Size',
  modified: 'Modified',
  none: 'Unsorted',
};

/** The fields of an entry that sorting reads. */
export type SortableEntry = Pick<Entry, 'name' | 'kind' | 'size' | 'modifiedAt'>;

/** Compares names naturally (`file2` before `file10`), ignoring case and accents. */
const nameCollator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/** Each kind's group; lower groups come first. */
const KIND_GROUP: Readonly<Record<EntryKind, number>> = {
  directory: 0,
  file: 1,
  symlink: 2,
  other: 3,
};

/**
 * Compares two names naturally and case-insensitively. Names the collator
 * finds equal, such as `File` and `file`, fall back to their code units so
 * the order never depends on the input order.
 */
export function compareNames(a: string, b: string): number {
  if (a === b) {
    return 0;
  }
  const order = nameCollator.compare(a, b);
  if (order !== 0) {
    return order;
  }
  return a < b ? -1 : 1;
}

/**
 * Compares two entries for a listing sorted by `key` in `direction`. Negative
 * when `a` comes first. Under `none` entries in the same group compare equal,
 * so a stable sort keeps the listing order.
 */
export function compareEntries(
  a: Readonly<SortableEntry>,
  b: Readonly<SortableEntry>,
  key: SortKey,
  direction: SortDirection,
): number {
  return compareRows(toRow(a, key), toRow(b, key), key, directionSign(direction));
}

/** A new array of `entries` in the order `compareEntries` gives. The input is left as it is. */
export function sortEntries<T extends SortableEntry>(
  entries: readonly T[],
  key: SortKey,
  direction: SortDirection,
): T[] {
  const sign = directionSign(direction);
  const rows = entries.map((entry) => toRow(entry, key));
  // Array.prototype.sort is stable, which `none` relies on.
  rows.sort((a, b) => compareRows(a, b, key, sign));
  return rows.map((row) => row.entry);
}

/**
 * `sorted`, a list `sortEntries` gave, with `added` sorted in: the same order
 * `sortEntries` gives the two together, `added` after `sorted` where the key
 * can't tell them apart. Only `added` is sorted, so a folder arriving in
 * batches isn't sorted again whole for each one.
 */
export function mergeSorted<T extends SortableEntry>(
  sorted: readonly T[],
  added: readonly T[],
  key: SortKey,
  direction: SortDirection,
): T[] {
  const sign = directionSign(direction);
  const incoming = sortEntries(added, key, direction);
  const merged: T[] = [];
  let at = 0;
  let next = 0;
  let current = sorted[0] === undefined ? null : toRow(sorted[0], key);
  let arriving = incoming[0] === undefined ? null : toRow(incoming[0], key);
  while (current !== null && arriving !== null) {
    if (compareRows(current, arriving, key, sign) <= 0) {
      merged.push(current.entry);
      at += 1;
      const following = sorted[at];
      current = following === undefined ? null : toRow(following, key);
    } else {
      merged.push(arriving.entry);
      next += 1;
      const following = incoming[next];
      arriving = following === undefined ? null : toRow(following, key);
    }
  }
  for (; at < sorted.length; at += 1) {
    merged.push(sorted[at] as T);
  }
  for (; next < incoming.length; next += 1) {
    merged.push(incoming[next] as T);
  }
  return merged;
}

/** An entry with what its comparisons read worked out once. */
interface SortRow<T extends SortableEntry> {
  readonly entry: T;
  readonly group: number;
  /** The entry's extension when sorting by extension; `''` otherwise. */
  readonly extension: string;
}

function toRow<T extends SortableEntry>(entry: T, key: SortKey): SortRow<T> {
  return {
    entry,
    group: KIND_GROUP[entry.kind],
    extension: key === 'extension' ? extensionOf(entry.name) : '',
  };
}

function directionSign(direction: SortDirection): 1 | -1 {
  return direction === 'desc' ? -1 : 1;
}

function compareRows<T extends SortableEntry>(
  a: SortRow<T>,
  b: SortRow<T>,
  key: SortKey,
  sign: 1 | -1,
): number {
  if (a.group !== b.group) {
    return a.group - b.group;
  }

  switch (key) {
    case 'none':
      return 0;
    case 'name':
      return sign * compareNames(a.entry.name, b.entry.name);
    case 'extension':
      if (a.extension !== b.extension) {
        return sign * compareNames(a.extension, b.extension);
      }
      break;
    case 'size':
      if (a.entry.size !== b.entry.size) {
        return compareMissingLast(a.entry.size, b.entry.size, sign);
      }
      break;
    case 'modified':
      if (a.entry.modifiedAt !== b.entry.modifiedAt) {
        return compareMissingLast(a.entry.modifiedAt, b.entry.modifiedAt, sign);
      }
      break;
  }

  // Ties are always broken by name in ascending order.
  return compareNames(a.entry.name, b.entry.name);
}

/** Compares two different values, with a missing one last in either direction. */
function compareMissingLast(a: number | null, b: number | null, sign: 1 | -1): number {
  if (a === null) {
    return 1;
  }
  if (b === null) {
    return -1;
  }
  return a < b ? -sign : sign;
}
