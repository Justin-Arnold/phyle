import { describe, expect, it } from 'vitest';
import type { BatchReport_Serialize, CompareSide_Serialize, CompareStatus, Difference_Serialize } from '@/api/bindings';
import {
  chooseAll,
  completedPositions,
  countByStatus,
  EMPTY_PLAN,
  filterRows,
  includedByDefault,
  isIncluded,
  joinRelative,
  joinReports,
  mirrorQuestion,
  planSync,
  rowAction,
  rowKey,
  STATUS_ORDER,
  syncLabel,
  syncSummary,
  withoutNested,
  type SyncDirection,
  type SyncInput,
  type SyncPlan,
} from './folderSync';

const LEFT = '/home/justin/photos';
const RIGHT = '/mnt/backup/photos';

const file = (size: number, modifiedAt = 1_000): CompareSide_Serialize => ({ size, modifiedAt, isDir: false });
const folder = (modifiedAt = 1_000): CompareSide_Serialize => ({ size: null, modifiedAt, isDir: true });

/** A row as the comparison lists it; each side a file of `size` unless given. */
function row(
  relativePath: string,
  status: CompareStatus,
  sides: { left?: CompareSide_Serialize | null; right?: CompareSide_Serialize | null } = {},
): Difference_Serialize {
  const onLeft = status !== 'only_right';
  const onRight = status !== 'only_left';
  const left = sides.left !== undefined ? sides.left : onLeft ? file(10) : null;
  const right = sides.right !== undefined ? sides.right : onRight ? file(20) : null;
  return {
    relativePath,
    name: relativePath.split('/').at(-1) ?? relativePath,
    isDir: (left ?? right)?.isDir ?? false,
    left,
    right,
    status,
  };
}

function input(rows: Difference_Serialize[], change: Partial<SyncInput> = {}): SyncInput {
  return { rows, leftRoot: LEFT, rightRoot: RIGHT, direction: 'to-right', mirror: false, choices: new Map(), ...change };
}

const plan = (change: Partial<SyncPlan>): SyncPlan => ({ ...EMPTY_PLAN, ...change });

describe('rowAction', () => {
  it('copies what the target lacks and replaces what both sides have', () => {
    expect(rowAction('only_left', 'to-right', false)).toBe('copy');
    expect(rowAction('only_right', 'to-left', false)).toBe('copy');
    for (const status of ['left_newer', 'right_newer', 'differs', 'type_conflict'] as const) {
      expect(rowAction(status, 'to-right', false)).toBe('replace');
      expect(rowAction(status, 'to-left', true)).toBe('replace');
    }
  });

  it('sends items only on the target to the Trash in mirror mode, and does nothing with them otherwise', () => {
    expect(rowAction('only_right', 'to-right', false)).toBeNull();
    expect(rowAction('only_right', 'to-right', true)).toBe('trash');
    expect(rowAction('only_left', 'to-left', false)).toBeNull();
    expect(rowAction('only_left', 'to-left', true)).toBe('trash');
  });
});

describe('includedByDefault', () => {
  const defaults = (direction: SyncDirection, mirror: boolean) =>
    Object.fromEntries(STATUS_ORDER.map((status) => [status, includedByDefault(status, direction, mirror)]));

  it('takes what is missing or older on the right when syncing to the right', () => {
    expect(defaults('to-right', false)).toEqual({
      only_left: true,
      only_right: false,
      left_newer: true,
      right_newer: false,
      differs: true,
      type_conflict: false,
    });
  });

  it('takes what is missing or older on the left when syncing to the left', () => {
    expect(defaults('to-left', false)).toEqual({
      only_left: false,
      only_right: true,
      left_newer: false,
      right_newer: true,
      differs: true,
      type_conflict: false,
    });
  });

  it('includes items only on the target in mirror mode only', () => {
    expect(includedByDefault('only_right', 'to-right', true)).toBe(true);
    expect(includedByDefault('only_left', 'to-left', true)).toBe(true);
    // Mirror mode changes nothing else.
    expect(includedByDefault('right_newer', 'to-right', true)).toBe(false);
    expect(includedByDefault('type_conflict', 'to-left', true)).toBe(false);
  });
});

describe('isIncluded and chooseAll', () => {
  const newer = row('a.jpg', 'right_newer');
  const extra = row('old.jpg', 'only_right');

  it('follows a choice made by hand over the default', () => {
    expect(isIncluded(newer, 'to-right', false, new Map())).toBe(false);
    expect(isIncluded(newer, 'to-right', false, new Map([[rowKey(newer), true]]))).toBe(true);
  });

  it('drops a choice once the row’s status changes', () => {
    const chosen = new Map([[rowKey(newer), true]]);
    expect(isIncluded(row('a.jpg', 'type_conflict'), 'to-right', false, chosen)).toBe(false);
  });

  it('never includes an item only on the target outside mirror mode, whatever was chosen', () => {
    const chosen = new Map([[rowKey(extra), true]]);
    expect(isIncluded(extra, 'to-right', false, chosen)).toBe(false);
    expect(isIncluded(extra, 'to-right', true, chosen)).toBe(true);
    expect(isIncluded(extra, 'to-right', true, new Map([[rowKey(extra), false]]))).toBe(false);
  });

  it('sets every row that can take part, and leaves the rest alone', () => {
    const rows = [row('a.jpg', 'only_left'), newer, extra];
    const none = chooseAll(new Map(), rows, 'to-right', false, false);
    expect([...none.keys()]).toEqual([rowKey(rows[0] as Difference_Serialize), rowKey(newer)]);
    expect(rows.map((each) => isIncluded(each, 'to-right', false, none))).toEqual([false, false, false]);
    const all = chooseAll(none, rows, 'to-right', true, true);
    expect(rows.map((each) => isIncluded(each, 'to-right', true, all))).toEqual([true, true, true]);
  });
});

describe('joinRelative', () => {
  it('joins a relative path to a root, the filesystem root included', () => {
    expect(joinRelative(LEFT, 'a/b.jpg')).toBe(`${LEFT}/a/b.jpg`);
    expect(joinRelative('/', 'etc')).toBe('/etc');
  });
});

describe('withoutNested', () => {
  it('leaves out rows inside another row’s folder', () => {
    const rows = [
      { relativePath: 'a' },
      { relativePath: 'a b' },
      { relativePath: 'a.txt' },
      { relativePath: 'a/b' },
      { relativePath: 'a/b/c.jpg' },
      { relativePath: 'ab/c' },
    ];
    expect(withoutNested(rows).map((each) => each.relativePath)).toEqual(['a', 'a b', 'a.txt', 'ab/c']);
  });

  it('keeps items inside a folder that is not itself a row', () => {
    const rows = [{ relativePath: 'sub/a.jpg' }, { relativePath: 'sub/deeper/b.jpg' }];
    expect(withoutNested(rows)).toEqual(rows);
  });
});

describe('planSync', () => {
  const rows = [
    row('a.jpg', 'only_left', { left: file(300) }),
    row('b.jpg', 'left_newer', { left: file(40, 2_000), right: file(40, 1_000) }),
    row('c.jpg', 'right_newer', { left: file(50, 1_000), right: file(60, 2_000) }),
    row('d.jpg', 'differs', { left: file(70), right: file(80) }),
    row('e', 'only_left', { left: folder() }),
    row('f', 'type_conflict', { left: file(5), right: folder() }),
    row('old.jpg', 'only_right'),
    row('sub/g.jpg', 'only_left', { left: file(9) }),
  ];

  it('copies new items whole and replaces older ones, to the right by default', () => {
    expect(planSync(input(rows))).toEqual({
      copies: [
        { from: `${LEFT}/a.jpg`, to: `${RIGHT}/a.jpg` },
        { from: `${LEFT}/b.jpg`, to: `${RIGHT}/b.jpg`, overwrite: true },
        { from: `${LEFT}/d.jpg`, to: `${RIGHT}/d.jpg`, overwrite: true },
        { from: `${LEFT}/e`, to: `${RIGHT}/e` },
        { from: `${LEFT}/sub/g.jpg`, to: `${RIGHT}/sub/g.jpg` },
      ],
      displaced: [],
      mirrored: [],
      bytes: 300 + 40 + 70 + 9,
      folders: 1,
      replacing: 2,
    });
  });

  it('copies the other way to the left', () => {
    const planned = planSync(input(rows, { direction: 'to-left' }));
    expect(planned.copies).toEqual([
      { from: `${RIGHT}/c.jpg`, to: `${LEFT}/c.jpg`, overwrite: true },
      { from: `${RIGHT}/d.jpg`, to: `${LEFT}/d.jpg`, overwrite: true },
      { from: `${RIGHT}/old.jpg`, to: `${LEFT}/old.jpg` },
    ]);
    expect(planned.bytes).toBe(60 + 80 + 20);
    expect(planned.mirrored).toEqual([]);
  });

  it('sends items only on the target to the Trash in mirror mode', () => {
    const planned = planSync(input(rows, { mirror: true }));
    expect(planned.mirrored).toEqual([`${RIGHT}/old.jpg`]);
    expect(planned.copies).toHaveLength(5);
    expect(planSync(input(rows, { direction: 'to-left', mirror: true })).mirrored).toEqual([
      `${LEFT}/a.jpg`,
      `${LEFT}/e`,
      `${LEFT}/sub/g.jpg`,
    ]);
  });

  it('clears the way for a type conflict chosen by hand, then copies onto the free name', () => {
    const conflict = rows[5] as Difference_Serialize;
    const planned = planSync(input([conflict], { choices: new Map([[rowKey(conflict), true]]) }));
    expect(planned).toEqual({
      copies: [{ from: `${LEFT}/f`, to: `${RIGHT}/f` }],
      displaced: [`${RIGHT}/f`],
      mirrored: [],
      bytes: 5,
      folders: 0,
      replacing: 1,
    });
  });

  it('follows the choices made by hand', () => {
    const choices = new Map([
      [rowKey(rows[0] as Difference_Serialize), false],
      [rowKey(rows[2] as Difference_Serialize), true],
    ]);
    const planned = planSync(input(rows, { choices }));
    expect(planned.copies.map((item) => item.to)).toEqual([
      `${RIGHT}/b.jpg`,
      `${RIGHT}/c.jpg`,
      `${RIGHT}/d.jpg`,
      `${RIGHT}/e`,
      `${RIGHT}/sub/g.jpg`,
    ]);
    expect(planned.replacing).toBe(3);
  });

  it('never sends a folder together with items inside it', () => {
    const nested = [row('e', 'only_left', { left: folder() }), row('e/inside.jpg', 'only_left'), row('e/deeper/x', 'only_left')];
    expect(planSync(input(nested)).copies).toEqual([{ from: `${LEFT}/e`, to: `${RIGHT}/e` }]);
    const trashed = [row('x', 'only_right', { right: folder() }), row('x/y.jpg', 'only_right')];
    expect(planSync(input(trashed, { mirror: true })).mirrored).toEqual([`${RIGHT}/x`]);
  });

  it('plans nothing when nothing is included', () => {
    expect(planSync(input([row('old.jpg', 'only_right')]))).toEqual(EMPTY_PLAN);
  });
});

describe('syncSummary', () => {
  const copies = (count: number) => Array.from({ length: count }, (_, index) => ({ from: `/a/${index}`, to: `/b/${index}` }));

  it('says how much is copied, what is replaced and what goes to the Trash', () => {
    const planned = plan({ copies: copies(12), bytes: 340_000_000, replacing: 3, mirrored: ['/b/x', '/b/y'] });
    expect(syncSummary(planned, 'to-right')).toBe('Copy 12 items (340 MB) to the right, replacing 3; move 2 to the Trash');
  });

  it('counts copied folders, whose size isn’t known', () => {
    expect(syncSummary(plan({ copies: copies(3), bytes: 1_200_000, folders: 1 }), 'to-left')).toBe(
      'Copy 3 items (1.2 MB plus 1 folder) to the left',
    );
    expect(syncSummary(plan({ copies: copies(2), folders: 2 }), 'to-right')).toBe('Copy 2 items (2 folders) to the right');
    expect(syncSummary(plan({ copies: copies(1), bytes: 5 }), 'to-right')).toBe('Copy 1 item (5 bytes) to the right');
  });

  it('names the side when the sync only moves items to the Trash', () => {
    expect(syncSummary(plan({ mirrored: ['/b/x'] }), 'to-right')).toBe('Move 1 item on the right to the Trash');
    expect(syncSummary(plan({ mirrored: ['/a/x', '/a/y'] }), 'to-left')).toBe('Move 2 items on the left to the Trash');
  });

  it('says when there is nothing to do', () => {
    expect(syncSummary(EMPTY_PLAN, 'to-right')).toBe('Nothing to sync');
  });
});

describe('syncLabel and mirrorQuestion', () => {
  it('names the source folder and the side it goes to', () => {
    expect(syncLabel(LEFT, 'to-right')).toBe('Syncing “photos” to the right');
    expect(syncLabel('/', 'to-left')).toBe('Syncing “/” to the left');
  });

  it('names one item, and counts more', () => {
    expect(mirrorQuestion([`${RIGHT}/old.jpg`], 'to-right')).toEqual({
      title: 'Move 1 item to the Trash?',
      description: '“old.jpg” is only on the right, so mirroring moves it to the Trash.',
      confirmLabel: 'Sync and Move to Trash',
    });
    const many = mirrorQuestion(['/a/x', '/a/y', '/a/z'], 'to-left');
    expect(many.title).toBe('Move 3 items to the Trash?');
    expect(many.description).toBe('3 items are only on the left, so mirroring moves them to the Trash.');
  });
});

describe('filterRows and countByStatus', () => {
  const rows = [
    row('Holiday/Beach.JPG', 'only_left'),
    row('holiday/notes.txt', 'differs'),
    row('Café/menu.pdf', 'left_newer'),
    row('work/plan.txt', 'only_right'),
  ];

  it('matches text anywhere in the relative path, ignoring case', () => {
    expect(filterRows(rows, { query: '  HOLIDAY ', statuses: new Set() }).map((each) => each.relativePath)).toEqual([
      'Holiday/Beach.JPG',
      'holiday/notes.txt',
    ]);
    expect(filterRows(rows, { query: '.txt', statuses: new Set() })).toHaveLength(2);
  });

  it('matches accented letters typed either way', () => {
    const decomposed = 'café';
    expect(filterRows(rows, { query: decomposed, statuses: new Set() }).map((each) => each.relativePath)).toEqual([
      'Café/menu.pdf',
    ]);
  });

  it('keeps only the statuses picked, with the text as well', () => {
    expect(filterRows(rows, { query: '', statuses: new Set(['only_left', 'only_right']) })).toHaveLength(2);
    expect(filterRows(rows, { query: 'txt', statuses: new Set(['only_right']) }).map((each) => each.relativePath)).toEqual([
      'work/plan.txt',
    ]);
  });

  it('treats the query as plain text', () => {
    expect(filterRows(rows, { query: '*.txt', statuses: new Set() })).toEqual([]);
  });

  it('counts the rows of each status', () => {
    expect(countByStatus(rows)).toEqual({
      only_left: 1,
      only_right: 1,
      left_newer: 1,
      right_newer: 0,
      differs: 1,
      type_conflict: 0,
    });
  });
});

describe('reports', () => {
  const report = (statuses: ('completed' | 'failed')[], cancelled = false): BatchReport_Serialize => ({
    items: statuses.map((status, index) => ({
      index,
      from: `/x/${index}`,
      to: null,
      status,
      affected: status === 'completed',
      errors: [],
    })),
    cancelled,
  });

  it('finds the positions a batch completed', () => {
    expect([...completedPositions(report(['completed', 'failed', 'completed']))]).toEqual([0, 2]);
  });

  it('joins reports in order, numbered through', () => {
    const joined = joinReports([report(['completed']), report(['failed', 'completed'], true)]);
    expect(joined.items.map((item) => [item.index, item.status])).toEqual([
      [0, 'completed'],
      [1, 'failed'],
      [2, 'completed'],
    ]);
    expect(joined.cancelled).toBe(true);
    expect(joinReports([]).items).toEqual([]);
  });
});
