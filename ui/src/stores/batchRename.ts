import { defineStore } from 'pinia';
import { computed, ref, shallowRef } from 'vue';
import { commands } from '@/api/bindings';
import { call } from '@/api/call';
import { itemCount, type FailedItem } from '@/model/batch';
import {
  allDirectlyIn,
  defaultRules,
  leftOver,
  planRenames,
  previewRenames,
  undoSteps,
  type RenameItem,
  type RenamePlan,
  type RenameRules,
  type RenameStep,
} from '@/model/batchRename';
import type { Entry } from '@/model/entry';
import { findJob } from '@/model/jobs';
import { nameOf, parseLocation } from '@/model/paths';
import { folderSource } from '@/sources';
import { useJobs } from './jobs';
import { useNotices } from './notices';
import { canChange, useOperations } from './operations';
import { usePane } from './pane';

interface BatchRenameRequest {
  readonly items: readonly RenameItem[];
  readonly folder: string;
}

/** How often a paused rename looks whether it may go on. */
const PAUSE_CHECK_MS = 150;

/** An undo that failed while putting a batch back, and where each item not yet put back is. */
interface StuckUndo {
  readonly step: RenameStep;
  readonly reason: string;
  readonly left: readonly { readonly item: string; readonly at: string }[];
}

const quoted = (path: string) => `“${nameOf(path)}”`;
const reasonOf = (failure: unknown) => (failure instanceof Error ? failure.message : String(failure));
const withoutStop = (text: string) => text.replace(/\.$/, '');

/**
 * Batch rename: renames many items of one folder at once by rules, with a
 * live preview. The folder's names come from the pane showing it, joined by a
 * fresh listing when the dialog opens and again just before the rename runs,
 * so a name taken since is caught before anything moves.
 */
export const useBatchRename = defineStore('batchRename', () => {
  const jobs = useJobs();
  const notices = useNotices();
  const operations = useOperations();

  const request = shallowRef<BatchRenameRequest | null>(null);
  /** The rules stay as they were left for the rest of the session. */
  const rules = ref<RenameRules>(defaultRules());
  /** The names the last listing of the folder gave. */
  const listed = shallowRef<readonly string[]>([]);
  let starting = false;

  const folderNames = computed<readonly string[]>(() => {
    const current = request.value;
    if (current === null) {
      return [];
    }
    const pane = [usePane('left'), usePane('right')].find((each) => each.location === current.folder);
    return [...(pane?.entries.map((entry) => entry.name) ?? []), ...listed.value];
  });

  const preview = computed(() => {
    const current = request.value;
    return current === null ? null : previewRenames(current.items, rules.value, folderNames.value);
  });

  /** Lists the folder again; if that fails, the pane's names are all there is. */
  async function relist(folder: string): Promise<void> {
    try {
      const listing = await folderSource().list(folder);
      if (request.value?.folder === folder) {
        listed.value = listing.map((entry) => entry.name);
      }
    } catch {
      // The rename itself will say what's wrong with the folder.
    }
  }

  /** Opens the dialog for `entries`, the selected items of `folder` in their shown order. */
  function open(entries: readonly Entry[], folder: string): void {
    if (entries.length === 0 || !canChange(folder)) {
      return;
    }
    const paths = entries.map((entry) => entry.path);
    if ([folder, ...paths].some((path) => parseLocation(path)?.kind === 'archive')) {
      notices.show('Items inside an archive can’t be renamed. Extract them first.', 'error');
      return;
    }
    if (!allDirectlyIn(paths, folder)) {
      notices.show('Batch rename works on items of one folder.', 'error');
      return;
    }
    listed.value = [];
    request.value = {
      items: entries.map((entry) => ({ path: entry.path, name: entry.name, isFolder: entry.kind === 'directory' })),
      folder,
    };
    void relist(folder);
  }

  function close(): void {
    request.value = null;
    listed.value = [];
  }

  /**
   * Renames as the preview shows, after one more look at the folder. A
   * problem that look finds stays in the dialog, marked; otherwise the dialog
   * closes and the rename runs as a job.
   */
  async function rename(): Promise<void> {
    const current = request.value;
    if (current === null || starting || !preview.value?.ready) {
      return;
    }
    starting = true;
    let plan: RenamePlan | null = null;
    try {
      await relist(current.folder);
      const checked = preview.value;
      if (request.value === current && checked?.ready) {
        const token = `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
        plan = planRenames(current.folder, checked.rows, folderNames.value, token);
      }
    } finally {
      starting = false;
    }
    if (plan !== null) {
      close();
      await run(current.folder, plan);
    }
  }

  /** Waits while the job is paused; true once it's asked to cancel. */
  async function stopAsked(id: string): Promise<boolean> {
    for (;;) {
      const status = findJob(jobs.state, id)?.status;
      if (status !== 'pausing' && status !== 'paused') {
        return status === 'cancelling';
      }
      await new Promise((resume) => setTimeout(resume, PAUSE_CHECK_MS));
    }
  }

  /**
   * Undoes `done`, newest first, so the folder ends as it began. Stops at the
   * first undo that fails, since going on could rename onto an item still
   * there, and says which failed and where each item was left.
   */
  async function putBack(done: readonly RenameStep[]): Promise<StuckUndo | null> {
    const undo = undoSteps(done);
    for (const [index, step] of undo.entries()) {
      try {
        await call(commands.entryRename(step.from, step.to, null));
      } catch (failure) {
        return { step, reason: reasonOf(failure), left: leftOver(undo.slice(index)) };
      }
    }
    return null;
  }

  /** Runs the plan's renames as a job, putting everything back if one fails or it's cancelled. */
  async function run(folder: string, plan: RenamePlan): Promise<void> {
    const count = plan.moves.length;
    const id = jobs.begin({ operation: 'batch-rename', label: `Renaming ${itemCount(count)}`, detail: folder });
    const done: RenameStep[] = [];
    let failure: { readonly step: RenameStep; readonly reason: string } | null = null;
    let cancelled = false;
    for (const step of plan.steps) {
      if (await stopAsked(id)) {
        cancelled = true;
        break;
      }
      try {
        await call(commands.entryRename(step.from, step.to, null));
      } catch (error) {
        failure = { step, reason: reasonOf(error) };
        break;
      }
      done.push(step);
    }

    if (failure === null && !cancelled) {
      operations.moveTags(plan.moves);
      await operations.refreshShowing([folder]);
      jobs.end(id, { status: 'completed' });
      notices.show(`Renamed ${itemCount(count)}`);
      return;
    }

    const stuck = await putBack(done);
    await operations.refreshShowing([folder]);
    if (failure === null && stuck === null) {
      jobs.end(id, { status: 'cancelled' });
      return;
    }
    const failed: FailedItem[] =
      failure === null ? [] : [{ path: failure.step.item, name: nameOf(failure.step.item), reason: failure.reason }];
    const what = failure === null ? 'Cancelled' : `Couldn’t rename ${quoted(failure.step.item)}`;
    if (stuck === null) {
      jobs.end(id, { status: 'failed', error: `${what}, so nothing was renamed: ${failure?.reason ?? ''}`, failed });
      return;
    }
    // Some items couldn't be put back: say where each one is.
    for (const { item, at } of stuck.left) {
      if (!failed.some((each) => each.path === at)) {
        failed.push({ path: at, name: nameOf(item), reason: `Left as ${quoted(at)}` });
      }
    }
    const because = failure === null ? '' : ` (${withoutStop(failure.reason)})`;
    jobs.end(id, {
      status: 'failed',
      error: `${what}${because}, and couldn’t put ${quoted(stuck.step.item)} back: ${stuck.reason}`,
      failed,
    });
  }

  return {
    request,
    rules,
    preview,
    isOpen: computed(() => request.value !== null),
    open,
    close,
    rename,
  };
});
