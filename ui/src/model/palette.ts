/** One line in the command palette. */
export interface PaletteItem {
  readonly id: string;
  readonly title: string;
  readonly section: string;
  /** Extra words it can be found by. */
  readonly keywords?: string;
  /** Shortcut labels, such as "Ctrl+A". */
  readonly keys: readonly string[];
  run(): void;
}

/**
 * Something the palette can search: the commands now, files and contents
 * later. `search` shows results as they come and returns a function that
 * stops a search that's no longer wanted.
 */
export interface PaletteSource {
  readonly name: string;
  search(query: string, show: (items: readonly PaletteItem[]) => void): () => void;
}

const words = (text: string) => text.toLowerCase().split(/\s+/).filter(Boolean);

/**
 * The items that hold every word of `query`, best first: titles that start
 * with it, then titles that hold it, then the rest, each in their own order.
 */
export function matchItems(items: readonly PaletteItem[], query: string): PaletteItem[] {
  const wanted = words(query);
  if (wanted.length === 0) {
    return [...items];
  }
  const phrase = query.trim().toLowerCase();
  const ranked: { item: PaletteItem; rank: number; order: number }[] = [];
  items.forEach((item, order) => {
    const title = item.title.toLowerCase();
    const haystack = `${title} ${item.section} ${item.keywords ?? ''} ${item.keys.join(' ')}`.toLowerCase();
    if (!wanted.every((word) => haystack.includes(word))) {
      return;
    }
    const rank = title.startsWith(phrase) ? 0 : title.includes(phrase) ? 1 : 2;
    ranked.push({ item, rank, order });
  });
  return ranked.sort((a, b) => a.rank - b.rank || a.order - b.order).map((entry) => entry.item);
}

/** A source over a fixed list, such as the commands. */
export function listSource(name: string, items: () => readonly PaletteItem[]): PaletteSource {
  return {
    name,
    search(query, show) {
      show(matchItems(items(), query));
      return () => {};
    },
  };
}
