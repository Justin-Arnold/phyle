/**
 * Finding text in a PDF: the matches of a query across every page's text,
 * and moving between them.
 *
 * A page's text is its text items joined in order, with a line break after
 * an item that ends a line, so a match can run across items. Each match is
 * kept as the parts of the items it covers. The items are the ones pdf.js
 * gives for the page, in the same order as the spans of its text layer, so a
 * part says which span to highlight and where.
 */

/** One text item of a page, as pdf.js gives it. */
export interface TextPiece {
  readonly str: string;
  /** True when a line break follows the item. */
  readonly hasEOL?: boolean;
}

/** The part of one text item that a match covers, as offsets into the item's text. */
export interface MatchPart {
  /** The item's index on its page. */
  readonly item: number;
  readonly start: number;
  readonly end: number;
}

export interface PdfMatch {
  /** The page, counted from 0. */
  readonly page: number;
  readonly parts: readonly MatchPart[];
}

/** A stretch of an item to highlight. `current` marks the match moved to. */
export interface ItemHighlight {
  readonly start: number;
  readonly end: number;
  readonly current: boolean;
}

/** A piece of an item's text, highlighted or not. */
export interface TextSegment {
  readonly text: string;
  readonly mark: 'none' | 'match' | 'current';
}

/** Characters with a meaning in a regular expression, escaped to match themselves. */
const SPECIAL = /[\\^$.*+?()[\]{}|/]/g;

/**
 * The expression a query searches with: the query's words in order, any run
 * of white space between them matching any run in the text, ignoring case.
 * Null for a query with nothing but white space.
 */
function queryPattern(query: string): RegExp | null {
  const words = query.trim().split(/\s+/u).filter((word) => word !== '');
  if (words.length === 0) {
    return null;
  }
  return new RegExp(words.map((word) => word.replace(SPECIAL, '\\$&')).join('\\s+'), 'giu');
}

/** The matches of `query` on one page, in reading order. */
export function pageMatches(items: readonly TextPiece[], query: string, page: number): PdfMatch[] {
  const pattern = queryPattern(query);
  return pattern ? matchesOnPage(items, pattern, page) : [];
}

function matchesOnPage(items: readonly TextPiece[], pattern: RegExp, page: number): PdfMatch[] {
  // Where each item starts in the page's joined text.
  const starts: number[] = [];
  let text = '';
  for (const item of items) {
    starts.push(text.length);
    text += item.hasEOL ? `${item.str}\n` : item.str;
  }
  const found: PdfMatch[] = [];
  for (const result of text.matchAll(pattern)) {
    const start = result.index;
    const end = start + result[0].length;
    const parts: MatchPart[] = [];
    for (let item = firstItemEndingAfter(starts, items, start); item < items.length; item++) {
      const itemStart = starts[item] ?? 0;
      if (itemStart >= end) {
        break;
      }
      const length = items[item]?.str.length ?? 0;
      const part = { item, start: Math.max(start - itemStart, 0), end: Math.min(end - itemStart, length) };
      if (part.end > part.start) {
        parts.push(part);
      }
    }
    if (parts.length > 0) {
      found.push({ page, parts });
    }
  }
  return found;
}

/** The first item whose text ends after `offset` in the joined text. */
function firstItemEndingAfter(starts: readonly number[], items: readonly TextPiece[], offset: number): number {
  let low = 0;
  let high = items.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    const end = (starts[middle] ?? 0) + (items[middle]?.str.length ?? 0);
    if (end <= offset) {
      low = middle + 1;
    } else {
      high = middle;
    }
  }
  return low;
}

/** The matches of `query` across all pages, page by page. `pages[i]` holds page i's text items. */
export function findMatches(pages: readonly (readonly TextPiece[])[], query: string): PdfMatch[] {
  const pattern = queryPattern(query);
  if (!pattern) {
    return [];
  }
  return pages.flatMap((items, page) => matchesOnPage(items, pattern, page));
}

/**
 * The match to move to from `current`, one step forward or back, wrapping
 * around at either end. With no current match, forward goes to the first and
 * back to the last. Null when there are no matches.
 */
export function stepMatch(current: number | null, count: number, direction: 1 | -1): number | null {
  if (count <= 0) {
    return null;
  }
  if (current === null || current < 0 || current >= count) {
    return direction === 1 ? 0 : count - 1;
  }
  return (current + direction + count) % count;
}

/**
 * The first match on `page` or after it, for a search to start from the
 * page in view. Wraps around to the first match when none comes after.
 * Null when there are no matches.
 */
export function firstMatchFrom(matches: readonly PdfMatch[], page: number): number | null {
  if (matches.length === 0) {
    return null;
  }
  const index = matches.findIndex((match) => match.page >= page);
  return index === -1 ? 0 : index;
}

/** What the match count says: "3 of 17", or "No matches". */
export function matchLabel(current: number | null, count: number): string {
  if (count === 0) {
    return 'No matches';
  }
  return `${(current ?? 0) + 1} of ${count}`;
}

/** The stretches to highlight on `page`, by item, in order, with the current match's marked. */
export function pageHighlights(
  matches: readonly PdfMatch[],
  page: number,
  current: number | null,
): Map<number, ItemHighlight[]> {
  const byItem = new Map<number, ItemHighlight[]>();
  matches.forEach((match, index) => {
    if (match.page !== page) {
      return;
    }
    for (const part of match.parts) {
      const list = byItem.get(part.item) ?? [];
      list.push({ start: part.start, end: part.end, current: index === current });
      byItem.set(part.item, list);
    }
  });
  for (const list of byItem.values()) {
    list.sort((a, b) => a.start - b.start);
  }
  return byItem;
}

/**
 * Splits an item's text into plain and highlighted pieces. Highlights are
 * taken in order; one that overlaps an earlier one starts where that ends.
 */
export function splitForHighlights(text: string, highlights: readonly ItemHighlight[]): TextSegment[] {
  const segments: TextSegment[] = [];
  let at = 0;
  for (const highlight of highlights) {
    const start = Math.max(highlight.start, at);
    const end = Math.min(highlight.end, text.length);
    if (end <= start) {
      continue;
    }
    if (start > at) {
      segments.push({ text: text.slice(at, start), mark: 'none' });
    }
    segments.push({ text: text.slice(start, end), mark: highlight.current ? 'current' : 'match' });
    at = end;
  }
  if (at < text.length) {
    segments.push({ text: text.slice(at), mark: 'none' });
  }
  return segments;
}
