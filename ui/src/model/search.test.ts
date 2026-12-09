import { describe, expect, it } from 'vitest';
import {
  ageStart,
  defaultFilters,
  highlightRuns,
  MAX_EXTENSIONS,
  parseExtensions,
  searchChips,
  searchOptions,
  snippetRuns,
  type SearchFilters,
} from './search';

const NOW = new Date(2026, 11, 7, 15, 30, 0);
const filters = (change: Partial<SearchFilters> = {}): SearchFilters => ({ ...defaultFilters, ...change });

describe('searchOptions', () => {
  it('asks for names, deep, ignoring hidden files, by default', () => {
    expect(searchOptions(filters(), true, NOW)).toMatchObject({
      limit: 120,
      matchScope: 'name',
      includeHidden: false,
      respectIgnore: true,
      includeFiles: true,
      includeDirectories: true,
      maxDepth: null,
      modifiedAfter: null,
      caseSensitive: false,
      regex: false,
      maxContentBytes: 24 * 1024 * 1024,
    });
  });

  it('leaves folders out of a contents search, and keeps case and regex for contents only', () => {
    const contents = searchOptions(filters({ match: 'contents', caseSensitive: true, regex: true }), true, NOW);
    expect(contents).toMatchObject({ matchScope: 'content', includeDirectories: false, caseSensitive: true, regex: true });
    const names = searchOptions(filters({ caseSensitive: true, regex: true }), true, NOW);
    expect(names).toMatchObject({ caseSensitive: false, regex: false });
    expect(searchOptions(filters({ match: 'both' }), true, NOW).matchScope).toBe('all');
  });

  it('turns the size and age buckets into bounds', () => {
    const options = searchOptions(filters({ size: 'medium', age: 'week' }), true, NOW);
    expect(options).toMatchObject({ minSizeBytes: 1024 * 1024, maxSizeBytes: 100 * 1024 * 1024 });
    expect(options.modifiedAfter).toBe(Math.floor(NOW.getTime() / 1000) - 7 * 24 * 3600);
  });

  it('searches only the folder itself when asked', () => {
    expect(searchOptions(filters({ deep: false }), true, NOW).maxDepth).toBe(1);
  });

  it('never sends the local-only options for a remote', () => {
    const options = searchOptions(filters({ respectIgnore: true, followSymlinks: true }), false, NOW);
    expect(options).toMatchObject({ respectIgnore: false, followSymlinks: false });
  });
});

describe('ageStart', () => {
  it('starts today at local midnight', () => {
    expect(ageStart('today', NOW)).toBe(Math.floor(new Date(2026, 11, 7).getTime() / 1000));
    expect(ageStart('any', NOW)).toBeNull();
  });
});

describe('parseExtensions', () => {
  it('reads a typed list, without dots, repeats or blanks', () => {
    expect(parseExtensions('JPG, .png  webp;png')).toEqual(['jpg', 'png', 'webp']);
    expect(parseExtensions('  ')).toEqual([]);
  });

  it('keeps at most the limit', () => {
    const many = Array.from({ length: 40 }, (_, index) => `e${index}`).join(' ');
    expect(parseExtensions(many)).toHaveLength(MAX_EXTENSIONS);
  });
});

describe('searchChips', () => {
  it('shows nothing for the defaults', () => {
    expect(searchChips(filters())).toEqual([]);
  });

  it('shows each set filter, and removing one clears only it', () => {
    const set = filters({ kind: 'files', extensions: ['jpg', 'png'], hidden: true, match: 'contents', regex: true });
    const chips = searchChips(set);
    expect(chips.map((chip) => chip.label)).toEqual(['Files only', '.jpg', '.png', 'Hidden files', 'Regular expression']);
    const withoutJpg = chips.find((chip) => chip.id === 'ext:jpg')?.cleared;
    expect(withoutJpg?.extensions).toEqual(['png']);
    expect(withoutJpg?.kind).toBe('files');
  });

  it('leaves content-only filters out of a names search', () => {
    expect(searchChips(filters({ regex: true }))).toEqual([]);
  });
});

describe('highlightRuns', () => {
  it('splits a name into matched and unmatched runs', () => {
    expect(highlightRuns('report.pdf', [0, 1, 2])).toEqual([
      { text: 'rep', hit: true },
      { text: 'ort.pdf', hit: false },
    ]);
  });

  it('counts characters, so letters outside the basic plane line up', () => {
    expect(highlightRuns('😀ab', [1])).toEqual([
      { text: '😀', hit: false },
      { text: 'a', hit: true },
      { text: 'b', hit: false },
    ]);
  });
});

describe('snippetRuns', () => {
  it('marks the match given as byte offsets', () => {
    expect(snippetRuns('let café = 1;', 4, 9)).toEqual([
      { text: 'let ', hit: false },
      { text: 'café', hit: true },
      { text: ' = 1;', hit: false },
    ]);
  });

  it('shows the line plain when the offsets make no sense', () => {
    expect(snippetRuns('abc', 2, 1)).toEqual([{ text: 'abc', hit: false }]);
    expect(snippetRuns('abc')).toEqual([{ text: 'abc', hit: false }]);
  });
});
