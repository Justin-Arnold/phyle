// The arithmetic behind virtualised lists and grids whose rows all have the
// same height: which items to render for a scroll position, and where to
// scroll to bring an item into view. All lengths are in CSS pixels and are
// measured from the top of the first row.

export interface ListWindowInput {
  readonly scrollTop: number;
  readonly viewportHeight: number;
  readonly rowHeight: number;
  /** How many rows the list has. */
  readonly count: number;
  /** Extra rows to render above and below the visible ones. */
  readonly overscan: number;
}

/** The rows to render: `start` up to but not including `end`. */
export interface ListWindow {
  readonly start: number;
  readonly end: number;
  /** How far down the first rendered row sits. */
  readonly offsetTop: number;
  /** The height of the whole list. */
  readonly totalHeight: number;
}

export interface GridLayoutInput {
  /** The width the grid has, padding included. */
  readonly width: number;
  readonly minCardWidth: number;
  /** The space between neighbouring cards. */
  readonly gap: number;
  /** The space on the left and on the right of the cards. */
  readonly padding: number;
}

export interface GridLayout {
  /** How many cards fit side by side; at least 1. */
  readonly columns: number;
  /** Each card's width, so the columns and gaps fill the width between the paddings. */
  readonly cardWidth: number;
}

export interface GridWindowInput {
  readonly scrollTop: number;
  readonly viewportHeight: number;
  /** The distance from one row's top to the next one's: a card's height plus the gap. */
  readonly rowHeight: number;
  /** How many items the grid has. */
  readonly count: number;
  readonly columns: number;
  /** Extra rows to render above and below the visible ones. */
  readonly overscanRows: number;
}

/** The items to render, `start` up to but not including `end`, and the rows they fill. */
export interface GridWindow {
  readonly start: number;
  readonly end: number;
  readonly startRow: number;
  readonly endRow: number;
  /** How far down the first rendered row sits. */
  readonly offsetTop: number;
  /** The height of all the rows. */
  readonly totalHeight: number;
}

export interface RevealInput {
  /** The row to bring into view. */
  readonly index: number;
  readonly scrollTop: number;
  readonly viewportHeight: number;
  readonly rowHeight: number;
  /** How many rows the list has. */
  readonly count: number;
}

export interface GridRevealInput {
  /** The item to bring into view. */
  readonly index: number;
  readonly scrollTop: number;
  readonly viewportHeight: number;
  readonly rowHeight: number;
  /** How many items the grid has. */
  readonly count: number;
  readonly columns: number;
}

/**
 * The rows of a list to render at `scrollTop`. A scroll position past either
 * end is treated as that end, and an empty list renders nothing.
 */
export function listWindow(input: ListWindowInput): ListWindow {
  const rowHeight = positive(input.rowHeight);
  const count = wholeCount(input.count);
  const totalHeight = count * rowHeight;
  if (count === 0 || rowHeight === 0) {
    return { start: 0, end: 0, offsetTop: 0, totalHeight };
  }

  const viewportHeight = positive(input.viewportHeight);
  const overscan = wholeCount(input.overscan);
  const scrollTop = clamp(positive(input.scrollTop), 0, Math.max(0, totalHeight - viewportHeight));

  const firstVisible = Math.min(count - 1, Math.floor(scrollTop / rowHeight));
  const endVisible = Math.ceil((scrollTop + viewportHeight) / rowHeight);
  const start = Math.max(0, firstVisible - overscan);
  const end = Math.min(count, endVisible + overscan);

  return { start, end, offsetTop: start * rowHeight, totalHeight };
}

/** How many cards of at least `minCardWidth` fit across `width`, and how wide each is. */
export function gridLayout(input: GridLayoutInput): GridLayout {
  const gap = positive(input.gap);
  const minCardWidth = positive(input.minCardWidth);
  const innerWidth = Math.max(0, positive(input.width) - 2 * positive(input.padding));

  const pitch = minCardWidth + gap;
  // The small allowance keeps an exact fit from losing a column to rounding.
  const fitting = pitch > 0 ? Math.floor((innerWidth + gap) / pitch + 1e-9) : 1;
  const columns = Math.max(1, fitting);
  const cardWidth = Math.max(0, (innerWidth - gap * (columns - 1)) / columns);

  return { columns, cardWidth };
}

/** The items of a grid to render at `scrollTop`, worked out a row at a time. */
export function gridWindow(input: GridWindowInput): GridWindow {
  const columns = Math.max(1, wholeCount(input.columns));
  const count = wholeCount(input.count);
  const rows = listWindow({
    scrollTop: input.scrollTop,
    viewportHeight: input.viewportHeight,
    rowHeight: input.rowHeight,
    count: Math.ceil(count / columns),
    overscan: input.overscanRows,
  });

  return {
    start: rows.start * columns,
    end: Math.min(count, rows.end * columns),
    startRow: rows.start,
    endRow: rows.end,
    offsetTop: rows.offsetTop,
    totalHeight: rows.totalHeight,
  };
}

/**
 * The `scrollTop` that brings row `index` fully into view while scrolling as
 * little as possible: the row lands on the top edge when it is above the
 * view and on the bottom edge when it is below. A row taller than the view
 * lands on the top edge. Null when the row is already fully visible, when
 * scrolling can't show more of it, or when there is no such row.
 */
export function scrollToReveal(input: RevealInput): number | null {
  const rowHeight = positive(input.rowHeight);
  const count = wholeCount(input.count);
  const index = Math.floor(input.index);
  if (!Number.isFinite(index) || index < 0 || index >= count || rowHeight === 0) {
    return null;
  }

  const viewportHeight = positive(input.viewportHeight);
  const scrollTop = positive(input.scrollTop);
  const rowTop = index * rowHeight;
  const rowBottom = rowTop + rowHeight;

  let target: number;
  if (rowTop < scrollTop) {
    target = rowTop;
  } else if (rowBottom > scrollTop + viewportHeight) {
    target = Math.min(rowTop, rowBottom - viewportHeight);
  } else {
    return null;
  }

  const maxScrollTop = Math.max(0, count * rowHeight - viewportHeight);
  target = clamp(target, 0, maxScrollTop);
  return target === scrollTop ? null : target;
}

/** Like `scrollToReveal`, for the row of a grid that holds item `index`. */
export function gridScrollToReveal(input: GridRevealInput): number | null {
  const columns = Math.max(1, wholeCount(input.columns));
  const count = wholeCount(input.count);
  const index = Math.floor(input.index);
  if (!Number.isFinite(index) || index < 0 || index >= count) {
    return null;
  }

  return scrollToReveal({
    index: Math.floor(index / columns),
    scrollTop: input.scrollTop,
    viewportHeight: input.viewportHeight,
    rowHeight: input.rowHeight,
    count: Math.ceil(count / columns),
  });
}

/** `value` when it is a finite positive number, else 0. */
function positive(value: number): number {
  return Number.isFinite(value) && value > 0 ? value : 0;
}

/** `value` rounded down to a whole count, or 0 when it isn't a finite positive number. */
function wholeCount(value: number): number {
  return Math.floor(positive(value));
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}
