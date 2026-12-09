import { describe, expect, it } from 'vitest';
import {
  answerConflict,
  defaultTransferMode,
  FILE_ANSWERS,
  FOLDER_ANSWERS,
  keepBothName,
  nextConflict,
  planTransfer,
  transferBatch,
  uniqueChildName,
  type ListedItem,
  type TransferPlan,
  type TransferRequest,
  type TransferSource,
} from './transfer';

function file(path: string, modifiedAt: number | null = 100): TransferSource {
  return { path, name: path.slice(path.lastIndexOf('/') + 1), kind: 'file', modifiedAt };
}

function folder(path: string): TransferSource {
  return { path, name: path.slice(path.lastIndexOf('/') + 1), kind: 'directory', modifiedAt: 100 };
}

function listed(name: string, kind: ListedItem['kind'] = 'file', modifiedAt: number | null = 100): ListedItem {
  return { name, kind, modifiedAt };
}

function request(overrides: Partial<TransferRequest>): TransferRequest {
  return { sources: [], destination: '/dest', mode: 'copy', listing: [], symlinks: 'preserve', ...overrides };
}

/** Plans a transfer that must not be refused. */
function plan(overrides: Partial<TransferRequest>): TransferPlan {
  const result = planTransfer(request(overrides));
  if (!result.ok) {
    throw new Error(`refused: ${result.refusal.reason}`);
  }
  return result.plan;
}

describe('defaultTransferMode', () => {
  const none = { ctrl: false, alt: false, shift: false };

  it('moves on one device and copies across devices', () => {
    expect(defaultTransferMode(true, none)).toBe('move');
    expect(defaultTransferMode(false, none)).toBe('copy');
  });

  it('lets Ctrl or Alt copy and Shift move', () => {
    expect(defaultTransferMode(true, { ...none, ctrl: true })).toBe('copy');
    expect(defaultTransferMode(true, { ...none, alt: true })).toBe('copy');
    expect(defaultTransferMode(false, { ...none, shift: true })).toBe('move');
  });
});

describe('uniqueChildName', () => {
  it('keeps a free name', () => {
    expect(uniqueChildName('a.txt', new Set(['b.txt']))).toBe('a.txt');
  });

  it('appends a number to the whole name, extension included', () => {
    expect(uniqueChildName('a.txt', new Set(['a.txt']))).toBe('a.txt-1');
    expect(uniqueChildName('a.txt', new Set(['a.txt', 'a.txt-1', 'a.txt-2']))).toBe('a.txt-3');
    expect(uniqueChildName('photos', new Set(['photos']))).toBe('photos-1');
  });

  it('compares names case-sensitively', () => {
    expect(uniqueChildName('a.txt', new Set(['A.txt']))).toBe('a.txt');
  });

  it('calls a blank name "item", as the backend does', () => {
    expect(uniqueChildName('  ', new Set())).toBe('item');
    expect(uniqueChildName('', new Set(['item']))).toBe('item-1');
  });

  it('keeps counting past 999', () => {
    const taken = new Set(['a', ...Array.from({ length: 999 }, (_, index) => `a-${index + 1}`)]);
    expect(uniqueChildName('a', taken)).toBe('a-1000');
  });
});

describe('planTransfer refusals', () => {
  it('refuses an empty selection', () => {
    expect(planTransfer(request({ sources: [] }))).toEqual({ ok: false, refusal: { reason: 'empty-selection' } });
  });

  it('refuses a destination that is no location', () => {
    expect(planTransfer(request({ sources: [file('/a/x')], destination: 'relative/dir' }))).toEqual({
      ok: false,
      refusal: { reason: 'invalid-destination', destination: 'relative/dir' },
    });
  });

  it('refuses a name that cannot sit in a folder', () => {
    const bad = { path: '/a/x', name: 'x/y', kind: 'file' } as const;
    expect(planTransfer(request({ sources: [bad] }))).toEqual({
      ok: false,
      refusal: { reason: 'invalid-name', paths: ['/a/x'] },
    });
  });

  it('refuses a folder into itself or anything inside it, for copy and move', () => {
    const sources = [folder('/home/j/photos'), file('/home/j/a.txt')];
    for (const mode of ['copy', 'move'] as const) {
      for (const destination of ['/home/j/photos', '/home/j/photos/2026', '/home/j/photos/2026/']) {
        expect(planTransfer(request({ sources, destination, mode }))).toEqual({
          ok: false,
          refusal: { reason: 'into-itself', paths: ['/home/j/photos'] },
        });
      }
    }
  });

  it('does not mistake a similar name for a parent', () => {
    expect(planTransfer(request({ sources: [folder('/home/j/photos')], destination: '/home/j/photos-old' })).ok).toBe(true);
  });

  it('refuses items that already sit in the destination', () => {
    const sources = [file('/home/j/a.txt'), file('/home/k/b.txt'), folder('/home/j/docs')];
    for (const mode of ['copy', 'move'] as const) {
      expect(planTransfer(request({ sources, destination: '/home/j/', mode }))).toEqual({
        ok: false,
        refusal: { reason: 'onto-itself', paths: ['/home/j/a.txt', '/home/j/docs'] },
      });
    }
  });
});

describe('planTransfer without conflicts', () => {
  it('is ready at once and sends every item under its own name', () => {
    const ready = plan({ sources: [file('/a/x.txt'), folder('/a/pics')], destination: '/dest/', mode: 'move' });
    expect(ready.status).toBe('ready');
    expect(ready.destination).toBe('/dest');
    expect(ready.conflicts).toEqual([]);
    expect(nextConflict(ready)).toBeNull();
    expect(transferBatch(ready)).toEqual({
      items: [
        { from: '/a/x.txt', to: '/dest/x.txt', overwrite: false, symlinkMode: 'preserve' },
        { from: '/a/pics', to: '/dest/pics', overwrite: false, symlinkMode: 'preserve' },
      ],
      skipped: [],
    });
  });

  it('compares names case-sensitively', () => {
    const ready = plan({ sources: [file('/a/x.txt')], listing: [listed('X.txt')] });
    expect(ready.status).toBe('ready');
  });

  it('carries the symlink policy on each item, and always resolves on a remote', () => {
    const sources = [file('/a/x.txt')];
    expect(transferBatch(plan({ sources, symlinks: 'follow' }))?.items[0]?.symlinkMode).toBe('follow');
    expect(transferBatch(plan({ sources, symlinks: 'preserve' }))?.items[0]?.symlinkMode).toBe('preserve');

    const remote = plan({ sources, destination: 'remote://nas/share', symlinks: 'preserve' });
    expect(remote.symlinks).toBe('follow');
    expect(transferBatch(remote)?.items).toEqual([
      { from: '/a/x.txt', to: 'remote://nas/share/x.txt', overwrite: false, symlinkMode: 'follow' },
    ]);
  });
});

describe('conflicts', () => {
  it('names both sides as file or folder and groups by either being a folder', () => {
    const asking = plan({
      sources: [file('/a/x.txt', 200), folder('/a/pics'), file('/a/notes'), folder('/a/song.mp3')],
      listing: [listed('x.txt', 'file', 100), listed('pics', 'directory'), listed('notes', 'directory'), listed('song.mp3', 'symlink')],
    });

    expect(asking.status).toBe('asking');
    expect(asking.next).toBe(0);
    expect(asking.conflicts.map((conflict) => [conflict.name, conflict.incoming.type, conflict.existing.type, conflict.group])).toEqual([
      ['x.txt', 'file', 'file', 'file'],
      ['pics', 'folder', 'folder', 'folder'],
      ['notes', 'file', 'folder', 'folder'],
      ['song.mp3', 'folder', 'file', 'folder'],
    ]);
    expect(asking.conflicts[0]).toEqual({
      item: 0,
      name: 'x.txt',
      incoming: { type: 'file', modifiedAt: 200, path: '/a/x.txt' },
      existing: { type: 'file', modifiedAt: 100, plannedBy: null },
      group: 'file',
      choices: FILE_ANSWERS,
      answer: null,
    });
    expect(asking.conflicts[1]?.choices).toEqual(['skip', 'keep-both', 'cancel']);
    expect(transferBatch(asking)).toBeNull();
  });

  it('asks about each conflict in turn and leaves the plan it was given alone', () => {
    const first = plan({ sources: [file('/a/x'), file('/a/y'), file('/a/z')], listing: [listed('x'), listed('z')] });
    expect(nextConflict(first)?.name).toBe('x');

    const second = answerConflict(first, 0, 'skip');
    expect(nextConflict(second)?.name).toBe('z');
    expect(second.next).toBe(1);
    expect(first.next).toBe(0);
    expect(first.conflicts[0]?.answer).toBeNull();

    const done = answerConflict(second, 1, 'replace');
    expect(done.status).toBe('ready');
    expect(done.next).toBeNull();
    expect(transferBatch(done)).toEqual({
      items: [
        { from: '/a/y', to: '/dest/y', overwrite: false, symlinkMode: 'preserve' },
        { from: '/a/z', to: '/dest/z', overwrite: true, symlinkMode: 'preserve' },
      ],
      skipped: [{ path: '/a/x', name: 'x', reason: 'skip' }],
    });
  });

  it('keeps both under the first free name', () => {
    const asking = plan({ sources: [file('/a/a.txt')], listing: [listed('a.txt'), listed('a.txt-1')] });
    expect(transferBatch(answerConflict(asking, 0, 'keep-both'))?.items).toEqual([
      { from: '/a/a.txt', to: '/dest/a.txt-2', overwrite: false, symlinkMode: 'preserve' },
    ]);
  });

  it('gives two incoming items unique names one after the other', () => {
    const asking = plan({
      sources: [file('/x/a.txt'), file('/y/a.txt')],
      listing: [listed('a.txt'), listed('a.txt-2')],
    });
    expect(asking.conflicts).toHaveLength(2);

    const done = answerConflict(asking, 0, 'keep-both', { applyToAll: true });
    expect(done.status).toBe('ready');
    expect(transferBatch(done)?.items.map((item) => item.to)).toEqual(['/dest/a.txt-1', '/dest/a.txt-3']);
  });

  it('replaces only a newer item with "if newer"', () => {
    const listing = [listed('old', 'file', 100), listed('same', 'file', 200), listed('new', 'file', 300), listed('unknown', 'file', null)];
    const sources = [file('/a/old', 200), file('/a/same', 200), file('/a/new', 200), file('/a/unknown', 200)];
    const done = answerConflict(plan({ sources, listing }), 0, 'if-newer', { applyToAll: true });

    expect(transferBatch(done)).toEqual({
      items: [{ from: '/a/old', to: '/dest/old', overwrite: true, symlinkMode: 'preserve' }],
      skipped: [
        { path: '/a/same', name: 'same', reason: 'not-newer' },
        { path: '/a/new', name: 'new', reason: 'not-newer' },
        { path: '/a/unknown', name: 'unknown', reason: 'not-newer' },
      ],
    });
  });

  it('replaces only an older item with "if older"', () => {
    const listing = [listed('old', 'file', 100), listed('same', 'file', 200), listed('new', 'file', 300)];
    const sources = [file('/a/old', 200), file('/a/same', 200), file('/a/new', 200)];
    const done = answerConflict(plan({ sources, listing }), 0, 'if-older', { applyToAll: true });

    expect(transferBatch(done)).toEqual({
      items: [{ from: '/a/new', to: '/dest/new', overwrite: true, symlinkMode: 'preserve' }],
      skipped: [
        { path: '/a/old', name: 'old', reason: 'not-older' },
        { path: '/a/same', name: 'same', reason: 'not-older' },
      ],
    });
  });

  it('only lets a folder conflict be cancelled, skipped or kept both', () => {
    const asking = plan({ sources: [folder('/a/pics')], listing: [listed('pics', 'directory')] });
    for (const answer of ['replace', 'if-newer', 'if-older'] as const) {
      expect(answerConflict(asking, 0, answer)).toBe(asking);
    }
    expect(transferBatch(answerConflict(asking, 0, 'keep-both'))?.items[0]?.to).toBe('/dest/pics-1');
  });

  it('keeps "Apply to all" apart for file and folder conflicts', () => {
    const asking = plan({
      sources: [file('/a/x'), folder('/a/pics'), file('/a/y'), folder('/a/docs')],
      listing: [listed('x'), listed('pics', 'directory'), listed('y'), listed('docs', 'directory')],
    });

    const filesAnswered = answerConflict(asking, 0, 'replace', { applyToAll: true });
    expect(filesAnswered.applyToAll).toEqual({ file: 'replace', folder: null });
    expect(filesAnswered.conflicts.map((conflict) => conflict.answer)).toEqual(['replace', null, 'replace', null]);
    expect(nextConflict(filesAnswered)?.name).toBe('pics');

    const done = answerConflict(filesAnswered, 1, 'skip', { applyToAll: true });
    expect(done.status).toBe('ready');
    expect(transferBatch(done)).toEqual({
      items: [
        { from: '/a/x', to: '/dest/x', overwrite: true, symlinkMode: 'preserve' },
        { from: '/a/y', to: '/dest/y', overwrite: true, symlinkMode: 'preserve' },
      ],
      skipped: [
        { path: '/a/pics', name: 'pics', reason: 'skip' },
        { path: '/a/docs', name: 'docs', reason: 'skip' },
      ],
    });
  });

  it('lets a single answer stand over "Apply to all"', () => {
    const asking = plan({ sources: [file('/a/x'), file('/a/y')], listing: [listed('x'), listed('y')] });
    const second = answerConflict(asking, 1, 'keep-both');
    const done = answerConflict(second, 0, 'skip', { applyToAll: true });
    expect(done.conflicts.map((conflict) => conflict.answer)).toEqual(['skip', 'keep-both']);
  });

  it('cancels the whole plan', () => {
    const asking = plan({ sources: [file('/a/x'), file('/a/y')], listing: [listed('x'), listed('y')] });
    const cancelled = answerConflict(asking, 0, 'cancel', { applyToAll: true });
    expect(cancelled.status).toBe('cancelled');
    expect(cancelled.next).toBeNull();
    expect(cancelled.applyToAll).toEqual({ file: null, folder: null });
    expect(transferBatch(cancelled)).toBeNull();
    expect(answerConflict(cancelled, 1, 'skip')).toBe(cancelled);
  });

  it('ignores an index with no conflict', () => {
    const asking = plan({ sources: [file('/a/x')], listing: [listed('x')] });
    expect(answerConflict(asking, 3, 'skip')).toBe(asking);
  });
});

describe('clashes within one batch', () => {
  it('finds two incoming items with the same name and allows no replace between them', () => {
    const asking = plan({ sources: [file('/x/a.txt'), file('/y/a.txt')] });
    expect(asking.conflicts).toEqual([
      {
        item: 1,
        name: 'a.txt',
        incoming: { type: 'file', modifiedAt: 100, path: '/y/a.txt' },
        existing: { type: 'file', modifiedAt: 100, plannedBy: 0 },
        group: 'file',
        choices: FOLDER_ANSWERS,
        answer: null,
      },
    ]);
    expect(answerConflict(asking, 0, 'replace')).toBe(asking);
    expect(transferBatch(answerConflict(asking, 0, 'keep-both'))?.items.map((item) => item.to)).toEqual([
      '/dest/a.txt',
      '/dest/a.txt-1',
    ]);
  });

  it('asks rather than apply a remembered answer the clash does not allow', () => {
    const asking = plan({ sources: [file('/x/a.txt'), file('/y/b'), file('/z/a.txt')], listing: [listed('b')] });
    const answered = answerConflict(asking, 0, 'replace', { applyToAll: true });
    expect(answered.status).toBe('asking');
    expect(nextConflict(answered)?.item).toBe(2);
  });

  it('finds a clash with a name an earlier item kept both under', () => {
    const asking = plan({ sources: [file('/x/a.txt'), file('/y/a.txt-1')], listing: [listed('a.txt')] });
    expect(asking.conflicts).toHaveLength(1);

    const answered = answerConflict(asking, 0, 'keep-both');
    expect(answered.conflicts).toHaveLength(2);
    expect(nextConflict(answered)?.existing.plannedBy).toBe(0);
    expect(nextConflict(answered)?.choices).toEqual(FOLDER_ANSWERS);
  });

  it('drops an answer that a later clash no longer allows', () => {
    const asking = plan({ sources: [file('/x/a.txt'), file('/y/a.txt')], listing: [listed('a.txt')] });
    // Item 2 is answered while item 1 waits, so it clashes with the listed file.
    const secondReplaced = answerConflict(asking, 1, 'replace');
    expect(secondReplaced.conflicts[1]?.answer).toBe('replace');

    // Once item 1 replaces the listed file, item 2 clashes with item 1.
    const both = answerConflict(secondReplaced, 0, 'replace');
    expect(both.conflicts[1]?.existing.plannedBy).toBe(0);
    expect(both.conflicts[1]?.answer).toBeNull();
    expect(both.status).toBe('asking');
  });
});

describe('keepBothName', () => {
  it('gives the name the batch would send under Keep Both', () => {
    const asking = plan({ sources: [file('/src/a.txt')], listing: [listed('a.txt'), listed('a.txt-1')] });
    expect(keepBothName(asking, 0)).toBe('a.txt-2');
    const batch = transferBatch(answerConflict(asking, 0, 'keep-both'));
    expect(batch?.items[0]?.to).toBe('/dest/a.txt-2');
  });

  it('counts names earlier items of the batch will take', () => {
    const asking = plan({
      sources: [file('/one/a.txt-1'), file('/two/a.txt')],
      listing: [listed('a.txt')],
    });
    expect(nextConflict(asking)?.item).toBe(1);
    expect(keepBothName(asking, asking.next ?? -1)).toBe('a.txt-2');
  });

  it('is null for a conflict that can’t keep both, or no conflict', () => {
    const asking = plan({ sources: [file('/src/a.txt')], listing: [listed('a.txt')] });
    expect(keepBothName(asking, 5)).toBeNull();
  });
});
