import { describe, expect, it } from 'vitest';
import type { Entry, EntryKind } from './entry';
import { visibleEntries } from './filter';

function entry(name: string, kind: EntryKind = 'file', isHidden = name.startsWith('.')): Entry {
  return {
    name,
    path: `/test/${name}`,
    kind,
    size: null,
    modifiedAt: null,
    isHidden,
    isSymlink: false,
    isReadonly: false,
    tagColor: null,
  };
}

function names(entries: readonly Entry[]): string[] {
  return entries.map((item) => item.name);
}

const listing = [
  entry('.config', 'directory'),
  entry('Documents', 'directory'),
  entry('.bashrc'),
  entry('notes.txt'),
  entry('Report 2026.PDF'),
  entry('desktop.ini', 'file', true),
];

describe('visibleEntries', () => {
  it('drops hidden entries unless they are asked for', () => {
    expect(names(visibleEntries(listing, { showHidden: false, query: '' }))).toEqual([
      'Documents',
      'notes.txt',
      'Report 2026.PDF',
    ]);
    expect(names(visibleEntries(listing, { showHidden: true, query: '' }))).toEqual(names(listing));
  });

  it('goes by the hidden flag, not by a leading dot', () => {
    const shown = visibleEntries([entry('.dot', 'file', false), entry('plain', 'file', true)], {
      showHidden: false,
      query: '',
    });
    expect(names(shown)).toEqual(['.dot']);
  });

  it('matches the query anywhere in the name, ignoring case', () => {
    expect(names(visibleEntries(listing, { showHidden: false, query: 'REP' }))).toEqual(['Report 2026.PDF']);
    expect(names(visibleEntries(listing, { showHidden: false, query: '.pdf' }))).toEqual(['Report 2026.PDF']);
    expect(names(visibleEntries(listing, { showHidden: false, query: 'o' }))).toEqual([
      'Documents',
      'notes.txt',
      'Report 2026.PDF',
    ]);
  });

  it('trims the query, and an empty one matches everything', () => {
    expect(names(visibleEntries(listing, { showHidden: false, query: '  notes  ' }))).toEqual(['notes.txt']);
    expect(names(visibleEntries(listing, { showHidden: true, query: '   ' }))).toEqual(names(listing));
    expect(names(visibleEntries(listing, { showHidden: false, query: 'rt 2' }))).toEqual(['Report 2026.PDF']);
  });

  it('filters folders like everything else', () => {
    expect(names(visibleEntries(listing, { showHidden: true, query: 'conf' }))).toEqual(['.config']);
    expect(names(visibleEntries(listing, { showHidden: false, query: 'txt' }))).toEqual(['notes.txt']);
  });

  it('combines the hidden rule with the query', () => {
    expect(names(visibleEntries(listing, { showHidden: false, query: 'bash' }))).toEqual([]);
    expect(names(visibleEntries(listing, { showHidden: true, query: 'bash' }))).toEqual(['.bashrc']);
  });

  it('treats the query as plain text, never as a pattern', () => {
    const odd = [entry('a.b'), entry('axb'), entry('a.*b'), entry('(draft) [1]'), entry('100%'), entry('back\\slash')];
    expect(names(visibleEntries(odd, { showHidden: false, query: '.' }))).toEqual(['a.b', 'a.*b']);
    expect(names(visibleEntries(odd, { showHidden: false, query: '.*' }))).toEqual(['a.*b']);
    expect(names(visibleEntries(odd, { showHidden: false, query: '(draft' }))).toEqual(['(draft) [1]']);
    expect(names(visibleEntries(odd, { showHidden: false, query: '[1]' }))).toEqual(['(draft) [1]']);
    expect(names(visibleEntries(odd, { showHidden: false, query: '%' }))).toEqual(['100%']);
    expect(names(visibleEntries(odd, { showHidden: false, query: '\\' }))).toEqual(['back\\slash']);
  });

  it('matches unicode names whatever their case or composition', () => {
    const accented = [entry('Café.txt'), entry('Café decomposed.txt'), entry('ÜBER')];
    expect(names(visibleEntries(accented, { showHidden: false, query: 'CAFÉ' }))).toEqual([
      'Café.txt',
      'Café decomposed.txt',
    ]);
    expect(names(visibleEntries(accented, { showHidden: false, query: 'über' }))).toEqual(['ÜBER']);
  });

  it('keeps the listing order and returns a new array', () => {
    const before = [...listing];
    const shown = visibleEntries(listing, { showHidden: true, query: '' });
    expect(shown).not.toBe(listing);
    expect(shown).toEqual(listing);
    expect(listing).toEqual(before);
    expect(visibleEntries([], { showHidden: false, query: 'x' })).toEqual([]);
  });
});
