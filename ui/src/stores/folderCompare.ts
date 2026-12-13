import { defineStore } from 'pinia';
import { computed, ref, shallowRef } from 'vue';
import { commands, type CompareStatus, type Comparison_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import { itemsRun, renumbered } from '@/model/batch';
import {
  chooseAll,
  COMPARE_DEPTH,
  countByStatus,
  EMPTY_PLAN,
  filterRows,
  isIncluded,
  mirrorQuestion,
  planSync,
  rowAction,
  rowKey,
  sourceSide,
  syncLabel,
  syncSummary,
  type IncludeChoices,
  type RowAction,
  type SyncDirection,
  type SyncRow,
} from '@/model/folderSync';
import { parseLocation } from '@/model/paths';
import { useDialogs } from './dialogs';
import { useJobs, type JobEnding } from './jobs';
import { useNotices } from './notices';
import { canChange, useOperations } from './operations';
import { useSettings } from './settings';
import { useWorkspace } from './workspace';

/** The two folders compared, as the panes showed them. */
interface ComparedFolders {
  readonly left: string;
  readonly right: string;
}

const messageOf = (failure: unknown) => (failure instanceof Error ? failure.message : String(failure));

/**
 * Comparing the folders the two panes show, and syncing them either way:
 * copying what the target lacks or has older, and in mirror mode sending
 * what only the target has to the Trash. The window shows while folders are
 * set; a sync runs as a job, can be undone, and keeps running if the window
 * closes.
 */
export const useFolderCompare = defineStore('folderCompare', () => {
  const dialogs = useDialogs();
  const jobs = useJobs();
  const notices = useNotices();
  const operations = useOperations();
  const settings = useSettings();

  const folders = shallowRef<ComparedFolders | null>(null);
  /** The last comparison of the folders open, null until one comes in. */
  const comparison = shallowRef<Comparison_Serialize | null>(null);
  /** Why the last comparison failed. */
  const problem = ref<string | null>(null);
  const comparing = ref(false);
  const syncing = ref(false);
  const includeHidden = ref(false);
  /** Whether files of the same size and time are read to check they're the same. */
  const compareContents = ref(false);
  const direction = ref<SyncDirection>('to-right');
  const mirror = ref(false);
  /** Include choices made by hand; every other row takes its default. */
  const choices = shallowRef<IncludeChoices>(new Map());
  const query = ref('');
  /** The statuses shown; empty shows them all. */
  const statuses = shallowRef<ReadonlySet<CompareStatus>>(new Set());
  /** Counts comparisons, so only the latest one's result is kept. */
  let latest = 0;

  const isOpen = computed(() => folders.value !== null);
  const rows = computed(() => comparison.value?.entries ?? []);
  const shown = computed(() => filterRows(rows.value, { query: query.value, statuses: statuses.value }));
  const counts = computed(() => countByStatus(rows.value));
  const plan = computed(() => {
    const found = comparison.value;
    if (found === null) {
      return EMPTY_PLAN;
    }
    return planSync({
      rows: found.entries,
      leftRoot: found.leftRoot,
      rightRoot: found.rightRoot,
      direction: direction.value,
      mirror: mirror.value,
      choices: choices.value,
    });
  });
  const summary = computed(() => syncSummary(plan.value, direction.value));
  const canSync = computed(
    () =>
      comparison.value !== null &&
      !comparing.value &&
      !syncing.value &&
      (plan.value.copies.length > 0 || plan.value.mirrored.length > 0),
  );

  /** Compares the folders open again, keeping the choices made by hand. */
  async function compare(): Promise<void> {
    const open = folders.value;
    if (open === null) {
      return;
    }
    latest += 1;
    const ticket = latest;
    comparing.value = true;
    problem.value = null;
    try {
      const found = await call(
        commands.foldersCompare(open.left, open.right, {
          includeHidden: includeHidden.value,
          maxDepth: COMPARE_DEPTH,
          compareContents: compareContents.value,
        }),
      );
      if (ticket === latest) {
        comparison.value = found;
      }
    } catch (failure) {
      if (ticket === latest) {
        comparison.value = null;
        problem.value = messageOf(failure);
      }
    } finally {
      if (ticket === latest) {
        comparing.value = false;
      }
    }
  }

  /**
   * Opens the window on two folders, the left pane's and the right's, and
   * compares them. Only local folders can be compared; anything else gets a
   * notice and no window.
   */
  function open(left: string, right: string): void {
    const leftAt = parseLocation(left);
    const rightAt = parseLocation(right);
    if (leftAt?.kind !== 'local' || rightAt?.kind !== 'local' || !canChange(left) || !canChange(right)) {
      notices.show('Only local folders can be compared. Remotes and archives can’t.', 'error');
      return;
    }
    if (leftAt.path === rightAt.path) {
      notices.show('Both panes show the same folder. Open another folder in one of them to compare.', 'error');
      return;
    }
    folders.value = { left, right };
    comparison.value = null;
    problem.value = null;
    includeHidden.value = settings.settings.showHidden;
    direction.value = 'to-right';
    mirror.value = false;
    choices.value = new Map();
    query.value = '';
    statuses.value = new Set();
    void compare();
  }

  /** Closes the window and gives the active pane its focus back. A sync running carries on. */
  function close(): void {
    if (folders.value === null) {
      return;
    }
    folders.value = null;
    comparison.value = null;
    problem.value = null;
    comparing.value = false;
    // A comparison still running is dropped when it comes in.
    latest += 1;
    const workspace = useWorkspace();
    requestAnimationFrame(() => workspace.focusPane(workspace.activePane));
  }

  /** Syncs the other way. Choices made by hand were for the old direction, so they go. */
  function setDirection(next: SyncDirection): void {
    if (next !== direction.value) {
      direction.value = next;
      choices.value = new Map();
    }
  }

  function setMirror(on: boolean): void {
    mirror.value = on;
  }

  /** Compares again with or without hidden items. */
  function setIncludeHidden(on: boolean): void {
    if (on !== includeHidden.value) {
      includeHidden.value = on;
      void compare();
    }
  }

  /** Compares again, reading the contents of files that look the same, or not. */
  function setCompareContents(on: boolean): void {
    if (on !== compareContents.value) {
      compareContents.value = on;
      void compare();
    }
  }

  function toggleStatus(status: CompareStatus): void {
    const next = new Set(statuses.value);
    if (!next.delete(status)) {
      next.add(status);
    }
    statuses.value = next;
  }

  /** What a row does in the sync as set up now; null when it can't take part. */
  function actionOf(row: SyncRow): RowAction | null {
    return rowAction(row.status, direction.value, mirror.value);
  }

  function included(row: SyncRow): boolean {
    return isIncluded(row, direction.value, mirror.value, choices.value);
  }

  function include(row: SyncRow, on: boolean): void {
    choices.value = new Map(choices.value).set(rowKey(row), on);
  }

  /** Includes or leaves out every row the filter shows. */
  function includeShown(on: boolean): void {
    choices.value = chooseAll(choices.value, shown.value, direction.value, mirror.value, on);
  }

  /**
   * Syncs the included rows as one job. Items of the other type that copies
   * replace, and in mirror mode items only on the target, go to the Trash
   * first, asking before mirror mode does; then the copies run, retrying with
   * sudo where access is denied. Both steps can be undone, the copies first.
   * Afterwards both panes reload and the folders are compared again.
   */
  async function sync(): Promise<void> {
    const open = folders.value;
    const found = comparison.value;
    if (open === null || found === null || !canSync.value) {
      return;
    }
    const planned = plan.value;
    const way = direction.value;
    if (planned.mirrored.length > 0) {
      const ok = await dialogs.confirm({ ...mirrorQuestion(planned.mirrored, way), danger: true });
      if (!ok || folders.value !== open || syncing.value) {
        return;
      }
    }

    const source = sourceSide(way) === 'left' ? found.leftRoot : found.rightRoot;
    const target = sourceSide(way) === 'left' ? found.rightRoot : found.leftRoot;
    const label = syncLabel(source, way);
    const toTrash = [...planned.displaced, ...planned.mirrored];
    const copies = planned.copies;
    const maxConcurrency = settings.settings.parallelTransfers === 'off' ? 1 : null;

    // Each run is recorded for undo: the sync's trash and copies, and a
    // retry's copies.
    const settle = async (ended: JobEnding): Promise<void> => {
      const outcome = ended.outcome;
      if (outcome?.kind === 'synced') {
        if (toTrash.length > 0) {
          operations.record({ kind: 'delete', disposal: 'trash', paths: toTrash, report: outcome.trashed });
        }
        if (outcome.copied.items.length > 0) {
          operations.record({ kind: 'copy', items: itemsRun(copies, outcome.copied), report: renumbered(outcome.copied) });
        }
      } else if (outcome?.kind === 'batch') {
        operations.record({ kind: 'copy', items: itemsRun(copies, outcome.report), report: renumbered(outcome.report) });
      }
      await operations.refreshShowing([open.left, open.right]);
      // The window may have closed meanwhile, or opened on other folders.
      if (folders.value?.left === open.left && folders.value.right === open.right) {
        await compare();
      }
    };

    syncing.value = true;
    try {
      await jobs.run(
        { request: { kind: 'sync', trash: toTrash, items: [...copies], maxConcurrency }, label, detail: `from ${source} to ${target}` },
        { settle, asRoot: label },
      );
    } catch (failure) {
      notices.failed(`Couldn’t start ${label}`, failure);
    } finally {
      syncing.value = false;
    }
  }

  return {
    folders,
    isOpen,
    comparison,
    problem,
    comparing,
    syncing,
    includeHidden,
    compareContents,
    direction,
    mirror,
    choices,
    query,
    statuses,
    rows,
    shown,
    counts,
    plan,
    summary,
    canSync,
    open,
    close,
    compare,
    setDirection,
    setMirror,
    setIncludeHidden,
    setCompareContents,
    toggleStatus,
    actionOf,
    included,
    include,
    includeShown,
    sync,
  };
});
