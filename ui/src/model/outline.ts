// List view's rows with each open folder's items right below it, one level
// in, as one flat list the selection and the keys work on unchanged.

import type { Entry } from './entry';
import { nameMatcher, type FilterOptions } from './filter';

export interface Outline<T extends Entry = Entry> {
  /** The rows in order, each open folder's items right after the folder. */
  readonly entries: readonly T[];
  /** Each row's level: 0 for the folder's own items, 1 for an open folder's, and so on. */
  readonly levels: readonly number[];
}

/**
 * Lays out `top`, already sorted, with each open folder's items after it.
 * `childrenOf` gives an open folder's items, already sorted; null while they
 * load, which shows nothing yet; or undefined for a closed folder.
 *
 * Hidden items are left out at every level, with whatever is inside them.
 * With a query, a row stays when its name matches, and an open folder also
 * stays while something inside it does, so a match shows where it is.
 */
export function outline<T extends Entry>(
  top: readonly T[],
  childrenOf: (folder: string) => readonly T[] | null | undefined,
  options: FilterOptions,
): Outline<T> {
  const matches = nameMatcher(options.query);
  const entries: T[] = [];
  const levels: number[] = [];

  function lay(items: readonly T[], level: number): void {
    for (const entry of items) {
      if (entry.isHidden && !options.showHidden) {
        continue;
      }
      const at = entries.length;
      entries.push(entry);
      levels.push(level);
      const children = entry.kind === 'directory' ? childrenOf(entry.path) : undefined;
      if (children) {
        lay(children, level + 1);
      }
      // A row that doesn't match goes again, unless something inside it stayed.
      if (!matches(entry.name) && entries.length === at + 1) {
        entries.pop();
        levels.pop();
      }
    }
  }

  lay(top, 0);
  return { entries, levels };
}
