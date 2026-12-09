import { describe, expect, it } from 'vitest';
import type { Entry, EntryKind } from './entry';
import { compareEntries, compareNames, mergeSorted, sortEntries, type SortDirection, type SortKey } from './sorting';

function entry(
  name: string,
  kind: EntryKind = 'file',
  fields: { size?: number | null; modifiedAt?: number | null } = {},
): Entry {
  return {
    name,
    path: `/test/${name}`,
    kind,
    size: fields.size ?? null,
    modifiedAt: fields.modifiedAt ?? null,
    isHidden: name.startsWith('.'),
    isSymlink: kind === 'symlink',
    isReadonly: false,
    tagColor: null,
  };
}

function names(entries: readonly Entry[]): string[] {
  return entries.map((item) => item.name);
}

/** A seeded shuffle, so a failing order can be reproduced. */
function shuffled<T>(items: readonly T[], seed: number): T[] {
  const result = [...items];
  let state = seed >>> 0;
  const random = (): number => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 2 ** 32;
  };
  for (let index = result.length - 1; index > 0; index -= 1) {
    const other = Math.floor(random() * (index + 1));
    const a = result[index];
    const b = result[other];
    if (a !== undefined && b !== undefined) {
      result[index] = b;
      result[other] = a;
    }
  }
  return result;
}

const KEYS: readonly SortKey[] = ['name', 'extension', 'size', 'modified', 'none'];
const DIRECTIONS: readonly SortDirection[] = ['asc', 'desc'];

describe('compareNames', () => {
  it('orders numbers by value', () => {
    expect(compareNames('file2', 'file10')).toBeLessThan(0);
    expect(compareNames('IMG_9.jpg', 'IMG_10.jpg')).toBeLessThan(0);
  });

  it('ignores case and accents, then falls back to code units', () => {
    expect(compareNames('apple', 'Banana')).toBeLessThan(0);
    expect(compareNames('Banana', 'apple')).toBeGreaterThan(0);
    expect(compareNames('File', 'file')).toBeLessThan(0);
    expect(compareNames('file', 'File')).toBeGreaterThan(0);
    expect(compareNames('écran', 'ecran')).toBeGreaterThan(0);
    expect(compareNames('same', 'same')).toBe(0);
  });
});

describe('sortEntries', () => {
  const mixed = [
    entry('zeta.txt', 'file', { size: 5 }),
    entry('Other', 'other'),
    entry('beta', 'directory'),
    entry('link', 'symlink'),
    entry('Alpha', 'directory'),
    entry('alpha.txt', 'file', { size: 1 }),
  ];

  it('puts folders, files, symlinks and other items in groups in either direction', () => {
    expect(names(sortEntries(mixed, 'name', 'asc'))).toEqual(['Alpha', 'beta', 'alpha.txt', 'zeta.txt', 'link', 'Other']);
    expect(names(sortEntries(mixed, 'name', 'desc'))).toEqual(['beta', 'Alpha', 'zeta.txt', 'alpha.txt', 'link', 'Other']);
  });

  it('keeps the groups under every key and direction', () => {
    const groups: EntryKind[] = ['directory', 'file', 'symlink', 'other'];
    for (const key of KEYS) {
      for (const direction of DIRECTIONS) {
        const kinds = sortEntries(mixed, key, direction).map((item) => item.kind);
        const rank = kinds.map((kind) => groups.indexOf(kind));
        expect(rank, `${key} ${direction}`).toEqual([...rank].sort((a, b) => a - b));
      }
    }
  });

  it('sorts names naturally and case-insensitively', () => {
    const files = [entry('file10'), entry('File2'), entry('file1'), entry('banana'), entry('Apple')];
    expect(names(sortEntries(files, 'name', 'asc'))).toEqual(['Apple', 'banana', 'file1', 'File2', 'file10']);
    expect(names(sortEntries(files, 'name', 'desc'))).toEqual(['file10', 'File2', 'file1', 'banana', 'Apple']);
  });

  it('orders names that differ only by case the same way whatever the input order', () => {
    const files = [entry('readme'), entry('README'), entry('ReadMe')];
    const expected = ['README', 'ReadMe', 'readme'];
    expect(names(sortEntries(files, 'name', 'asc'))).toEqual(expected);
    expect(names(sortEntries([...files].reverse(), 'name', 'asc'))).toEqual(expected);
  });

  it('sorts by extension, breaking ties by name', () => {
    const files = [
      entry('b.txt'),
      entry('a.TXT'),
      entry('notes'),
      entry('.bashrc'),
      entry('song.mp4'),
      entry('song.mp3'),
      entry('archive.tar.gz'),
    ];
    expect(names(sortEntries(files, 'extension', 'asc'))).toEqual([
      '.bashrc',
      'notes',
      'archive.tar.gz',
      'song.mp3',
      'song.mp4',
      'a.TXT',
      'b.txt',
    ]);
    expect(names(sortEntries(files, 'extension', 'desc'))).toEqual([
      'a.TXT',
      'b.txt',
      'song.mp4',
      'song.mp3',
      'archive.tar.gz',
      '.bashrc',
      'notes',
    ]);
  });

  it('sorts by size with missing sizes last in both directions', () => {
    const files = [
      entry('none-b'),
      entry('big', 'file', { size: 300 }),
      entry('small', 'file', { size: 1 }),
      entry('none-a'),
      entry('empty', 'file', { size: 0 }),
      entry('also-small', 'file', { size: 1 }),
    ];
    expect(names(sortEntries(files, 'size', 'asc'))).toEqual(['empty', 'also-small', 'small', 'big', 'none-a', 'none-b']);
    expect(names(sortEntries(files, 'size', 'desc'))).toEqual(['big', 'also-small', 'small', 'empty', 'none-a', 'none-b']);
  });

  it('sorts by modified time with missing times last in both directions', () => {
    const files = [
      entry('unknown'),
      entry('new', 'file', { modifiedAt: 1_800_000_000 }),
      entry('old', 'file', { modifiedAt: 1_000 }),
      entry('epoch', 'file', { modifiedAt: 0 }),
      entry('also-new', 'file', { modifiedAt: 1_800_000_000 }),
    ];
    expect(names(sortEntries(files, 'modified', 'asc'))).toEqual(['epoch', 'old', 'also-new', 'new', 'unknown']);
    expect(names(sortEntries(files, 'modified', 'desc'))).toEqual(['also-new', 'new', 'old', 'epoch', 'unknown']);
  });

  it('keeps the listing order under none, folders still first, in either direction', () => {
    const listing = [entry('z'), entry('dir-b', 'directory'), entry('a'), entry('dir-a', 'directory'), entry('m', 'other')];
    const expected = ['dir-b', 'dir-a', 'z', 'a', 'm'];
    expect(names(sortEntries(listing, 'none', 'asc'))).toEqual(expected);
    expect(names(sortEntries(listing, 'none', 'desc'))).toEqual(expected);
  });

  it('returns a new array and leaves the input as it was', () => {
    const listing = [entry('b'), entry('a')];
    const before = [...listing];
    const sorted = sortEntries(listing, 'name', 'asc');
    expect(sorted).not.toBe(listing);
    expect(listing).toEqual(before);
    expect(sortEntries([], 'name', 'asc')).toEqual([]);
  });

  it('agrees with compareEntries for every key and direction', () => {
    const kinds: EntryKind[] = ['directory', 'file', 'symlink', 'other'];
    const stems = ['alpha', 'Beta', 'gamma', 'file', 'File', 'IMG_', 'é', 'e'];
    const extensions = ['', '.txt', '.JPG', '.tar.gz', '.mp3'];
    const listing: Entry[] = [];
    for (let index = 0; index < 400; index += 1) {
      const stem = stems[index % stems.length] ?? '';
      const extension = extensions[index % extensions.length] ?? '';
      listing.push(
        entry(`${stem}${index % 13}${extension}`, kinds[index % kinds.length], {
          size: index % 6 === 0 ? null : index % 17,
          modifiedAt: index % 5 === 0 ? null : index % 11,
        }),
      );
    }

    for (const key of KEYS) {
      for (const direction of DIRECTIONS) {
        const expected = [...listing].sort((a, b) => compareEntries(a, b, key, direction));
        expect(sortEntries(listing, key, direction), `${key} ${direction}`).toEqual(expected);
      }
    }
  });
});

describe('mergeSorted', () => {
  const kinds: EntryKind[] = ['directory', 'file', 'symlink', 'other'];
  const listing: Entry[] = [];
  for (let index = 0; index < 300; index += 1) {
    listing.push(
      entry(`${['b', 'A', 'c', 'file', 'File'][index % 5]}${index % 17}${['', '.txt', '.JPG'][index % 3]}`, kinds[index % 4], {
        size: index % 7 === 0 ? null : index % 13,
        modifiedAt: index % 5 === 0 ? null : index % 9,
      }),
    );
  }

  it('gives the order sortEntries gives the whole, batch after batch, for every key and direction', () => {
    for (const key of KEYS) {
      for (const direction of DIRECTIONS) {
        let sorted: Entry[] = [];
        for (let start = 0; start < listing.length; start += 37) {
          sorted = mergeSorted(sorted, listing.slice(start, start + 37), key, direction);
          expect(sorted, `${key} ${direction} after ${start}`).toEqual(
            sortEntries(listing.slice(0, start + 37), key, direction),
          );
        }
      }
    }
  });

  it('handles empty sides and leaves its inputs as they were', () => {
    const sorted = sortEntries(listing.slice(0, 10), 'name', 'asc');
    const before = [...sorted];
    expect(mergeSorted(sorted, [], 'name', 'asc')).toEqual(sorted);
    expect(mergeSorted([], listing.slice(0, 10), 'name', 'asc')).toEqual(sorted);
    expect(sorted).toEqual(before);
  });
});

describe('compareEntries', () => {
  it('is negative when the first entry comes first', () => {
    expect(compareEntries(entry('a'), entry('b'), 'name', 'asc')).toBeLessThan(0);
    expect(compareEntries(entry('a'), entry('b'), 'name', 'desc')).toBeGreaterThan(0);
    expect(compareEntries(entry('z', 'directory'), entry('a'), 'name', 'desc')).toBeLessThan(0);
  });

  it('is zero only for entries the key cannot tell apart', () => {
    expect(compareEntries(entry('a'), entry('a'), 'name', 'asc')).toBe(0);
    expect(compareEntries(entry('a'), entry('b'), 'none', 'asc')).toBe(0);
    expect(compareEntries(entry('a', 'directory'), entry('b'), 'none', 'asc')).toBeLessThan(0);
  });
});

describe('sorting a large listing', () => {
  // 5,000 folders and 45,000 files, numbered so the right order is known.
  const folderCount = 5_000;
  const fileCount = 45_000;
  const ordered: Entry[] = [];
  for (let number = 1; number <= folderCount; number += 1) {
    ordered.push(entry(`Folder ${number}`, 'directory'));
  }
  for (let number = 1; number <= fileCount; number += 1) {
    const stem = number % 2 === 0 ? 'File' : 'file';
    ordered.push(entry(`${stem} ${number}.txt`, 'file', { size: number, modifiedAt: 1_700_000_000 + number }));
  }
  const listing = shuffled(ordered, 2026);

  it('sorts 50,000 entries by name into the right order', () => {
    expect(listing).toHaveLength(50_000);
    expect(names(sortEntries(listing, 'name', 'asc'))).toEqual(names(ordered));

    const descending = [...ordered.slice(0, folderCount).reverse(), ...ordered.slice(folderCount).reverse()];
    expect(names(sortEntries(listing, 'name', 'desc'))).toEqual(names(descending));
  });

  it('sorts 50,000 entries by size into the right order', () => {
    // Folders have no size, so they keep their name order.
    expect(names(sortEntries(listing, 'size', 'asc'))).toEqual(names(ordered));
  });

  it('sorts 50,000 entries quickly', () => {
    // The target is well under 200 ms; the limit is loose so a busy machine can't fail it.
    sortEntries(listing, 'name', 'asc');
    for (const key of ['name', 'extension', 'size', 'modified'] as const) {
      const started = performance.now();
      sortEntries(listing, key, 'asc');
      const elapsed = performance.now() - started;
      expect(elapsed, key).toBeLessThan(1_000);
    }
  });
});
