import { expect, it } from 'vitest';
import { cleanupSelection, included } from './cleanup';

it('submits each subtree once regardless of collection order', () => {
  const rows = ['/tmp/a/b/c', '/tmp/abc', '/tmp/a', '/tmp/a/b'].map(path => ({path}));
  expect(cleanupSelection(rows, ['/other']).roots.map(r => r.path)).toEqual(['/tmp/abc', '/tmp/a']);
  expect(included('/tmp/abc', '/tmp/a')).toBe(false);
});

it('holds a folder containing an unchecked item', () => {
  expect(cleanupSelection([{path:'/tmp/a'}], ['/tmp/a/b/c']).conflict).toBe('/tmp/a/b/c');
});

it('recognizes the filesystem root as a protected ancestor',()=>{
  expect(included('/library','/')).toBe(true);
});
