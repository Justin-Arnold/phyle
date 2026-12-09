import { describe, expect, it } from 'vitest';
import { listSource, matchItems, type PaletteItem } from './palette';

const item = (id: string, title: string, section = 'Files', keys: string[] = [], keywords?: string): PaletteItem => ({
  id,
  title,
  section,
  keys,
  keywords,
  run: () => {},
});

const items = [
  item('a', 'Select all', 'Selection', ['Ctrl+A']),
  item('b', 'Invert selection', 'Selection', ['Num*']),
  item('c', 'Show or hide hidden files', 'View', ['Ctrl+.'], 'dotfiles'),
  item('d', 'Sort by name', 'View', ['Ctrl+F3']),
];

const ids = (list: readonly PaletteItem[]) => list.map((entry) => entry.id);

describe('matchItems', () => {
  it('gives everything, in order, for an empty query', () => {
    expect(ids(matchItems(items, '  '))).toEqual(['a', 'b', 'c', 'd']);
  });

  it('needs every word, in any field', () => {
    expect(ids(matchItems(items, 'sel all'))).toEqual(['a']);
    expect(ids(matchItems(items, 'dotfiles'))).toEqual(['c']);
    expect(ids(matchItems(items, 'ctrl+f3'))).toEqual(['d']);
    expect(ids(matchItems(items, 'view name'))).toEqual(['d']);
  });

  it('puts titles that start with the query first, then titles that hold it', () => {
    expect(ids(matchItems(items, 'selection'))).toEqual(['b', 'a']);
    expect(ids(matchItems(items, 'sel'))).toEqual(['a', 'b']);
  });
});

describe('listSource', () => {
  it('shows the matches at once', () => {
    let shown: readonly PaletteItem[] = [];
    listSource('commands', () => items).search('sort', (found) => {
      shown = found;
    });
    expect(ids(shown)).toEqual(['d']);
  });
});
