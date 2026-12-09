import { describe, expect, it } from 'vitest';
import {
  findMatches,
  firstMatchFrom,
  matchLabel,
  pageHighlights,
  pageMatches,
  splitForHighlights,
  stepMatch,
  type PdfMatch,
  type TextPiece,
} from './pdfSearch';

const pages: TextPiece[][] = [
  [{ str: 'Hello page 1' }],
  [{ str: 'Nothing here', hasEOL: true }, { str: 'at all' }],
  [{ str: 'HELLO' }, { str: ' again, ' }, { str: 'hello' }],
];

describe('findMatches', () => {
  it('finds matches across pages, ignoring case', () => {
    const matches = findMatches(pages, 'hello');
    expect(matches.map((match) => match.page)).toEqual([0, 2, 2]);
    expect(matches[0]?.parts).toEqual([{ item: 0, start: 0, end: 5 }]);
    expect(matches[2]?.parts).toEqual([{ item: 2, start: 0, end: 5 }]);
  });

  it('finds a match that runs across items', () => {
    const items: TextPiece[] = [{ str: 'Hel' }, { str: 'lo wor' }, { str: 'ld' }];
    expect(pageMatches(items, 'hello world', 4)).toEqual([
      {
        page: 4,
        parts: [
          { item: 0, start: 0, end: 3 },
          { item: 1, start: 0, end: 6 },
          { item: 2, start: 0, end: 2 },
        ],
      },
    ]);
  });

  it('matches white space in the query to a line break between items', () => {
    const matches = findMatches(pages, 'here   at');
    expect(matches).toEqual([
      {
        page: 1,
        parts: [
          { item: 0, start: 8, end: 12 },
          { item: 1, start: 0, end: 2 },
        ],
      },
    ]);
  });

  it('treats characters with a meaning in expressions as plain text', () => {
    const items: TextPiece[] = [{ str: 'a+b (c) [d] 1.5 a-b x/y' }];
    expect(pageMatches(items, '(c)', 0)).toHaveLength(1);
    expect(pageMatches(items, '[d]', 0)).toHaveLength(1);
    expect(pageMatches(items, 'a+b', 0)).toHaveLength(1);
    expect(pageMatches(items, 'a-b', 0)).toHaveLength(1);
    expect(pageMatches(items, 'x/y', 0)).toHaveLength(1);
    expect(pageMatches(items, '1.5', 0)).toHaveLength(1);
    expect(pageMatches(items, '1x5', 0)).toHaveLength(0);
  });

  it('finds nothing for an empty or blank query', () => {
    expect(findMatches(pages, '')).toEqual([]);
    expect(findMatches(pages, '   ')).toEqual([]);
  });

  it('skips empty items', () => {
    const items: TextPiece[] = [{ str: 'ab' }, { str: '' }, { str: 'cd' }];
    expect(pageMatches(items, 'bc', 0)[0]?.parts).toEqual([
      { item: 0, start: 1, end: 2 },
      { item: 2, start: 0, end: 1 },
    ]);
  });

  it('counts every match on a page', () => {
    expect(pageMatches([{ str: 'aaa aa a' }], 'a', 0)).toHaveLength(6);
  });
});

describe('stepMatch', () => {
  it('moves forward and back, wrapping around', () => {
    expect(stepMatch(0, 3, 1)).toBe(1);
    expect(stepMatch(2, 3, 1)).toBe(0);
    expect(stepMatch(0, 3, -1)).toBe(2);
    expect(stepMatch(1, 3, -1)).toBe(0);
  });

  it('starts at the first or the last match', () => {
    expect(stepMatch(null, 3, 1)).toBe(0);
    expect(stepMatch(null, 3, -1)).toBe(2);
  });

  it('has nowhere to go without matches', () => {
    expect(stepMatch(null, 0, 1)).toBeNull();
    expect(stepMatch(2, 0, -1)).toBeNull();
  });
});

describe('firstMatchFrom', () => {
  const matches: PdfMatch[] = [
    { page: 1, parts: [] },
    { page: 3, parts: [] },
    { page: 3, parts: [] },
  ];

  it('starts at the first match on the page or after it', () => {
    expect(firstMatchFrom(matches, 0)).toBe(0);
    expect(firstMatchFrom(matches, 2)).toBe(1);
    expect(firstMatchFrom(matches, 3)).toBe(1);
  });

  it('wraps around to the first match', () => {
    expect(firstMatchFrom(matches, 4)).toBe(0);
  });

  it('is null without matches', () => {
    expect(firstMatchFrom([], 0)).toBeNull();
  });
});

describe('matchLabel', () => {
  it('counts from 1', () => {
    expect(matchLabel(2, 17)).toBe('3 of 17');
  });

  it('says when there are no matches', () => {
    expect(matchLabel(null, 0)).toBe('No matches');
  });
});

describe('highlights', () => {
  it('groups the parts on a page by item, marking the current match', () => {
    const matches = findMatches(pages, 'hello');
    const highlights = pageHighlights(matches, 2, 2);
    expect([...highlights.keys()]).toEqual([0, 2]);
    expect(highlights.get(0)).toEqual([{ start: 0, end: 5, current: false }]);
    expect(highlights.get(2)).toEqual([{ start: 0, end: 5, current: true }]);
    expect(pageHighlights(matches, 1, 2).size).toBe(0);
  });

  it('splits an item into plain and highlighted pieces', () => {
    expect(
      splitForHighlights('one two one', [
        { start: 0, end: 3, current: false },
        { start: 8, end: 11, current: true },
      ]),
    ).toEqual([
      { text: 'one', mark: 'match' },
      { text: ' two ', mark: 'none' },
      { text: 'one', mark: 'current' },
    ]);
  });

  it('clips highlights that overlap or run past the end', () => {
    expect(
      splitForHighlights('abcdef', [
        { start: 1, end: 4, current: false },
        { start: 2, end: 9, current: false },
      ]),
    ).toEqual([
      { text: 'a', mark: 'none' },
      { text: 'bcd', mark: 'match' },
      { text: 'ef', mark: 'match' },
    ]);
  });
});
