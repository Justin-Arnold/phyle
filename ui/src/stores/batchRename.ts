import { defineStore } from 'pinia';
import { computed, ref, shallowRef } from 'vue';
import { itemCount } from '@/model/batch';
import {
  allDirectlyIn,
  defaultRules,
  planRenames,
  previewRenames,
  type RenameItem,
  type RenamePlan,
  type RenameRules,
} from '@/model/batchRename';
import type { Entry } from '@/model/entry';
import { parseLocation } from '@/model/paths';
import { folderSource } from '@/sources';
import { useJobs } from './jobs';
import { useNotices } from './notices';
import { canChange, useOperations } from './operations';
import { usePane } from './pane';

interface BatchRenameRequest {
  readonly items: readonly RenameItem[];
  readonly folder: string;
}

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

  /**
   * Runs the plan's renames as a job, which puts everything back if one
   * fails or it's cancelled. Tags move once every rename is done.
   */
  async function run(folder: string, plan: RenamePlan): Promise<void> {
    const count = plan.moves.length;
    const label = `Renaming ${itemCount(count)}`;
    try {
      const ended = await jobs.run({ request: { kind: 'rename', steps: [...plan.steps] }, label, detail: folder });
      if (ended.status === 'completed') {
        operations.moveTags(plan.moves);
        notices.show(`Renamed ${itemCount(count)}`);
      }
      await operations.refreshShowing([folder]);
    } catch (failure) {
      notices.failed(`Couldn’t start ${label}`, failure);
    }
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
