import { describe, expect, it } from 'vitest';
import type { Entry } from './entry';
import { outline } from './outline';

const entry = (path: string, kind: Entry['kind'] = 'file', isHidden = false): Entry => ({
  name: path.slice(path.lastIndexOf('/') + 1),
  path,
  kind,
  size: null,
  modifiedAt: null,
  isHidden,
  isSymlink: false,
  isReadonly: false,
  tagColor: null,
});

const docs = entry('/a/docs', 'directory');
const music = entry('/a/music', 'directory');
const notes = entry('/a/notes.md');
const inner = entry('/a/docs/inner', 'directory');
const report = entry('/a/docs/report.txt');
const deep = entry('/a/docs/inner/deep.txt');
const secret = entry('/a/docs/.secret', 'file', true);

const all = { showHidden: false, query: '' };
const rows = (shown: { entries: readonly Entry[]; levels: readonly number[] }) =>
  shown.entries.map((each, index) => `${shown.levels[index]} ${each.name}`);

describe('outline', () => {
  it('lists the folder’s own items at level 0 when nothing is open', () => {
    expect(rows(outline([docs, music, notes], () => undefined, all))).toEqual(['0 docs', '0 music', '0 notes.md']);
  });

  it('puts an open folder’s items right after it, a level in, at any depth', () => {
    const open = new Map<string, Entry[]>([
      [docs.path, [inner, report]],
      [inner.path, [deep]],
    ]);
    expect(rows(outline([docs, music, notes], (path) => open.get(path), all))).toEqual([
      '0 docs',
      '1 inner',
      '2 deep.txt',
      '1 report.txt',
      '0 music',
      '0 notes.md',
    ]);
  });

  it('keeps each level in the order it is given, so each level sorts on its own', () => {
    const open = new Map<string, Entry[]>([[docs.path, [report, inner]]]);
    expect(rows(outline([notes, docs], (path) => open.get(path), all))).toEqual([
      '0 notes.md',
      '0 docs',
      '1 report.txt',
      '1 inner',
    ]);
  });

  it('shows nothing yet for a folder still loading, and nothing of a closed one', () => {
    const shown = outline([docs, music], (path) => (path === docs.path ? null : undefined), all);
    expect(rows(shown)).toEqual(['0 docs', '0 music']);
  });

  it('leaves hidden items out at every level unless they’re shown', () => {
    const open = new Map<string, Entry[]>([[docs.path, [secret, report]]]);
    expect(rows(outline([docs], (path) => open.get(path), all))).toEqual(['0 docs', '1 report.txt']);
    expect(rows(outline([docs], (path) => open.get(path), { showHidden: true, query: '' }))).toEqual([
      '0 docs',
      '1 .secret',
      '1 report.txt',
    ]);
  });

  it('leaves out a hidden open folder with what’s inside it', () => {
    const hiddenFolder = entry('/a/.config', 'directory', true);
    const inside = entry('/a/.config/app.toml');
    const open = new Map<string, Entry[]>([[hiddenFolder.path, [inside]]]);
    expect(rows(outline([hiddenFolder, notes], (path) => open.get(path), all))).toEqual(['0 notes.md']);
  });

  it('keeps an open folder while something inside it matches the query', () => {
    const open = new Map<string, Entry[]>([
      [docs.path, [inner, report]],
      [inner.path, [deep]],
    ]);
    const childrenOf = (path: string) => open.get(path);
    expect(rows(outline([docs, music, notes], childrenOf, { showHidden: false, query: 'deep' }))).toEqual([
      '0 docs',
      '1 inner',
      '2 deep.txt',
    ]);
    expect(rows(outline([docs, music, notes], childrenOf, { showHidden: false, query: 'MUS' }))).toEqual(['0 music']);
    // A matching folder stays, with only its matching items.
    expect(rows(outline([docs, music], childrenOf, { showHidden: false, query: 'docs' }))).toEqual(['0 docs']);
  });
});
