// Which entries of a listing are shown: hidden items only when asked for,
// and only names that hold the filter text.

import type { Entry } from './entry';

/** The fields of an entry that filtering reads. */
export type FilterableEntry = Pick<Entry, 'name' | 'isHidden'>;

export interface FilterOptions {
  /** Show entries the backend marks hidden. */
  readonly showHidden: boolean;
  /** Text the name must hold, ignoring case and surrounding spaces; empty shows everything. */
  readonly query: string;
}

/**
 * The entries to show, in their listing order, as a new array. Folders are
 * filtered like everything else. The query is matched as plain text, never
 * as a pattern.
 */
export function visibleEntries<T extends FilterableEntry>(
  entries: readonly T[],
  options: FilterOptions,
): T[] {
  const matches = nameMatcher(options.query);
  const shown: T[] = [];

  for (const entry of entries) {
    if (entry.isHidden && !options.showHidden) {
      continue;
    }
    if (!matches(entry.name)) {
      continue;
    }
    shown.push(entry);
  }

  return shown;
}

/** Whether a name holds `query`, as `visibleEntries` matches it; an empty query matches every name. */
export function nameMatcher(query: string): (name: string) => boolean {
  const needle = foldForMatching(query.trim());
  return needle === '' ? () => true : (name) => foldForMatching(name).includes(needle);
}

/**
 * Text in the form names and queries are matched in: composed Unicode, so an
 * accented letter typed one way matches a name stored the other, and lowercase.
 */
function foldForMatching(text: string): string {
  return text.normalize('NFC').toLowerCase();
}
