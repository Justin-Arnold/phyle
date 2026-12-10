import { describe, expect, it } from 'vitest';
import type { BatchReport_Serialize, ItemReport_Serialize, ItemStatus } from '@/api/bindings';
import { itemCount, itemsRun, renumbered, reportOf } from './batch';

function item(
  index: number,
  status: ItemStatus,
  options: { affected?: boolean; codes?: ItemReport_Serialize['errors'][number]['code'][] } = {},
): ItemReport_Serialize {
  return {
    index,
    from: `/src/item-${index}`,
    to: `/dst/item-${index}`,
    status,
    affected: options.affected ?? status === 'completed',
    errors: (options.codes ?? []).map((code) => ({ code, message: `${code} at item ${index}`, path: `/src/item-${index}` })),
  };
}

const report = (items: ItemReport_Serialize[], cancelled = false): BatchReport_Serialize => ({ items, cancelled });

describe('itemsRun', () => {
  const items = [0, 1, 2, 3].map((index) => ({ from: `/src/item-${index}`, to: `/dst/item-${index}`, overwrite: index === 2 }));

  it('finds each item a run reported, in the report’s order', () => {
    const retry = report([item(0, 'completed'), item(1, 'failed')]);
    retry.items[0] = { ...item(0, 'completed'), from: '/src/item-2', to: '/dst/item-2' };
    retry.items[1] = { ...item(1, 'failed'), from: '/src/item-3', to: '/dst/item-3' };
    expect(itemsRun(items, retry)).toEqual([items[2], items[3]]);
  });

  it('matches a delete’s items by where they were', () => {
    const removed = report([{ ...item(0, 'completed'), from: '/src/item-1', to: null }]);
    expect(itemsRun(items, removed)).toEqual([items[1]]);
  });

  it('makes an item it can’t find from the report', () => {
    expect(itemsRun([], report([item(4, 'completed')]))).toEqual([{ from: '/src/item-4', to: '/dst/item-4' }]);
  });
});

describe('renumbered', () => {
  it('numbers a report’s items from 0 in their order', () => {
    const numbered = renumbered(report([item(3, 'completed'), item(1, 'failed')], true));
    expect(numbered.items.map((each) => [each.index, each.from])).toEqual([
      [0, '/src/item-3'],
      [1, '/src/item-1'],
    ]);
    expect(numbered.cancelled).toBe(true);
  });
});

describe('reportOf', () => {
  it('reads the report of a job that ran item by item', () => {
    const batch = report([item(0, 'completed')]);
    expect(reportOf({ kind: 'batch', report: batch })).toBe(batch);
    expect(reportOf({ kind: 'packed' })).toBeNull();
    expect(reportOf(null)).toBeNull();
  });
});

describe('itemCount', () => {
  it('says item or items', () => {
    expect(itemCount(1)).toBe('1 item');
    expect(itemCount(0)).toBe('0 items');
    expect(itemCount(1200)).toBe(`${(1200).toLocaleString()} items`);
  });
});
