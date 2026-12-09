import { describe, expect, it } from 'vitest';
import {
  PAGE_SIZE,
  clearSelection,
  clickRow,
  createSelection,
  effectiveSelection,
  focusedPath,
  invertSelection,
  moveBy,
  moveCursor,
  moveToEnd,
  moveToStart,
  pageDown,
  pageUp,
  reconcileSelection,
  selectAll,
  selectByExtension,
  toggleAndAdvance,
  type Selection,
} from './selection';

const paths = ['/d/a', '/d/b', '/d/c', '/d/d', '/d/e', '/d/f', '/d/g', '/d/h'];

function at(cursor: number, picked: readonly string[] = [], anchor: number | null = null): Selection {
  return { cursor, anchor, picked: new Set(picked) };
}

function pickedOf(sel: Selection): string[] {
  return [...sel.picked].sort();
}

function numbered(count: number): string[] {
  return Array.from({ length: count }, (_, index) => `/home/user/big/file-${String(index).padStart(5, '0')}.txt`);
}

describe('createSelection', () => {
  it('puts the cursor on the first row', () => {
    expect(createSelection(paths)).toEqual(at(0));
  });

  it('has no cursor for an empty list', () => {
    expect(createSelection([])).toEqual(at(-1));
  });

  it('focuses a given path', () => {
    expect(createSelection(paths, '/d/e').cursor).toBe(4);
  });

  it('falls back to the first row when the focus is missing', () => {
    expect(createSelection(paths, '/d/zzz').cursor).toBe(0);
  });
});

describe('effectiveSelection', () => {
  it('is empty for an empty list', () => {
    expect(effectiveSelection(createSelection([]), [])).toEqual([]);
  });

  it('is the focused path when nothing is picked', () => {
    expect(effectiveSelection(at(2), paths)).toEqual(['/d/c']);
    expect(focusedPath(at(2), paths)).toBe('/d/c');
  });

  it('is the picked paths in list order, without the focused one', () => {
    expect(effectiveSelection(at(0, ['/d/f', '/d/b', '/d/d']), paths)).toEqual(['/d/b', '/d/d', '/d/f']);
  });

  it('works for a single row', () => {
    expect(effectiveSelection(createSelection(['/only']), ['/only'])).toEqual(['/only']);
  });
});

describe('moveCursor', () => {
  it('clamps to the list', () => {
    expect(moveCursor(at(3), paths, 99).cursor).toBe(7);
    expect(moveCursor(at(3), paths, -5).cursor).toBe(0);
  });

  it('has no cursor in an empty list', () => {
    expect(moveCursor(at(-1), [], 3)).toEqual(at(-1));
  });

  it('clears the picks and anchor without extend', () => {
    expect(moveCursor(at(1, ['/d/a', '/d/b'], 0), paths, 4)).toEqual(at(4));
  });

  it('returns the same selection when nothing changes', () => {
    const sel = at(7);
    expect(moveCursor(sel, paths, 8)).toBe(sel);
  });

  it('with extend, sets the anchor at the old cursor and picks the range', () => {
    const sel = moveCursor(at(2), paths, 4, { extend: true });
    expect(sel.cursor).toBe(4);
    expect(sel.anchor).toBe(2);
    expect(pickedOf(sel)).toEqual(['/d/c', '/d/d', '/d/e']);
  });

  it('with extend, keeps the anchor and flips the range past it', () => {
    let sel = moveCursor(at(4), paths, 6, { extend: true });
    sel = moveCursor(sel, paths, 1, { extend: true });
    expect(sel.anchor).toBe(4);
    expect(pickedOf(sel)).toEqual(['/d/b', '/d/c', '/d/d', '/d/e']);
  });

  it('with extend, replaces earlier picks with the range', () => {
    const sel = moveCursor(at(2, ['/d/h'], 2), paths, 3, { extend: true });
    expect(pickedOf(sel)).toEqual(['/d/c', '/d/d']);
  });

  it('with extend on a single row, picks that row', () => {
    const sel = moveCursor(at(0), ['/only'], 1, { extend: true });
    expect(sel).toEqual(at(0, ['/only'], 0));
  });
});

describe('moveBy and paging', () => {
  it('moves by a delta and stops at the ends', () => {
    expect(moveBy(at(3), paths, 1).cursor).toBe(4);
    expect(moveBy(at(0), paths, -1).cursor).toBe(0);
    expect(moveBy(at(7), paths, 1).cursor).toBe(7);
  });

  it('pages by PAGE_SIZE rows by default', () => {
    const long = numbered(40);
    expect(PAGE_SIZE).toBe(12);
    expect(pageDown(at(3), long).cursor).toBe(15);
    expect(pageUp(at(15), long).cursor).toBe(3);
  });

  it('pages by a given page size, clamped', () => {
    expect(pageDown(at(1), paths, { pageSize: 3 }).cursor).toBe(4);
    expect(pageDown(at(6), paths, { pageSize: 3 }).cursor).toBe(7);
    expect(pageUp(at(2), paths, { pageSize: 3 }).cursor).toBe(0);
  });

  it('extends while paging', () => {
    const sel = pageDown(at(1), paths, { pageSize: 2, extend: true });
    expect(pickedOf(sel)).toEqual(['/d/b', '/d/c', '/d/d']);
  });

  it('moves to the start and end', () => {
    expect(moveToStart(at(5), paths).cursor).toBe(0);
    expect(moveToEnd(at(1), paths).cursor).toBe(7);
  });

  it('extends to the start and end', () => {
    expect(pickedOf(moveToEnd(at(5), paths, { extend: true }))).toEqual(['/d/f', '/d/g', '/d/h']);
    expect(pickedOf(moveToStart(at(1), paths, { extend: true }))).toEqual(['/d/a', '/d/b']);
  });
});

describe('clickRow', () => {
  it('picks only the clicked row on a plain click', () => {
    expect(clickRow(at(0, ['/d/a', '/d/b'], 0), paths, 3)).toEqual(at(3, ['/d/d'], 3));
  });

  it('picks the range down from the anchor with Shift', () => {
    const sel = clickRow(clickRow(at(0), paths, 2), paths, 5, { shift: true });
    expect(sel.cursor).toBe(5);
    expect(sel.anchor).toBe(2);
    expect(pickedOf(sel)).toEqual(['/d/c', '/d/d', '/d/e', '/d/f']);
  });

  it('picks the range up from the anchor with Shift', () => {
    const sel = clickRow(clickRow(at(0), paths, 5), paths, 2, { shift: true });
    expect(pickedOf(sel)).toEqual(['/d/c', '/d/d', '/d/e', '/d/f']);
  });

  it('keeps the anchor across Shift clicks', () => {
    let sel = clickRow(at(0), paths, 3);
    sel = clickRow(sel, paths, 6, { shift: true });
    sel = clickRow(sel, paths, 1, { shift: true });
    expect(sel.anchor).toBe(3);
    expect(pickedOf(sel)).toEqual(['/d/b', '/d/c', '/d/d']);
  });

  it('starts a Shift range at the cursor when there is no anchor', () => {
    const sel = clickRow(at(4), paths, 6, { shift: true });
    expect(sel.anchor).toBe(4);
    expect(pickedOf(sel)).toEqual(['/d/e', '/d/f', '/d/g']);
  });

  it('toggles a row with Ctrl and keeps the rest', () => {
    let sel = clickRow(at(0), paths, 1);
    sel = clickRow(sel, paths, 4, { ctrl: true });
    expect(pickedOf(sel)).toEqual(['/d/b', '/d/e']);
    sel = clickRow(sel, paths, 1, { ctrl: true });
    expect(pickedOf(sel)).toEqual(['/d/e']);
    expect(sel.cursor).toBe(1);
  });

  it('keeps the focused row when Ctrl-clicking with nothing picked', () => {
    const sel = clickRow(at(3), paths, 5, { ctrl: true });
    expect(pickedOf(sel)).toEqual(['/d/d', '/d/f']);
    expect(pickedOf(clickRow(at(3), paths, 3, { ctrl: true }))).toEqual([]);
  });

  it('moves the anchor to the last Ctrl click', () => {
    let sel = clickRow(at(0), paths, 1);
    sel = clickRow(sel, paths, 5, { ctrl: true });
    sel = clickRow(sel, paths, 7, { shift: true });
    expect(sel.anchor).toBe(5);
    expect(pickedOf(sel)).toEqual(['/d/f', '/d/g', '/d/h']);
  });

  it('adds the range to the picks with Ctrl+Shift', () => {
    let sel = clickRow(at(0), paths, 0);
    sel = clickRow(sel, paths, 4, { ctrl: true });
    sel = clickRow(sel, paths, 6, { ctrl: true, shift: true });
    expect(pickedOf(sel)).toEqual(['/d/a', '/d/e', '/d/f', '/d/g']);
  });

  it('changes nothing where there is no row', () => {
    const sel = at(2, ['/d/c'], 2);
    expect(clickRow(sel, paths, 8)).toBe(sel);
    expect(clickRow(sel, paths, -1)).toBe(sel);
    expect(clickRow(at(-1), [], 0)).toEqual(at(-1));
  });
});

describe('toggleAndAdvance', () => {
  it('toggles the focused row and moves down', () => {
    let sel = toggleAndAdvance(at(2), paths);
    expect(sel).toEqual(at(3, ['/d/c'], 2));
    sel = toggleAndAdvance(sel, paths);
    expect(pickedOf(sel)).toEqual(['/d/c', '/d/d']);
    expect(sel.cursor).toBe(4);
  });

  it('unpicks a picked row', () => {
    expect(pickedOf(toggleAndAdvance(at(2, ['/d/c', '/d/e']), paths))).toEqual(['/d/e']);
  });

  it('stays on the last row', () => {
    const sel = toggleAndAdvance(at(7), paths);
    expect(sel.cursor).toBe(7);
    expect(pickedOf(sel)).toEqual(['/d/h']);
  });

  it('toggles a single row in place', () => {
    expect(toggleAndAdvance(at(0), ['/only'])).toEqual(at(0, ['/only'], 0));
  });

  it('changes nothing in an empty list', () => {
    const sel = at(-1);
    expect(toggleAndAdvance(sel, [])).toBe(sel);
  });
});

describe('whole-list actions', () => {
  it('selects all and keeps the cursor', () => {
    const sel = selectAll(at(3), paths);
    expect(sel.cursor).toBe(3);
    expect(pickedOf(sel)).toEqual(paths);
  });

  it('selects nothing in an empty list', () => {
    expect(selectAll(at(-1), [])).toEqual(at(-1));
  });

  it('clears the picks and anchor and keeps the cursor', () => {
    expect(clearSelection(at(5, ['/d/a', '/d/b'], 0))).toEqual(at(5));
  });

  it('returns the same selection when clearing an empty one', () => {
    const sel = at(5);
    expect(clearSelection(sel)).toBe(sel);
  });

  it('inverts the picks', () => {
    const sel = invertSelection(at(0, ['/d/a', '/d/c', '/d/d', '/d/e', '/d/f', '/d/g']), paths);
    expect(pickedOf(sel)).toEqual(['/d/b', '/d/h']);
  });

  it('inverts nothing picked into everything, ignoring the focused row', () => {
    expect(pickedOf(invertSelection(at(2), paths))).toEqual(paths);
  });

  it('inverts everything picked into nothing', () => {
    expect(invertSelection(selectAll(at(0), paths), paths).picked.size).toBe(0);
  });
});

describe('selectByExtension', () => {
  const files = [
    '/d/Notes.TXT',
    '/d/readme.txt',
    '/d/archive.tar.gz',
    '/d/.txt',
    '/d/.bashrc',
    '/d/photo.jpg',
    '/d/plain',
    '/d/ends-with-dot.',
    '/d/build.d/Makefile',
  ];

  it('adds every name with the extension, case-insensitively', () => {
    const sel = selectByExtension(at(0, ['/d/photo.jpg']), files, 'txt', 'add');
    expect(pickedOf(sel)).toEqual(['/d/Notes.TXT', '/d/photo.jpg', '/d/readme.txt']);
  });

  it('accepts the extension with a leading dot and in capitals', () => {
    expect(pickedOf(selectByExtension(at(0), files, '.TxT', 'add'))).toEqual(['/d/Notes.TXT', '/d/readme.txt']);
  });

  it('uses the last dot', () => {
    expect(pickedOf(selectByExtension(at(0), files, 'gz', 'add'))).toEqual(['/d/archive.tar.gz']);
    expect(selectByExtension(at(0), files, 'tar', 'add').picked.size).toBe(0);
  });

  it('ignores a leading dot in the name', () => {
    expect(selectByExtension(at(0), files, 'bashrc', 'add').picked.size).toBe(0);
  });

  it('looks only at the last part of the path', () => {
    expect(selectByExtension(at(0), files, 'd', 'add').picked.size).toBe(0);
  });

  it('removes every name with the extension', () => {
    const sel = selectByExtension(at(0, ['/d/readme.txt', '/d/Notes.TXT', '/d/photo.jpg']), files, 'txt', 'remove');
    expect(pickedOf(sel)).toEqual(['/d/photo.jpg']);
  });

  it('changes nothing for an empty extension', () => {
    const sel = at(0);
    expect(selectByExtension(sel, files, '', 'add')).toBe(sel);
    expect(selectByExtension(sel, files, '.', 'add')).toBe(sel);
  });
});

describe('reconcileSelection', () => {
  it('keeps the cursor on its path after a re-sort', () => {
    const reversed = [...paths].reverse();
    expect(reconcileSelection(at(1), paths, reversed).cursor).toBe(6);
  });

  it('keeps the nearest index when the focused file is gone after a re-sort', () => {
    const resorted = ['/d/h', '/d/g', '/d/f', '/d/e', '/d/d', '/d/b', '/d/a'];
    const sel = reconcileSelection(at(2), paths, resorted);
    expect(sel.cursor).toBe(2);
    expect(focusedPath(sel, resorted)).toBe('/d/f');
  });

  it('clamps the cursor when the list gets shorter', () => {
    expect(reconcileSelection(at(7), paths, ['/d/a', '/d/b']).cursor).toBe(1);
  });

  it('has no cursor when the list empties', () => {
    expect(reconcileSelection(at(3, ['/d/d'], 3), paths, [])).toEqual(at(-1));
  });

  it('focuses the first row when an empty list fills', () => {
    expect(reconcileSelection(at(-1), [], paths).cursor).toBe(0);
  });

  it('drops picks that are gone', () => {
    const sel = reconcileSelection(at(0, ['/d/a', '/d/c', '/d/e']), paths, ['/d/a', '/d/b', '/d/e']);
    expect(pickedOf(sel)).toEqual(['/d/a', '/d/e']);
  });

  it('keeps the anchor on its path', () => {
    const reversed = [...paths].reverse();
    expect(reconcileSelection(at(4, [], 2), paths, reversed).anchor).toBe(5);
  });

  it('drops the anchor when its path is gone', () => {
    expect(reconcileSelection(at(4, [], 2), paths, ['/d/a', '/d/e']).anchor).toBeNull();
  });

  it('returns the same selection when nothing changed', () => {
    const sel = at(3, ['/d/b', '/d/d'], 1);
    expect(reconcileSelection(sel, paths, [...paths])).toBe(sel);
  });

  it('keeps Shift ranges working by path after a re-sort', () => {
    const reversed = [...paths].reverse();
    let sel = clickRow(at(0), paths, 2);
    sel = reconcileSelection(sel, paths, reversed);
    sel = clickRow(sel, reversed, 3, { shift: true });
    expect(pickedOf(sel)).toEqual(['/d/c', '/d/d', '/d/e']);
  });
});

describe('with 50,000 rows', () => {
  const big = numbered(50_000);
  const shuffled = [...big].sort((a, b) => (a < b ? 1 : -1)).filter((_, index) => index % 7 !== 0);

  function timed(run: () => Selection): { sel: Selection; ms: number } {
    run();
    const start = performance.now();
    const sel = run();
    return { sel, ms: performance.now() - start };
  }

  it('selects all, inverts and reconciles in well under 100 ms each', () => {
    const half = invertSelection(at(0, big.filter((_, index) => index % 2 === 0)), big);

    const all = timed(() => selectAll(at(25_000), big));
    const inverted = timed(() => invertSelection(half, big));
    const reconciled = timed(() => reconcileSelection({ ...half, cursor: 25_000, anchor: 10 }, big, shuffled));

    expect(all.sel.picked.size).toBe(50_000);
    expect(inverted.sel.picked.size).toBe(25_000);
    expect(reconciled.sel.picked.size).toBeLessThan(25_000);
    expect(focusedPath(reconciled.sel, shuffled)).toBe(big[25_000]);

    // Generous: each takes a few milliseconds on a desktop.
    expect(all.ms).toBeLessThan(100);
    expect(inverted.ms).toBeLessThan(100);
    expect(reconciled.ms).toBeLessThan(100);
  });
});
