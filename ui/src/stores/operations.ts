import { defineStore } from 'pinia';
import { computed, shallowRef } from 'vue';
import { commands, type BatchReport_Serialize, type Disposal, type TagShift } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { reportOf, runBatchWithSudo, withSudo } from '@/api/sudo';
import { batchOutcome, itemCount, summarizeBatch } from '@/model/batch';
import { deleteQuestion, splitForDelete } from '@/model/deleting';
import type { Entry } from '@/model/entry';
import { childPath, nameOf, parentOf, parseLocation } from '@/model/paths';
import { uniqueChildName } from '@/model/transfer';
import {
  canRedo,
  canUndo,
  emptyUndoHistory,
  historyRecord,
  historyRedo,
  historyUndo,
  redoLabel,
  undoLabel,
  type DoneOperation,
  type HistoryAction,
  type UndoHistory,
} from '@/model/undo';
import { SYNTHETIC_ROOT } from '@/sources';
import { useDialogs } from './dialogs';
import { useJobs } from './jobs';
import { useLibrary } from './library';
import { useNotices } from './notices';
import { usePane, type PaneStore } from './pane';
import { useSettings } from './settings';

/** Why a name can't be used for an item, or null when it can. */
export function nameProblem(name: string): string | null {
  if (name.trim() === '') {
    return 'A name can’t be empty.';
  }
  if (name.includes('/')) {
    return 'A name can’t contain “/”.';
  }
  if (name === '.' || name === '..') {
    return `“${name}” can’t be used as a name.`;
  }
  if (name.includes('\0')) {
    return 'A name can’t contain a NUL character.';
  }
  return null;
}

/** The part of a name a rename selects: all of a folder's, a file's up to its extension. */
export function stemRange(name: string, isFolder: boolean): readonly [number, number] {
  if (isFolder) {
    return [0, name.length];
  }
  let firstKept = 0;
  while (name[firstKept] === '.') {
    firstKept += 1;
  }
  const dot = name.lastIndexOf('.');
  return dot > firstKept ? [0, dot] : [0, name.length];
}

/** Whether operations on files can run here: in the app, on real folders. */
export function canChange(path: string): boolean {
  return inDesktopApp() && path !== '' && path !== SYNTHETIC_ROOT && !path.startsWith(`${SYNTHETIC_ROOT}/`);
}

const quoted = (path: string) => `“${nameOf(path) || path}”`;

/**
 * Rename, new folder and file, delete, and undo and redo of what can be
 * undone. Copy and move live in the transfers store and record their undo
 * here too.
 */
export const useOperations = defineStore('operations', () => {
  const dialogs = useDialogs();
  const jobs = useJobs();
  const notices = useNotices();
  const settings = useSettings();
  const history = shallowRef<UndoHistory>(emptyUndoHistory);

  /** Records an operation that ran, for undo. */
  function record(operation: DoneOperation): void {
    history.value = historyRecord(history.value, operation);
  }

  /** Reloads `folders` where a pane shows them, open in place included, for remotes, which aren't watched. */
  async function refreshShowing(folders: readonly (string | null)[]): Promise<void> {
    const wanted = [...new Set(folders.filter((folder): folder is string => folder !== null))];
    await Promise.all(
      [usePane('left'), usePane('right')].flatMap((pane) =>
        wanted.filter((folder) => pane.showsFolder(folder)).map((folder) => pane.reloadFolder(folder)),
      ),
    );
  }

  /** Carries tags along with items that moved; a failure only loses the tags. */
  function moveTags(moves: readonly TagShift[]): void {
    if (moves.length > 0) {
      void call(commands.tagsMove([...moves]))
        .then(() => useLibrary().loadTags())
        .catch(() => {});
    }
  }

  function refuseInArchive(path: string, what: string): boolean {
    if (parseLocation(path)?.kind === 'archive') {
      notices.show(`Items inside an archive can’t be ${what}. Extract them first.`, 'error');
      return true;
    }
    return false;
  }

  /** Asks what to do when a rename's new name is taken: keep both, replace, or nothing. */
  async function renameClash(entry: Entry, existing: Entry, folder: string, taken: Set<string>): Promise<string | null> {
    const type = (item: Entry) => (item.kind === 'directory' ? ('folder' as const) : ('file' as const));
    const bothFiles = type(entry) === 'file' && type(existing) === 'file';
    const reply = await dialogs.conflict({
      name: existing.name,
      destination: folder,
      incoming: { path: entry.path, type: type(entry), size: entry.size, modifiedAt: entry.modifiedAt },
      existing: { path: existing.path, type: type(existing), size: existing.size, modifiedAt: existing.modifiedAt },
      keepBothName: uniqueChildName(existing.name, taken),
      choices: bothFiles ? ['keep-both', 'replace', 'cancel'] : ['keep-both', 'cancel'],
      others: 0,
      canCompare: bothFiles && parseLocation(folder)?.kind === 'local',
    });
    if (reply === null || reply.answer === 'cancel' || reply.answer === 'skip') {
      return null;
    }
    return reply.answer;
  }

  /** Renames the focused item in `pane`, asking for the new name. */
  async function rename(pane: PaneStore): Promise<void> {
    const entry = pane.focused;
    const folder = pane.location;
    if (!entry || !canChange(entry.path) || refuseInArchive(entry.path, 'renamed')) {
      return;
    }
    const isFolder = entry.kind === 'directory';
    const typed = await dialogs.prompt({
      title: isFolder ? 'Rename folder' : 'Rename file',
      confirmLabel: 'Rename',
      value: entry.name,
      selection: stemRange(entry.name, isFolder),
    });
    if (typed === null || typed === entry.name) {
      return;
    }
    const problem = nameProblem(typed);
    if (problem) {
      notices.show(problem, 'error');
      return;
    }
    const parent = parentOf(entry.path) ?? folder;
    let target = childPath(parent, typed);
    if (target === null) {
      notices.show(`“${typed}” can’t be used as a name.`, 'error');
      return;
    }
    let replace = false;
    // The item may be inside a folder open in place, so its own folder's items are the ones to clash with.
    const siblings = pane.entriesIn(parent) ?? [];
    const existing = siblings.find((item) => item.name === typed && item.path !== entry.path);
    if (existing) {
      const taken = new Set(siblings.map((item) => item.name));
      const answer = await renameClash(entry, existing, parent, taken);
      if (answer === null) {
        return;
      }
      replace = answer === 'replace';
      if (answer === 'keep-both') {
        target = childPath(parent, uniqueChildName(typed, taken));
      }
    }
    if (target === null) {
      return;
    }
    const to = target;
    try {
      if (replace) {
        // Replacing goes through a move, the one command that may overwrite.
        const items = [{ from: entry.path, to, overwrite: true }];
        const result = await runBatchWithSudo(items, `Renaming ${quoted(entry.path)}`, (item) => [item.from, item.to], (batch, password) =>
          call(commands.itemsMove([...batch], null, password, null)),
        );
        if (result.error) {
          throw result.error;
        }
        record({ kind: 'move', items, report: result.report });
      } else {
        await withSudo([entry.path, to], `Renaming ${quoted(entry.path)}`, (password) =>
          call(commands.entryRename(entry.path, to, password)),
        );
        record({ kind: 'rename', from: entry.path, to });
      }
    } catch (failure) {
      notices.failed(`Couldn’t rename ${quoted(entry.path)}`, failure);
      return;
    }
    moveTags([{ from: entry.path, to }]);
    jobs.log({ id: jobs.newLogId('rename'), operation: 'rename', label: `Renamed to ${quoted(to)}`, status: 'completed', path: to });
    await refreshShowing([parent]);
    pane.focusPath(to);
  }

  /** Makes a new folder or empty file in the folder `pane` shows, asking for its name. */
  async function create(pane: PaneStore, kind: 'folder' | 'file'): Promise<void> {
    const folder = pane.location;
    if (!canChange(folder) || refuseInArchive(folder, 'added')) {
      return;
    }
    const taken = new Set(pane.entries.map((item) => item.name));
    const suggested = uniqueChildName(kind === 'folder' ? 'New Folder' : 'New File', taken);
    const typed = await dialogs.prompt({
      title: kind === 'folder' ? 'New folder' : 'New file',
      confirmLabel: 'Create',
      value: suggested,
      selection: [0, suggested.length],
    });
    if (typed === null) {
      return;
    }
    const problem = nameProblem(typed);
    const path = problem ? null : childPath(folder, typed);
    if (path === null) {
      notices.show(problem ?? `“${typed}” can’t be used as a name.`, 'error');
      return;
    }
    if (taken.has(typed)) {
      notices.show(`“${typed}” already exists here.`, 'error');
      return;
    }
    try {
      await withSudo([path], `Creating ${quoted(path)}`, (password) =>
        call(kind === 'folder' ? commands.folderCreate(path, password) : commands.fileCreate(path, password)),
      );
    } catch (failure) {
      const exists = failure instanceof PhyleError && failure.code === 'exists';
      notices.failed(`Couldn’t create ${quoted(path)}`, exists ? new Error('Something with that name already exists.') : failure);
      return;
    }
    jobs.log({
      id: jobs.newLogId(`create-${kind}`),
      operation: `create-${kind}`,
      label: `Created ${quoted(path)}`,
      status: 'completed',
      path,
    });
    await refreshShowing([folder]);
    pane.focusPath(path);
  }

  /**
   * Deletes the selection in `pane`: local items to the Trash or for good, as
   * the setting says; remote items for good. Asks first as the settings say,
   * and always for remote items.
   */
  async function remove(pane: PaneStore): Promise<void> {
    const paths = pane.selectedPaths.filter(canChange);
    if (paths.length === 0) {
      return;
    }
    const split = splitForDelete(paths);
    if (split.readOnly.length > 0) {
      notices.show('Items inside an archive can’t be deleted.', 'error');
      return;
    }
    const disposal: Disposal = settings.settings.deleteMode;
    const question = deleteQuestion(split, disposal);
    if (question.always || settings.settings.confirmDelete) {
      const ok = await dialogs.confirm({ ...question, danger: true });
      if (!ok) {
        return;
      }
    }
    const toTrash = disposal === 'trash' && split.remote.length === 0;
    const label = toTrash ? `Moving ${itemCount(paths.length)} to the Trash` : `Deleting ${itemCount(paths.length)}`;
    const id = jobs.begin({ operation: 'delete', label, detail: pane.location });
    const run = (batch: readonly string[], password: string | null) =>
      call(commands.itemsDelete([...batch], disposal, password));
    try {
      // Only a permanent delete of local items may retry with sudo.
      const result =
        disposal === 'permanent'
          ? await runBatchWithSudo(paths, `Deleting ${itemCount(paths.length)}`, (path) => [path], run)
          : await reportOf(run(paths, null));
      finishBatch(id, result.report, result.error);
      record({ kind: 'delete', disposal, paths, report: result.report });
    } catch (failure) {
      jobs.end(id, { status: 'failed', error: failure instanceof Error ? failure.message : String(failure) });
    }
    await refreshShowing([pane.location]);
  }

  /** Ends a batch job from its report: completed, cancelled, or failed with its failed items. */
  function finishBatch(id: string, report: BatchReport_Serialize, error: PhyleError | null, retry?: () => void): void {
    const summary = summarizeBatch(report);
    if (error === null) {
      jobs.end(id, { status: 'completed' });
    } else if (report.cancelled || error.code === 'cancelled') {
      jobs.end(id, { status: 'cancelled', failed: summary.failed });
    } else {
      // One item failing says why; more say how many.
      const [only] = summary.failed;
      const reason = summary.total === 1 && only ? only.reason : (batchOutcome(summary) ?? error.message);
      jobs.end(id, {
        status: 'failed',
        error: reason,
        failed: summary.failed,
        ...(retry ? { retry } : {}),
      });
    }
  }

  /** Runs what undo or redo asks for. */
  async function runAction(action: HistoryAction): Promise<void> {
    switch (action.kind) {
      case 'move':
        await call(commands.itemsMove(action.items, null, null, null));
        moveTags(action.items.map(({ from, to }) => ({ from, to })));
        return;
      case 'trash':
        await call(commands.itemsDelete(action.paths, 'trash', null));
        return;
      case 'restore':
        await call(commands.itemsRestore(action.paths));
        return;
    }
  }

  /** Folders an action changes, to reload the panes showing them. */
  function foldersOf(action: HistoryAction): (string | null)[] {
    if (action.kind === 'move') {
      return action.items.flatMap(({ from, to }) => [parentOf(from), parentOf(to)]);
    }
    return action.paths.map(parentOf);
  }

  async function undo(): Promise<void> {
    const step = historyUndo(history.value);
    if (!step) {
      notices.show('Nothing to undo');
      return;
    }
    // "Undo Move of “a.txt”" names what is undone after its first word.
    const what = undoLabel(history.value).slice('Undo '.length);
    try {
      await runAction(step.inverse);
      history.value = step.state;
      notices.show(`Undone: ${what}`);
    } catch (failure) {
      notices.failed(`Couldn’t undo ${what}`, failure);
    }
    await refreshShowing(foldersOf(step.inverse));
  }

  async function redo(): Promise<void> {
    const step = historyRedo(history.value, settings.settings.deleteMode);
    if (!step) {
      notices.show('Nothing to redo');
      return;
    }
    const what = redoLabel(history.value, settings.settings.deleteMode).slice('Redo '.length);
    try {
      await runAction(step.inverse);
      history.value = step.state;
      notices.show(`Redone: ${what}`);
    } catch (failure) {
      notices.failed(`Couldn’t redo ${what}`, failure);
    }
    await refreshShowing(foldersOf(step.inverse));
  }

  return {
    history,
    canUndo: computed(() => canUndo(history.value)),
    canRedo: computed(() => canRedo(history.value, settings.settings.deleteMode)),
    undoLabel: computed(() => undoLabel(history.value)),
    redoLabel: computed(() => redoLabel(history.value, settings.settings.deleteMode)),
    record,
    refreshShowing,
    moveTags,
    finishBatch,
    rename,
    create,
    remove,
    undo,
    redo,
  };
});

