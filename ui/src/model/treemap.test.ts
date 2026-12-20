import { expect, it } from 'vitest';
import { treemap } from './treemap';

it('splits the folder by size and groups the long tail', () => {
  const tiles = treemap([50, 25, 15, ...Array(10).fill(1)], 100);
  expect(tiles.map(t => t.bytes)).toEqual([50,25,15,10]);
  expect(tiles.at(-1)?.index).toBe(-1);
  for (const t of tiles) {
    expect(t.width * t.height / 100).toBeCloseTo(t.bytes);
    expect(t.left + t.width).toBeLessThanOrEqual(100.0001);
    expect(t.top + t.height).toBeLessThanOrEqual(100.0001);
  }
  expect(treemap([], 0)).toEqual([]);
});

it('still shows individual files in a folder of many equal files', () => {
  const tiles = treemap(Array(100).fill(1), 100);
  expect(tiles.filter(tile => tile.index !== -1)).toHaveLength(18);
  expect(tiles.at(-1)?.bytes).toBe(82);
});
