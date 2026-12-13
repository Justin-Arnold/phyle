import { describe, expect, it } from 'vitest';
import { gridLayout, gridScrollToReveal, gridWindow, listWindow, scrollToReveal } from './virtualWindow';

describe('listWindow', () => {
  const list = { viewportHeight: 100, rowHeight: 20, count: 1_000, overscan: 0 };

  it('renders the rows in view at the top', () => {
    expect(listWindow({ ...list, scrollTop: 0 })).toEqual({ start: 0, end: 5, offsetTop: 0, totalHeight: 20_000 });
  });

  it('includes rows that are partly in view', () => {
    expect(listWindow({ ...list, scrollTop: 30 })).toEqual({ start: 1, end: 7, offsetTop: 20, totalHeight: 20_000 });
  });

  it('adds overscan rows on both sides', () => {
    expect(listWindow({ ...list, scrollTop: 200, overscan: 3 })).toEqual({
      start: 7,
      end: 18,
      offsetTop: 140,
      totalHeight: 20_000,
    });
  });

  it('clamps the overscan at the top', () => {
    expect(listWindow({ ...list, scrollTop: 20, overscan: 5 })).toEqual({
      start: 0,
      end: 11,
      offsetTop: 0,
      totalHeight: 20_000,
    });
  });

  it('clamps at the bottom, and treats a scroll past the end as the end', () => {
    const atEnd = { start: 992, end: 1_000, offsetTop: 19_840, totalHeight: 20_000 };
    expect(listWindow({ ...list, scrollTop: 19_900, overscan: 3 })).toEqual(atEnd);
    expect(listWindow({ ...list, scrollTop: 50_000, overscan: 3 })).toEqual(atEnd);
  });

  it('treats a negative scroll as the top', () => {
    expect(listWindow({ ...list, scrollTop: -40 })).toEqual({ start: 0, end: 5, offsetTop: 0, totalHeight: 20_000 });
  });

  it('renders nothing for an empty list', () => {
    expect(listWindow({ ...list, count: 0, scrollTop: 100, overscan: 5 })).toEqual({
      start: 0,
      end: 0,
      offsetTop: 0,
      totalHeight: 0,
    });
  });

  it('renders every row when the view is taller than the list', () => {
    expect(listWindow({ ...list, count: 3, viewportHeight: 500, scrollTop: 0, overscan: 5 })).toEqual({
      start: 0,
      end: 3,
      offsetTop: 0,
      totalHeight: 60,
    });
    expect(listWindow({ ...list, count: 3, viewportHeight: 500, scrollTop: 40 })).toEqual({
      start: 0,
      end: 3,
      offsetTop: 0,
      totalHeight: 60,
    });
  });

  it('handles fractional row heights', () => {
    expect(listWindow({ ...list, rowHeight: 22.5, scrollTop: 45 })).toEqual({
      start: 2,
      end: 7,
      offsetTop: 45,
      totalHeight: 22_500,
    });
  });

  it('renders only the overscan when the view has no height', () => {
    expect(listWindow({ ...list, viewportHeight: 0, scrollTop: 100, overscan: 2 })).toEqual({
      start: 3,
      end: 7,
      offsetTop: 60,
      totalHeight: 20_000,
    });
  });

  it('renders nothing for rows with no height, and ignores numbers that are not finite', () => {
    expect(listWindow({ ...list, rowHeight: 0, scrollTop: 0 })).toEqual({ start: 0, end: 0, offsetTop: 0, totalHeight: 0 });
    expect(listWindow({ ...list, scrollTop: Number.NaN, overscan: Number.POSITIVE_INFINITY })).toEqual({
      start: 0,
      end: 5,
      offsetTop: 0,
      totalHeight: 20_000,
    });
  });
});

describe('gridLayout', () => {
  it('fits as many columns as the minimum width allows and widens them to fill', () => {
    const layout = gridLayout({ width: 1_000, minCardWidth: 150, gap: 10, padding: 20 });
    expect(layout.columns).toBe(6);
    expect(layout.cardWidth).toBeCloseTo((960 - 5 * 10) / 6);
  });

  it('keeps a column when the cards fit exactly', () => {
    expect(gridLayout({ width: 340, minCardWidth: 100, gap: 20, padding: 0 })).toEqual({ columns: 3, cardWidth: 100 });
    expect(gridLayout({ width: 339, minCardWidth: 100, gap: 20, padding: 0 })).toEqual({ columns: 2, cardWidth: 159.5 });
    expect(gridLayout({ width: 0.3, minCardWidth: 0.1, gap: 0, padding: 0 }).columns).toBe(3);
  });

  it('keeps at least one column, narrower than the minimum when it must be', () => {
    expect(gridLayout({ width: 120, minCardWidth: 150, gap: 10, padding: 10 })).toEqual({ columns: 1, cardWidth: 100 });
    expect(gridLayout({ width: 0, minCardWidth: 150, gap: 10, padding: 10 })).toEqual({ columns: 1, cardWidth: 0 });
    expect(gridLayout({ width: 300, minCardWidth: 0, gap: 0, padding: 0 })).toEqual({ columns: 1, cardWidth: 300 });
  });
});

describe('gridWindow', () => {
  const grid = { viewportHeight: 250, rowHeight: 100, columns: 4, overscanRows: 0 };

  it('renders the items of the rows in view', () => {
    expect(gridWindow({ ...grid, count: 100, scrollTop: 0 })).toEqual({
      start: 0,
      end: 12,
      startRow: 0,
      endRow: 3,
      offsetTop: 0,
      totalHeight: 2_500,
    });
    expect(gridWindow({ ...grid, count: 100, scrollTop: 1_000, overscanRows: 1 })).toEqual({
      start: 36,
      end: 56,
      startRow: 9,
      endRow: 14,
      offsetTop: 900,
      totalHeight: 2_500,
    });
  });

  it('stops at the last item of a partly filled last row', () => {
    expect(gridWindow({ ...grid, count: 10, scrollTop: 0 })).toEqual({
      start: 0,
      end: 10,
      startRow: 0,
      endRow: 3,
      offsetTop: 0,
      totalHeight: 300,
    });
    expect(gridWindow({ ...grid, count: 41, scrollTop: 10_000 })).toEqual({
      start: 32,
      end: 41,
      startRow: 8,
      endRow: 11,
      offsetTop: 800,
      totalHeight: 1_100,
    });
  });

  it('renders nothing for an empty grid, and treats no columns as one', () => {
    expect(gridWindow({ ...grid, count: 0, scrollTop: 0 })).toEqual({
      start: 0,
      end: 0,
      startRow: 0,
      endRow: 0,
      offsetTop: 0,
      totalHeight: 0,
    });
    expect(gridWindow({ ...grid, count: 5, columns: 0, scrollTop: 0 })).toMatchObject({ start: 0, end: 3, endRow: 3 });
  });
});

describe('scrollToReveal', () => {
  const list = { viewportHeight: 100, rowHeight: 20, count: 50 };

  it('is null for a row already fully in view', () => {
    expect(scrollToReveal({ ...list, index: 0, scrollTop: 0 })).toBeNull();
    expect(scrollToReveal({ ...list, index: 4, scrollTop: 0 })).toBeNull();
    expect(scrollToReveal({ ...list, index: 7, scrollTop: 60 })).toBeNull();
  });

  it('brings a row above the view to the top edge', () => {
    expect(scrollToReveal({ ...list, index: 2, scrollTop: 200 })).toBe(40);
    expect(scrollToReveal({ ...list, index: 3, scrollTop: 70 })).toBe(60);
  });

  it('brings a row below the view to the bottom edge', () => {
    expect(scrollToReveal({ ...list, index: 5, scrollTop: 0 })).toBe(20);
    expect(scrollToReveal({ ...list, index: 30, scrollTop: 0 })).toBe(520);
    expect(scrollToReveal({ ...list, index: 9, scrollTop: 90 })).toBe(100);
  });

  it('reveals the first and last rows at the ends of the list', () => {
    expect(scrollToReveal({ ...list, index: 0, scrollTop: 500 })).toBe(0);
    expect(scrollToReveal({ ...list, index: 49, scrollTop: 0 })).toBe(900);
  });

  it('puts a row taller than the view on the top edge', () => {
    const tall = { viewportHeight: 50, rowHeight: 80, count: 10 };
    expect(scrollToReveal({ ...tall, index: 2, scrollTop: 0 })).toBe(160);
    expect(scrollToReveal({ ...tall, index: 2, scrollTop: 400 })).toBe(160);
    expect(scrollToReveal({ ...tall, index: 2, scrollTop: 160 })).toBeNull();
  });

  it('is null when the whole list fits in the view', () => {
    expect(scrollToReveal({ ...list, count: 3, index: 2, scrollTop: 0 })).toBeNull();
  });

  it('is null for a row that does not exist', () => {
    expect(scrollToReveal({ ...list, index: -1, scrollTop: 0 })).toBeNull();
    expect(scrollToReveal({ ...list, index: 50, scrollTop: 0 })).toBeNull();
    expect(scrollToReveal({ ...list, count: 0, index: 0, scrollTop: 0 })).toBeNull();
    expect(scrollToReveal({ ...list, index: Number.NaN, scrollTop: 0 })).toBeNull();
  });
});

describe('gridScrollToReveal', () => {
  const grid = { viewportHeight: 250, rowHeight: 100, count: 100, columns: 4 };

  it('reveals the row holding the item', () => {
    expect(gridScrollToReveal({ ...grid, index: 3, scrollTop: 0 })).toBeNull();
    expect(gridScrollToReveal({ ...grid, index: 9, scrollTop: 0 })).toBe(50);
    expect(gridScrollToReveal({ ...grid, index: 13, scrollTop: 0 })).toBe(150);
    expect(gridScrollToReveal({ ...grid, index: 4, scrollTop: 500 })).toBe(100);
    expect(gridScrollToReveal({ ...grid, index: 99, scrollTop: 0 })).toBe(2_250);
  });

  it('is null for an item that does not exist', () => {
    expect(gridScrollToReveal({ ...grid, index: 100, scrollTop: 0 })).toBeNull();
    expect(gridScrollToReveal({ ...grid, index: -1, scrollTop: 0 })).toBeNull();
    expect(gridScrollToReveal({ ...grid, count: 0, index: 0, scrollTop: 0 })).toBeNull();
  });
});
