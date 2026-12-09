// Reading the backend's report of a copy, move or delete, item by item:
// which items a sudo retry may run again, how the retry's report goes back in
// place, and what failed, for the jobs list.

import type { BatchReport_Serialize, ItemReport_Serialize } from '@/api/bindings';
import { nameOf } from './paths';

/** An item that didn't complete, and why. */
export interface FailedItem {
  readonly path: string;
  readonly name: string;
  readonly reason: string;
}

export interface BatchSummary {
  readonly total: number;
  readonly completed: number;
  /** Items that failed, or partly failed, with the first reason for each. */
  readonly failed: readonly FailedItem[];
  /** Items left alone because the batch was cancelled first. */
  readonly untouched: number;
  readonly cancelled: boolean;
}

/**
 * The positions of the items a sudo retry may run again: those that failed
 * only because access was denied, and that the backend left untouched.
 */
export function deniedUntouched(report: BatchReport_Serialize): number[] {
  const positions: number[] = [];
  report.items.forEach((item, position) => {
    if (
      item.status === 'failed' &&
      !item.affected &&
      item.errors.length > 0 &&
      item.errors.every((error) => error.code === 'denied')
    ) {
      positions.push(position);
    }
  });
  return positions;
}

/**
 * The positions of the items safe to run again: those that didn't complete
 * and that the backend left untouched, so nothing is done twice.
 */
export function retryable(report: BatchReport_Serialize): number[] {
  const positions: number[] = [];
  report.items.forEach((item, position) => {
    if (item.status !== 'completed' && !item.affected) {
      positions.push(position);
    }
  });
  return positions;
}

/**
 * `first` with the items at `positions` replaced, in turn, by the items of
 * the retry's report, which ran just those items in that order. Each keeps its
 * place and index in the first batch.
 */
export function mergeRetry(
  first: BatchReport_Serialize,
  positions: readonly number[],
  retry: BatchReport_Serialize,
): BatchReport_Serialize {
  const items: ItemReport_Serialize[] = first.items.slice();
  positions.forEach((position, step) => {
    const again = retry.items[step];
    const before = items[position];
    if (again && before) {
      items[position] = { ...again, index: before.index };
    }
  });
  return { items, cancelled: first.cancelled || retry.cancelled };
}

/** What a report adds up to. */
export function summarizeBatch(report: BatchReport_Serialize): BatchSummary {
  let completed = 0;
  let untouched = 0;
  const failed: FailedItem[] = [];
  for (const item of report.items) {
    if (item.status === 'completed') {
      completed += 1;
    } else if (item.status === 'failed' || item.status === 'partial') {
      const reason = item.errors[0]?.message ?? 'It could not be completed.';
      failed.push({ path: item.from, name: nameOf(item.from) || item.from, reason });
    } else {
      untouched += 1;
    }
  }
  return { total: report.items.length, completed, failed, untouched, cancelled: report.cancelled };
}

/** "1 item", "3 items". */
export function itemCount(count: number): string {
  return count === 1 ? '1 item' : `${count.toLocaleString()} items`;
}

/**
 * One line on how a batch went, or null when every item completed:
 * "2 of 5 items failed", with "cancelled" in front when the batch was cancelled.
 */
export function batchOutcome(summary: BatchSummary): string | null {
  if (summary.completed === summary.total && !summary.cancelled) {
    return null;
  }
  const parts: string[] = [];
  if (summary.cancelled) {
    parts.push(`Cancelled after ${itemCount(summary.completed)}`);
  }
  if (summary.failed.length > 0) {
    const failed = summary.failed.length;
    parts.push(`${failed.toLocaleString()} of ${itemCount(summary.total)} failed`);
  }
  return parts.length > 0 ? parts.join('; ') : null;
}
