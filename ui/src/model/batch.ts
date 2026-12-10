// Reading the backend's report of a copy, move or delete, item by item, and
// counting items in words.

import type { BatchItem_Deserialize, BatchReport_Serialize, Outcome_Serialize } from '@/api/bindings';

/** An item that didn't complete, and why. */
export interface FailedItem {
  readonly path: string;
  readonly name: string;
  readonly reason: string;
}

/**
 * The items a run carried out, in its report's order: each found in `items`
 * by where it goes from and to, since a retry's report numbers only the
 * items it ran.
 */
export function itemsRun(items: readonly BatchItem_Deserialize[], report: BatchReport_Serialize): BatchItem_Deserialize[] {
  return report.items.map(
    (reported) =>
      items.find((item) => item.from === reported.from && item.to === (reported.to ?? item.to)) ?? {
        from: reported.from,
        to: reported.to ?? '',
      },
  );
}

/** `report` numbered from 0 in its own order, to go with `itemsRun`. */
export function renumbered(report: BatchReport_Serialize): BatchReport_Serialize {
  return { ...report, items: report.items.map((item, index) => ({ ...item, index })) };
}

/** The report of a finished job that ran item by item, or null. */
export function reportOf(outcome: Outcome_Serialize | null): BatchReport_Serialize | null {
  return outcome?.kind === 'batch' ? outcome.report : null;
}

/** "1 item", "3 items". */
export function itemCount(count: number): string {
  return count === 1 ? '1 item' : `${count.toLocaleString()} items`;
}
