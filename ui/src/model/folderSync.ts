// Syncing two compared folders one way or the other: what each listed
// difference does in a sync, which rows a sync takes unless told otherwise,
// the copies and Trash moves it makes, the line that says what it will do,
// and filtering the list. The rows come from `foldersCompare`.
//
// The comparison never lists anything inside a folder that is on one side
// only, or that is a folder on one side and a file on the other: such a
// folder is one row, and copies or goes to the Trash whole. Only folders on
// both sides are looked into, and they are never rows themselves.

import type {
  BatchItem_Deserialize,
  BatchReport_Serialize,
  CompareStatus,
  Difference_Serialize,
} from '@/api/bindings';
import { itemCount } from './batch';
import { formatSize } from './format';
import { nameOf } from './paths';

/** Which way a sync copies: from the left folder to the right, or back. */
export type SyncDirection = 'to-right' | 'to-left';

/** What a row does when a sync includes it. */
export type RowAction = 'copy' | 'replace' | 'trash';

/** A listed difference, as far as syncing reads it. */
export type SyncRow = Pick<Difference_Serialize, 'relativePath' | 'status' | 'left' | 'right'>;

/** Include choices made by hand, by `rowKey`; every other row takes its default. */
export type IncludeChoices = ReadonlyMap<string, boolean>;

/** How many folder levels below the roots a comparison looks into. */
export const COMPARE_DEPTH = 64;

/** The most rows the window renders at once; the rest are counted. */
export const ROW_LIMIT = 1000;

/** The statuses in the order the window lists them. */
export const STATUS_ORDER: readonly CompareStatus[] = [
  'only_left',
  'only_right',
  'left_newer',
  'right_newer',
  'differs',
  'type_conflict',
];

export const STATUS_LABELS: Readonly<Record<CompareStatus, string>> = {
  only_left: 'Only left',
  only_right: 'Only right',
  left_newer: 'Left newer',
  right_newer: 'Right newer',
  differs: 'Differs',
  type_conflict: 'Type conflict',
};

export const ACTION_LABELS: Readonly<Record<RowAction, string>> = {
  copy: 'Copy',
  replace: 'Replace',
  trash: 'Trash',
};

/** The side a sync copies to: "right" or "left". */
export function targetSide(direction: SyncDirection): 'left' | 'right' {
  return direction === 'to-right' ? 'right' : 'left';
}

/** The side a sync copies from. */
export function sourceSide(direction: SyncDirection): 'left' | 'right' {
  return direction === 'to-right' ? 'left' : 'right';
}

/**
 * What a row does in a sync: an item missing on the target is copied, an
 * item only on the target goes to the Trash in mirror mode, and an item on
 * both sides is replaced by the source's. Null when the row can't take part:
 * an item only on the target, outside mirror mode.
 */
export function rowAction(status: CompareStatus, direction: SyncDirection, mirror: boolean): RowAction | null {
  if (status === 'only_left' || status === 'only_right') {
    const onSource = status === (direction === 'to-right' ? 'only_left' : 'only_right');
    if (onSource) {
      return 'copy';
    }
    return mirror ? 'trash' : null;
  }
  return 'replace';
}

/**
 * Whether a sync includes a row unless told otherwise: items missing on the
 * target, newer on the source, or the same age but a different size are
 * included; items newer on the target, and a file where the target has a
 * folder or the reverse, are not. Items only on the target are included in
 * mirror mode only.
 */
export function includedByDefault(status: CompareStatus, direction: SyncDirection, mirror: boolean): boolean {
  const toRight = direction === 'to-right';
  switch (status) {
    case 'only_left':
      return toRight || mirror;
    case 'only_right':
      return !toRight || mirror;
    case 'left_newer':
      return toRight;
    case 'right_newer':
      return !toRight;
    case 'differs':
      return true;
    case 'type_conflict':
      return false;
  }
}

/** The key a row's include choice is kept under. It holds the status, so a choice lapses when the status changes. */
export function rowKey(row: Pick<SyncRow, 'relativePath' | 'status'>): string {
  return `${row.status}:${row.relativePath}`;
}

/** Whether a sync includes a row: as chosen by hand, else by default. */
export function isIncluded(row: SyncRow, direction: SyncDirection, mirror: boolean, choices: IncludeChoices): boolean {
  if (rowAction(row.status, direction, mirror) === null) {
    return false;
  }
  return choices.get(rowKey(row)) ?? includedByDefault(row.status, direction, mirror);
}

/** `choices` with every row of `rows` that can take part set to `included`. */
export function chooseAll(
  choices: IncludeChoices,
  rows: readonly SyncRow[],
  direction: SyncDirection,
  mirror: boolean,
  included: boolean,
): IncludeChoices {
  const next = new Map(choices);
  for (const row of rows) {
    if (rowAction(row.status, direction, mirror) !== null) {
      next.set(rowKey(row), included);
    }
  }
  return next;
}

/** A path below a compared root, from its `/`-separated relative path. */
export function joinRelative(root: string, relative: string): string {
  return root.endsWith('/') ? `${root}${relative}` : `${root}/${relative}`;
}

/** The folders holding a relative path, outermost first: "a/b/c" gives "a" and "a/b". */
function ancestorsOf(relative: string): string[] {
  const parts = relative.split('/');
  return parts.slice(0, -1).map((_, index) => parts.slice(0, index + 1).join('/'));
}

/**
 * The rows not inside another row's folder, in their order. A folder copied
 * or sent to the Trash takes what it holds along, so nothing inside it is
 * sent as well.
 */
export function withoutNested<T extends Pick<SyncRow, 'relativePath'>>(rows: readonly T[]): T[] {
  const paths = new Set(rows.map((row) => row.relativePath));
  return rows.filter((row) => !ancestorsOf(row.relativePath).some((folder) => paths.has(folder)));
}

/** What a sync does. */
export interface SyncPlan {
  /**
   * The copies, each item whole: a folder missing on the target copies with
   * all it holds. An item replacing a file on the target has `overwrite`.
   */
  readonly copies: readonly BatchItem_Deserialize[];
  /**
   * Items on the target of the other type, a folder where a file goes or the
   * reverse. They go to the Trash first, and the copy takes their place.
   */
  readonly displaced: readonly string[];
  /** Items only on the target, which mirror mode sends to the Trash. */
  readonly mirrored: readonly string[];
  /** The size of the files copied; what copied folders hold isn't known. */
  readonly bytes: number;
  /** How many of the copies are whole folders. */
  readonly folders: number;
  /** How many copies take the place of an item on the target. */
  readonly replacing: number;
}

export const EMPTY_PLAN: SyncPlan = { copies: [], displaced: [], mirrored: [], bytes: 0, folders: 0, replacing: 0 };

export interface SyncInput {
  readonly rows: readonly SyncRow[];
  readonly leftRoot: string;
  readonly rightRoot: string;
  readonly direction: SyncDirection;
  readonly mirror: boolean;
  readonly choices: IncludeChoices;
}

/** The copies and Trash moves that sync the included rows, in the rows' order. */
export function planSync(input: SyncInput): SyncPlan {
  const { direction, mirror, choices } = input;
  const source = sourceSide(direction);
  const sourceRoot = source === 'left' ? input.leftRoot : input.rightRoot;
  const targetRoot = source === 'left' ? input.rightRoot : input.leftRoot;
  const included = withoutNested(input.rows.filter((row) => isIncluded(row, direction, mirror, choices)));

  const copies: BatchItem_Deserialize[] = [];
  const displaced: string[] = [];
  const mirrored: string[] = [];
  let bytes = 0;
  let folders = 0;
  let replacing = 0;

  for (const row of included) {
    const action = rowAction(row.status, direction, mirror);
    const from = joinRelative(sourceRoot, row.relativePath);
    const to = joinRelative(targetRoot, row.relativePath);
    if (action === 'trash') {
      mirrored.push(to);
      continue;
    }
    if (row.status === 'type_conflict') {
      // A copy can't replace a folder with a file or the reverse, so what's
      // there goes to the Trash first and the copy lands on a free name.
      displaced.push(to);
      copies.push({ from, to });
      replacing += 1;
    } else if (action === 'replace') {
      copies.push({ from, to, overwrite: true });
      replacing += 1;
    } else {
      copies.push({ from, to });
    }
    const side = row[source];
    if (side?.isDir) {
      folders += 1;
    } else {
      bytes += side?.size ?? 0;
    }
  }

  return { copies, displaced, mirrored, bytes, folders, replacing };
}

const folderCount = (count: number) => (count === 1 ? '1 folder' : `${count.toLocaleString()} folders`);

/**
 * The line that says what a sync will do: "Copy 12 items (340 MB) to the
 * right, replacing 3; move 2 to the Trash". Copied folders are counted, as
 * their size isn't known.
 */
export function syncSummary(plan: SyncPlan, direction: SyncDirection): string {
  const side = targetSide(direction);
  const parts: string[] = [];
  const copies = plan.copies.length;
  if (copies > 0) {
    const size: string[] = [];
    if (copies > plan.folders) {
      size.push(formatSize(plan.bytes));
    }
    if (plan.folders > 0) {
      size.push(folderCount(plan.folders));
    }
    const replacing = plan.replacing > 0 ? `, replacing ${plan.replacing.toLocaleString()}` : '';
    parts.push(`Copy ${itemCount(copies)} (${size.join(' plus ')}) to the ${side}${replacing}`);
  }
  const trashed = plan.mirrored.length;
  if (trashed > 0) {
    parts.push(
      copies > 0
        ? `move ${trashed.toLocaleString()} to the Trash`
        : `Move ${itemCount(trashed)} on the ${side} to the Trash`,
    );
  }
  return parts.length > 0 ? parts.join('; ') : 'Nothing to sync';
}

/** The job's label: "Syncing “photos” to the right". */
export function syncLabel(sourceRoot: string, direction: SyncDirection): string {
  return `Syncing “${nameOf(sourceRoot) || sourceRoot}” to the ${targetSide(direction)}`;
}

/** What to ask before mirror mode sends `mirrored` to the Trash. */
export function mirrorQuestion(
  mirrored: readonly string[],
  direction: SyncDirection,
): { readonly title: string; readonly description: string; readonly confirmLabel: string } {
  const side = targetSide(direction);
  const [only] = mirrored;
  const description =
    mirrored.length === 1 && only !== undefined
      ? `“${nameOf(only) || only}” is only on the ${side}, so mirroring moves it to the Trash.`
      : `${itemCount(mirrored.length)} are only on the ${side}, so mirroring moves them to the Trash.`;
  return {
    title: `Move ${itemCount(mirrored.length)} to the Trash?`,
    description,
    confirmLabel: 'Sync and Move to Trash',
  };
}

/** How the rows are narrowed: by text in the relative path, and by status. */
export interface RowFilter {
  /** Text the relative path must hold, ignoring case and surrounding spaces; empty keeps every row. */
  readonly query: string;
  /** The statuses kept; empty keeps every status. */
  readonly statuses: ReadonlySet<CompareStatus>;
}

/** Text in the form paths and queries are matched in: composed Unicode, lowercase. */
const fold = (text: string) => text.normalize('NFC').toLowerCase();

/** The rows the filter keeps, in their order. The query is plain text, never a pattern. */
export function filterRows<T extends Pick<SyncRow, 'relativePath' | 'status'>>(rows: readonly T[], filter: RowFilter): T[] {
  const needle = fold(filter.query.trim());
  return rows.filter(
    (row) =>
      (filter.statuses.size === 0 || filter.statuses.has(row.status)) &&
      (needle === '' || fold(row.relativePath).includes(needle)),
  );
}

/** How many rows have each status. */
export function countByStatus(rows: readonly Pick<SyncRow, 'status'>[]): Record<CompareStatus, number> {
  const counts: Record<CompareStatus, number> = {
    only_left: 0,
    only_right: 0,
    left_newer: 0,
    right_newer: 0,
    differs: 0,
    type_conflict: 0,
  };
  for (const row of rows) {
    counts[row.status] += 1;
  }
  return counts;
}

/** The positions, in its input, of the items a batch completed. */
export function completedPositions(report: BatchReport_Serialize): Set<number> {
  return new Set(report.items.filter((item) => item.status === 'completed').map((item) => item.index));
}

/** One report for the batches a sync ran, in order, with the items numbered through. */
export function joinReports(reports: readonly BatchReport_Serialize[]): BatchReport_Serialize {
  const items = reports.flatMap((report) => report.items).map((item, index) => ({ ...item, index }));
  return { items, cancelled: reports.some((report) => report.cancelled) };
}
