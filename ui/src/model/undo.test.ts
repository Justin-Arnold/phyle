import { describe, expect, it } from 'vitest';
import type { BatchReport_Serialize, ItemReport_Serialize, ItemStatus } from '../api/bindings';
import {
  canRedo,
  canUndo,
  emptyUndoHistory,
  historyRecord,
  historyRedo,
  historyUndo,
  redoLabel,
  UNDO_LIMIT,
  undoLabel,
  type DoneOperation,
  type UndoHistory,
} from './undo';

/** Records each operation in turn on an empty history. */
function recorded(...operations: DoneOperation[]): UndoHistory {
  return operations.reduce(historyRecord, emptyUndoHistory);
}

/** Undoes the newest entry, which must exist. */
function undone(history: UndoHistory) {
  const step = historyUndo(history);
  if (step === null) {
    throw new Error('nothing to undo');
  }
  return step;
}

function itemReport(index: number, from: string, to: string | null, status: ItemStatus): ItemReport_Serialize {
  return { index, from, to, status, affected: status === 'partial', errors: [] };
}

const move3: DoneOperation = {
  kind: 'move',
  items: [
    { from: '/a/x', to: '/b/x' },
    { from: '/a/y', to: '/b/y', symlinkMode: 'follow' },
    { from: '/a/z', to: '/b/z', overwrite: true },
  ],
};

describe('an empty history', () => {
  it('has nothing to undo or redo', () => {
    expect(canUndo(emptyUndoHistory)).toBe(false);
    expect(canRedo(emptyUndoHistory, 'trash')).toBe(false);
    expect(historyUndo(emptyUndoHistory)).toBeNull();
    expect(historyRedo(emptyUndoHistory, 'trash')).toBeNull();
    expect(undoLabel(emptyUndoHistory)).toBe('Undo');
    expect(redoLabel(emptyUndoHistory, 'trash')).toBe('Redo');
  });
});

describe('move', () => {
  it('undoes by moving each item back, and redoes by moving it again', () => {
    const history = recorded(move3);
    expect(canUndo(history)).toBe(true);
    expect(undoLabel(history)).toBe('Undo Move of 3 items');

    const undo = undone(history);
    expect(undo.inverse).toEqual({
      kind: 'move',
      items: [
        { from: '/b/x', to: '/a/x' },
        { from: '/b/y', to: '/a/y' },
        { from: '/b/z', to: '/a/z' },
      ],
    });
    expect(canUndo(undo.state)).toBe(false);
    expect(canRedo(undo.state, 'permanent')).toBe(true);
    expect(redoLabel(undo.state, 'trash')).toBe('Redo Move of 3 items');

    const redo = historyRedo(undo.state, 'trash');
    expect(redo?.inverse).toEqual({
      kind: 'move',
      items: [
        { from: '/a/x', to: '/b/x' },
        { from: '/a/y', to: '/b/y', symlinkMode: 'follow' },
        { from: '/a/z', to: '/b/z' },
      ],
    });
    expect(redo?.state).toEqual(history);
  });

  it('names a single item in its label', () => {
    const history = recorded({ kind: 'move', items: [{ from: '/a/report.pdf', to: '/b/report.pdf' }] });
    expect(undoLabel(history)).toBe('Undo Move of “report.pdf”');
  });
});

describe('rename', () => {
  it('undoes and redoes as a move of one item', () => {
    const history = recorded({ kind: 'rename', from: '/a/old.txt', to: '/a/new.txt' });
    expect(undoLabel(history)).toBe('Undo Rename');

    const undo = undone(history);
    expect(undo.inverse).toEqual({ kind: 'move', items: [{ from: '/a/new.txt', to: '/a/old.txt' }] });
    expect(redoLabel(undo.state, 'trash')).toBe('Redo Rename');
    expect(historyRedo(undo.state, 'trash')?.inverse).toEqual({
      kind: 'move',
      items: [{ from: '/a/old.txt', to: '/a/new.txt' }],
    });
  });
});

describe('copy', () => {
  it('undoes by sending the copies to the Trash, and redoes by restoring them', () => {
    const history = recorded({
      kind: 'copy',
      items: [
        { from: '/a/x', to: '/b/x' },
        { from: '/a/y', to: '/b/y-1' },
      ],
    });
    expect(undoLabel(history)).toBe('Undo Copy of 2 items');

    const undo = undone(history);
    expect(undo.inverse).toEqual({ kind: 'trash', paths: ['/b/x', '/b/y-1'] });
    expect(historyRedo(undo.state, 'permanent')?.inverse).toEqual({ kind: 'restore', paths: ['/b/x', '/b/y-1'] });
  });

  it('leaves out copies that replaced an existing item, and says so', () => {
    const history = recorded({
      kind: 'copy',
      items: [
        { from: '/a/x', to: '/b/x', overwrite: true },
        { from: '/a/y', to: '/b/y', overwrite: false },
      ],
    });
    expect(history.undo).toEqual([
      { kind: 'copy', items: [{ from: '/a/y', to: '/b/y' }], overwritten: ['/b/x'], pending: [] },
    ]);
    expect(undone(history).inverse).toEqual({ kind: 'trash', paths: ['/b/y'] });
  });

  it('records nothing when every copy replaced an existing item', () => {
    const before = recorded(move3);
    expect(historyRecord(before, { kind: 'copy', items: [{ from: '/a/x', to: '/b/x', overwrite: true }] })).toBe(before);
  });
});

describe('delete', () => {
  const trashed: DoneOperation = { kind: 'delete', disposal: 'trash', paths: ['/a/x', '/a/y'] };

  it('undoes by restoring from the Trash, and redoes by trashing again', () => {
    const history = recorded(trashed);
    expect(undoLabel(history)).toBe('Undo Delete of 2 items');

    const undo = undone(history);
    expect(undo.inverse).toEqual({ kind: 'restore', paths: ['/a/x', '/a/y'] });
    expect(historyRedo(undo.state, 'trash')?.inverse).toEqual({ kind: 'trash', paths: ['/a/x', '/a/y'] });
  });

  it('offers to redo a delete only while deleting still goes to the Trash', () => {
    const { state } = undone(recorded(trashed));
    expect(canRedo(state, 'trash')).toBe(true);
    expect(redoLabel(state, 'trash')).toBe('Redo Delete of 2 items');

    expect(canRedo(state, 'permanent')).toBe(false);
    expect(historyRedo(state, 'permanent')).toBeNull();
    expect(redoLabel(state, 'permanent')).toBe('Redo');
  });

  it('does not record a permanent delete', () => {
    const before = recorded(move3);
    const after = historyRecord(before, { kind: 'delete', disposal: 'permanent', paths: ['/a/x'] });
    expect(after).toBe(before);
    expect(undoLabel(after)).toBe('Undo Move of 3 items');
  });
});

describe('local files only', () => {
  it('does not record an operation that touches a remote or an archive', () => {
    const operations: DoneOperation[] = [
      { kind: 'copy', items: [{ from: '/a/x', to: 'remote://nas/x' }] },
      { kind: 'copy', items: [{ from: 'archive:///a/b.zip!/x', to: '/a/x' }] },
      { kind: 'move', items: [{ from: '/a/x', to: '/b/x' }, { from: 'remote://nas/y', to: '/b/y' }] },
      { kind: 'rename', from: 'remote://nas/a', to: 'remote://nas/b' },
      { kind: 'delete', disposal: 'trash', paths: ['remote://nas/a'] },
    ];
    for (const operation of operations) {
      expect(historyRecord(emptyUndoHistory, operation)).toBe(emptyUndoHistory);
    }
  });
});

describe('the history', () => {
  it('keeps the newest 50 entries', () => {
    const operations = Array.from({ length: UNDO_LIMIT + 5 }, (_, index): DoneOperation => ({
      kind: 'rename',
      from: `/a/${index}`,
      to: `/a/${index}-renamed`,
    }));
    const history = recorded(...operations);
    expect(history.undo).toHaveLength(UNDO_LIMIT);
    expect(history.undo[0]).toEqual({ kind: 'rename', items: [{ from: '/a/5', to: '/a/5-renamed' }], pending: [] });
  });

  it('clears the redo list when something new is recorded', () => {
    const { state } = undone(recorded(move3));
    expect(canRedo(state, 'trash')).toBe(true);

    const after = historyRecord(state, { kind: 'rename', from: '/a/p', to: '/a/q' });
    expect(after.redo).toEqual([]);
    expect(canRedo(after, 'trash')).toBe(false);
  });

  it('undoes and redoes in order, newest first', () => {
    const history = recorded(
      { kind: 'rename', from: '/a/1', to: '/a/one' },
      { kind: 'rename', from: '/a/2', to: '/a/two' },
    );
    const first = undone(history);
    expect(first.inverse).toEqual({ kind: 'move', items: [{ from: '/a/two', to: '/a/2' }] });
    const second = undone(first.state);
    expect(second.inverse).toEqual({ kind: 'move', items: [{ from: '/a/one', to: '/a/1' }] });

    const redone = historyRedo(second.state, 'trash');
    expect(redone?.inverse).toEqual({ kind: 'move', items: [{ from: '/a/1', to: '/a/one' }] });
  });

  it('leaves the history it was given alone', () => {
    const history = recorded(move3);
    undone(history);
    historyRecord(history, { kind: 'rename', from: '/a/p', to: '/a/q' });
    expect(history.undo).toHaveLength(1);
    expect(history.redo).toHaveLength(0);
  });
});

describe('partly failed batches', () => {
  const items = [
    { from: '/a/done', to: '/b/done' },
    { from: '/a/failed', to: '/b/failed' },
    { from: '/a/cancelled', to: '/b/cancelled' },
    { from: '/a/waiting', to: '/b/waiting' },
    { from: '/a/partial', to: '/b/partial' },
    { from: '/a/renamed', to: '/b/renamed' },
  ];
  const report: BatchReport_Serialize = {
    cancelled: true,
    items: [
      itemReport(0, '/a/done', '/b/done', 'completed'),
      itemReport(1, '/a/failed', '/b/failed', 'failed'),
      itemReport(2, '/a/cancelled', '/b/cancelled', 'cancelled'),
      itemReport(3, '/a/waiting', '/b/waiting', 'notStarted'),
      itemReport(4, '/a/partial', '/b/partial', 'partial'),
      itemReport(5, '/a/renamed', '/b/renamed-1', 'completed'),
    ],
  };

  it('records only the completed items and keeps the rest as pending', () => {
    const history = recorded({ kind: 'move', items, report });
    expect(history.undo).toEqual([
      {
        kind: 'move',
        items: [
          { from: '/a/done', to: '/b/done' },
          { from: '/a/renamed', to: '/b/renamed-1' },
        ],
        pending: report.items.slice(1, 5),
      },
    ]);
    expect(undoLabel(history)).toBe('Undo Move of 2 items');
    expect(undone(history).inverse).toEqual({
      kind: 'move',
      items: [
        { from: '/b/done', to: '/a/done' },
        { from: '/b/renamed-1', to: '/a/renamed' },
      ],
    });
  });

  it('does the same for copies and deletes', () => {
    const copied = recorded({ kind: 'copy', items, report });
    expect(undone(copied).inverse).toEqual({ kind: 'trash', paths: ['/b/done', '/b/renamed-1'] });

    const deleteReport: BatchReport_Serialize = {
      cancelled: false,
      items: [itemReport(0, '/a/x', null, 'failed'), itemReport(1, '/a/y', null, 'completed')],
    };
    const deleted = recorded({ kind: 'delete', disposal: 'trash', paths: ['/a/x', '/a/y'], report: deleteReport });
    expect(deleted.undo[0]).toEqual({ kind: 'delete', paths: ['/a/y'], pending: [deleteReport.items[0]] });
    expect(undone(deleted).inverse).toEqual({ kind: 'restore', paths: ['/a/y'] });
  });

  it('counts an item the report leaves out as not started', () => {
    const history = recorded({
      kind: 'move',
      items: items.slice(0, 2),
      report: { cancelled: true, items: [itemReport(0, '/a/done', '/b/done', 'completed')] },
    });
    expect(history.undo[0]?.pending).toEqual([itemReport(1, '/a/failed', '/b/failed', 'notStarted')]);
  });

  it('records nothing when no item completed', () => {
    const history = recorded({
      kind: 'move',
      items: items.slice(1, 3),
      report: {
        cancelled: true,
        items: [itemReport(0, '/a/failed', '/b/failed', 'failed'), itemReport(1, '/a/cancelled', '/b/cancelled', 'cancelled')],
      },
    });
    expect(history).toBe(emptyUndoHistory);
  });
});
