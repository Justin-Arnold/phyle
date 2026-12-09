import { describe, expect, it } from 'vitest';
import type { BatchReport_Serialize, ItemReport_Serialize, ItemStatus } from '@/api/bindings';
import { batchOutcome, deniedUntouched, itemCount, mergeRetry, retryable, summarizeBatch } from './batch';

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

describe('deniedUntouched', () => {
  it('picks failed items denied access and left untouched', () => {
    const batch = report([
      item(0, 'completed'),
      item(1, 'failed', { codes: ['denied'] }),
      item(2, 'failed', { codes: ['io'] }),
      item(3, 'failed', { codes: ['denied'], affected: true }),
      item(4, 'failed', { codes: ['denied', 'denied'] }),
      item(5, 'partial', { codes: ['denied'], affected: true }),
      item(6, 'failed', { codes: ['denied', 'io'] }),
      item(7, 'notStarted'),
    ]);
    expect(deniedUntouched(batch)).toEqual([1, 4]);
  });

  it('picks nothing from a failure with no errors listed', () => {
    expect(deniedUntouched(report([item(0, 'failed')]))).toEqual([]);
  });
});

describe('mergeRetry', () => {
  it('puts the retried items back in their places, keeping their first index', () => {
    const first = report([item(0, 'completed'), item(1, 'failed', { codes: ['denied'] }), item(2, 'failed', { codes: ['denied'] })]);
    const retry = report([item(0, 'completed'), item(1, 'failed', { codes: ['io'] })]);
    const merged = mergeRetry(first, [1, 2], retry);
    expect(merged.items.map((each) => [each.index, each.status])).toEqual([
      [0, 'completed'],
      [1, 'completed'],
      [2, 'failed'],
    ]);
    expect(merged.items[2]?.errors[0]?.code).toBe('io');
    expect(merged.cancelled).toBe(false);
    expect(first.items[1]?.status).toBe('failed');
  });

  it('is cancelled when either batch was', () => {
    const first = report([item(0, 'failed', { codes: ['denied'] })]);
    expect(mergeRetry(first, [0], report([item(0, 'cancelled')], true)).cancelled).toBe(true);
  });

  it('leaves an item as it was when the retry has no report for it', () => {
    const first = report([item(0, 'failed', { codes: ['denied'] }), item(1, 'failed', { codes: ['denied'] })]);
    const merged = mergeRetry(first, [0, 1], report([item(0, 'completed')]));
    expect(merged.items.map((each) => each.status)).toEqual(['completed', 'failed']);
  });
});

describe('summarizeBatch and batchOutcome', () => {
  it('says nothing about a batch that fully completed', () => {
    const summary = summarizeBatch(report([item(0, 'completed'), item(1, 'completed')]));
    expect(summary).toMatchObject({ total: 2, completed: 2, failed: [], untouched: 0, cancelled: false });
    expect(batchOutcome(summary)).toBeNull();
  });

  it('lists what failed with its first reason', () => {
    const summary = summarizeBatch(
      report([item(0, 'completed'), item(1, 'failed', { codes: ['io', 'denied'] }), item(2, 'partial', { codes: ['denied'] })]),
    );
    expect(summary.failed).toEqual([
      { path: '/src/item-1', name: 'item-1', reason: 'io at item 1' },
      { path: '/src/item-2', name: 'item-2', reason: 'denied at item 2' },
    ]);
    expect(batchOutcome(summary)).toBe('2 of 3 items failed');
  });

  it('counts the items a cancel left alone', () => {
    const summary = summarizeBatch(report([item(0, 'completed'), item(1, 'cancelled'), item(2, 'notStarted')], true));
    expect(summary.untouched).toBe(2);
    expect(batchOutcome(summary)).toBe('Cancelled after 1 item');
  });

  it('gives a failed item without errors a reason all the same', () => {
    expect(summarizeBatch(report([item(0, 'failed')])).failed[0]?.reason).toBe('It could not be completed.');
  });
});

describe('itemCount', () => {
  it('says item or items', () => {
    expect(itemCount(1)).toBe('1 item');
    expect(itemCount(0)).toBe('0 items');
    expect(itemCount(1200)).toBe(`${(1200).toLocaleString()} items`);
  });
});

describe('retryable', () => {
  it('picks the items that didn’t complete and were left untouched', () => {
    const batch = report([
      item(0, 'completed'),
      item(1, 'failed', { codes: ['io'] }),
      item(2, 'partial', { codes: ['io'], affected: true }),
      item(3, 'cancelled'),
      item(4, 'notStarted'),
      item(5, 'failed', { codes: ['io'], affected: true }),
    ]);
    expect(retryable(batch)).toEqual([1, 3, 4]);
  });
});
