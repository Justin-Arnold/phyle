import { defineStore } from 'pinia';
import { shallowRef } from 'vue';
import { commands, type BatchItem_Deserialize } from '@/api/bindings';
import { call } from '@/api/call';
import { runBatchWithSudo } from '@/api/sudo';
import { itemCount, retryable } from '@/model/batch';
import { dropMode, type DropModifiers } from '@/model/drop';
import type { Entry } from '@/model/entry';
import { childPath, nameOf, parentOf, parseLocation } from '@/model/paths';
import {
  answerConflict,
  keepBothName,
  nextConflict,
  planTransfer,
  transferBatch,
  uniqueChildName,
  type ListedItem,
  type SymlinkPolicy,
  type TransferMode,
  type TransferPlan,
  type TransferRefusal,
  type TransferSource,
} from '@/model/transfer';
import { folderSource } from '@/sources';
import { useDialogs, type ConflictItem } from './dialogs';
import { useJobs } from './jobs';
import { useNotices } from './notices';
import { canChange, nameProblem, stemRange, useOperations } from './operations';
import type { PaneStore } from './pane';
import { useSettings } from './settings';

/** Files picked with Copy or Cut, waiting to be pasted. */
interface Clipboard {
  readonly mode: TransferMode;
  readonly paths: readonly string[];
}

const quoted = (path: string) => `“${nameOf(path) || path}”`;
const isLocal = (path: string) => parseLocation(path)?.kind === 'local';

/** What to say when a transfer can't be planned. */
function refusalText(refusal: TransferRefusal, mode: TransferMode): string {
  const verb = mode === 'copy' ? 'copy' : 'move';
  switch (refusal.reason) {
    case 'empty-selection':
      return `Nothing to ${verb}.`;
    case 'invalid-destination':
      return `Can’t ${verb} to ${refusal.destination}.`;
    case 'invalid-name':
      return `${quoted(refusal.paths[0] ?? '')} has a name that can’t be used there.`;
    case 'into-itself':
      return `Can’t ${verb} ${quoted(refusal.paths[0] ?? '')} into itself.`;
    case 'onto-itself':
      return refusal.paths.length === 1
        ? `${quoted(refusal.paths[0] ?? '')} is already in that folder.`
        : `${itemCount(refusal.paths.length)} are already in that folder.`;
  }
}

/** A source for planning, from its listing entry. */
function sourceOf(entry: Pick<Entry, 'path' | 'name' | 'kind' | 'modifiedAt'>): TransferSource {
  return { path: entry.path, name: entry.name, kind: entry.kind, modifiedAt: entry.modifiedAt };
}

/**
 * Copying and moving: F5 and F6 to the other pane, the clipboard, Shift+F5's
 * copy under a new name, and drops. Each asks about name clashes first, then
 * runs as a job; local copies and moves can be undone.
 */
export const useTransfers = defineStore('transfers', () => {
  const dialogs = useDialogs();
  const jobs = useJobs();
  const notices = useNotices();
  const operations = useOperations();
  const settings = useSettings();
  const clipboard = shallowRef<Clipboard | null>(null);

  /** Listing entries for `paths`: from `known` where it has them, else looked up. */
  async function entriesFor(paths: readonly string[], known: readonly Entry[]): Promise<Entry[]> {
    const byPath = new Map(known.map((entry) => [entry.path, entry]));
    const missing = paths.filter((path) => !byPath.has(path));
    const details = await Promise.all(
      missing.map((path) =>
        call(commands.entryDetails(path, null))
          .then((found) => ({ ...found, name: nameOf(path) || path, isHidden: found.isHidden, tagColor: null }))
          .catch(() => null),
      ),
    );
    for (const found of details) {
      if (found) {
        byPath.set(found.path, found as Entry);
      }
    }
    return paths.map((path) => byPath.get(path)).filter((entry): entry is Entry => entry !== undefined);
  }

  /** Asks whether symlinks are copied as links or as what they point to; null if cancelled. */
  async function symlinkPolicy(sources: readonly Entry[], destination: string): Promise<SymlinkPolicy | null> {
    if (!sources.some((entry) => entry.isSymlink) || !isLocal(destination)) {
      return 'preserve';
    }
    const links = sources.filter((entry) => entry.isSymlink).length;
    const choice = await dialogs.choose({
      title: links === 1 ? 'Copy a symbolic link' : `Copy ${links} symbolic links`,
      description:
        'Preserve Links copies each link as a link. Resolve Targets copies the file or folder each link points to.',
      choices: [
        { id: 'follow', label: 'Resolve Targets' },
        { id: 'preserve', label: 'Preserve Links' },
      ],
    });
    return choice === 'preserve' || choice === 'follow' ? choice : null;
  }

  /** One side of a clash, for the dialog. */
  function side(path: string, entry: Pick<Entry, 'kind' | 'size' | 'modifiedAt'> | undefined): ConflictItem {
    return {
      path,
      type: entry?.kind === 'directory' ? 'folder' : 'file',
      size: entry?.size ?? null,
      modifiedAt: entry?.modifiedAt ?? null,
    };
  }

  /** Asks about each clash in turn; the answered plan, or null if cancelled. */
  async function resolveClashes(
    start: TransferPlan,
    sources: readonly Entry[],
    listing: readonly Entry[],
  ): Promise<TransferPlan | null> {
    let plan = start;
    while (plan.status === 'asking') {
      const conflict = nextConflict(plan);
      const index = plan.next;
      if (conflict === null || index === null) {
        break;
      }
      const incoming = sources[conflict.item];
      const plannedBy = conflict.existing.plannedBy;
      const existingEntry = plannedBy === null ? listing.find((entry) => entry.name === conflict.name) : sources[plannedBy];
      const existingPath =
        plannedBy === null ? (childPath(plan.destination, conflict.name) ?? '') : (sources[plannedBy]?.path ?? '');
      const others = plan.conflicts.filter(
        (other, at) => at !== index && other.answer === null && other.group === conflict.group,
      ).length;
      const bothFiles = conflict.group === 'file';
      const reply = await dialogs.conflict({
        name: conflict.name,
        destination: plan.destination,
        incoming: side(conflict.incoming.path, incoming),
        existing: side(existingPath, existingEntry),
        keepBothName: keepBothName(plan, index) ?? conflict.name,
        choices: conflict.choices,
        others,
        canCompare: bothFiles && plannedBy === null && isLocal(conflict.incoming.path) && isLocal(existingPath),
      });
      if (reply === null || reply.answer === 'cancel') {
        return null;
      }
      plan = answerConflict(plan, index, reply.answer, { applyToAll: reply.applyToAll });
    }
    return plan.status === 'ready' ? plan : null;
  }

  /** Runs a batch as a job, and records it for undo. */
  async function runBatch(mode: TransferMode, items: readonly BatchItem_Deserialize[], destination: string): Promise<void> {
    const verb = mode === 'copy' ? 'Copying' : 'Moving';
    const only = items.length === 1 ? items[0] : undefined;
    const label = only ? `${verb} ${quoted(only.from)}` : `${verb} ${itemCount(items.length)}`;
    // The journal keeps where the items came from as well as where they went.
    const sources = new Set(items.map((item) => parentOf(item.from)));
    const [from] = sources;
    const detail = sources.size === 1 && from ? `from ${from} to ${destination}` : `from ${sources.size} folders to ${destination}`;
    const id = jobs.begin({ operation: mode, label, detail });
    const concurrency = settings.settings.parallelTransfers === 'off' ? 1 : null;
    const run = (batch: readonly BatchItem_Deserialize[], password: string | null) =>
      call(
        mode === 'copy'
          ? commands.itemsCopy([...batch], id, password, concurrency)
          : commands.itemsMove([...batch], id, password, concurrency),
      );
    try {
      const result = await runBatchWithSudo(items, label, (item) => [item.from, item.to], run);
      const again = retryable(result.report)
        .map((position) => items[position])
        .filter((item): item is BatchItem_Deserialize => item !== undefined);
      operations.finishBatch(
        id,
        result.report,
        result.error,
        again.length > 0 ? () => void runBatch(mode, again, destination) : undefined,
      );
      operations.record({ kind: mode, items, report: result.report });
      if (mode === 'move') {
        const moved = result.report.items
          .filter((item) => item.status === 'completed' && item.to !== null)
          .map((item) => ({ from: item.from, to: item.to ?? '' }));
        operations.moveTags(moved);
      }
    } catch (failure) {
      jobs.end(id, { status: 'failed', error: failure instanceof Error ? failure.message : String(failure) });
    }
    await operations.refreshShowing([destination, ...items.map((item) => parentOf(item.from))]);
  }

  /**
   * Copies or moves `paths` into `destination`, asking about symlinks and
   * name clashes first. `known` gives listing entries the paths may come
   * from, so they needn't be looked up.
   */
  async function transfer(
    paths: readonly string[],
    destination: string,
    mode: TransferMode,
    known: readonly Entry[] = [],
  ): Promise<void> {
    const wanted = paths.filter(canChange);
    if (wanted.length === 0 || !canChange(destination)) {
      return;
    }
    if (parseLocation(destination)?.kind === 'archive') {
      notices.show('Archives are read-only here: extract them to change what they hold.', 'error');
      return;
    }
    if (mode === 'move' && wanted.some((path) => parseLocation(path)?.kind === 'archive')) {
      notices.show('Items inside an archive can only be copied out.', 'error');
      return;
    }
    let listing: readonly Entry[];
    let sources: Entry[];
    try {
      [listing, sources] = await Promise.all([folderSource().list(destination), entriesFor(wanted, known)]);
    } catch (failure) {
      notices.failed(`Couldn’t read ${destination}`, failure);
      return;
    }
    const symlinks = await symlinkPolicy(sources, destination);
    if (symlinks === null) {
      return;
    }
    const planned = planTransfer({
      sources: sources.map(sourceOf),
      destination,
      mode,
      listing: listing.map((entry): ListedItem => ({ name: entry.name, kind: entry.kind, modifiedAt: entry.modifiedAt })),
      symlinks,
    });
    if (!planned.ok) {
      notices.show(refusalText(planned.refusal, mode), 'error');
      return;
    }
    const plan = await resolveClashes(planned.plan, sources, listing);
    const batch = plan ? transferBatch(plan) : null;
    if (batch === null) {
      notices.show(mode === 'copy' ? 'Copy cancelled' : 'Move cancelled');
      return;
    }
    if (batch.skipped.length > 0) {
      const names = batch.skipped.slice(0, 3).map((item) => `“${item.name}”`).join(', ');
      const more = batch.skipped.length > 3 ? ` and ${batch.skipped.length - 3} more` : '';
      notices.show(`Skipped ${itemCount(batch.skipped.length)}: ${names}${more}`);
    }
    if (batch.items.length > 0) {
      await runBatch(mode, batch.items, plan?.destination ?? destination);
    }
  }

  /** Copies or moves the selection of `from` into the folder `to` shows (F5, F6). */
  function toOtherPane(from: PaneStore, to: PaneStore, mode: TransferMode): Promise<void> {
    return transfer(from.selectedPaths, to.location, mode, from.visible);
  }

  /** Copies the focused item into its own folder under a new name (Shift+F5). */
  async function duplicate(pane: PaneStore): Promise<void> {
    const entry = pane.focused;
    // The copy goes beside the item, which may be inside a folder open in place.
    const folder = (entry && parentOf(entry.path)) ?? pane.location;
    if (!entry || !canChange(entry.path) || !canChange(folder)) {
      return;
    }
    const taken = new Set((pane.entriesIn(folder) ?? []).map((item) => item.name));
    const suggested = uniqueChildName(entry.name, taken);
    const typed = await dialogs.prompt({
      title: `Copy ${quoted(entry.path)} as`,
      confirmLabel: 'Copy',
      value: suggested,
      selection: stemRange(suggested, entry.kind === 'directory'),
    });
    if (typed === null) {
      return;
    }
    const problem = nameProblem(typed);
    const to = problem ? null : childPath(folder, typed);
    if (to === null) {
      notices.show(problem ?? `“${typed}” can’t be used as a name.`, 'error');
      return;
    }
    if (taken.has(typed)) {
      notices.show(`“${typed}” already exists here.`, 'error');
      return;
    }
    await runBatch('copy', [{ from: entry.path, to, overwrite: false, symlinkMode: 'preserve' }], folder);
  }

  /** Puts the selection on the clipboard, to copy or to move when pasted. */
  async function toClipboard(pane: PaneStore, mode: TransferMode): Promise<void> {
    const paths = pane.selectedPaths.filter(canChange);
    if (paths.length === 0) {
      return;
    }
    clipboard.value = { mode, paths };
    // Other apps see the local files; remote ones paste only within Phyle.
    const local = paths.filter(isLocal);
    if (local.length > 0) {
      const placed = await call(commands.clipboardPutFiles({ mode, paths: local })).catch(() => false);
      if (!placed) {
        await navigator.clipboard?.writeText(local.join('\n')).catch(() => {});
      }
    }
    notices.show(`${mode === 'copy' ? 'Copied' : 'Cut'} ${itemCount(paths.length)} to the clipboard`);
  }

  /**
   * Pastes into the folder `pane` shows. Files another app put on the system
   * clipboard win over Phyle's own, unless they're the same local files.
   */
  async function paste(pane: PaneStore): Promise<void> {
    const system = await call(commands.clipboardGetFiles()).catch(() => null);
    const own = clipboard.value;
    let picked: Clipboard | null = own;
    if (system && system.paths.length > 0) {
      const ownLocal = own?.paths.filter(isLocal) ?? [];
      const same = own !== null && own.mode === system.mode && ownLocal.length === system.paths.length && ownLocal.every((path, at) => path === system.paths[at]);
      picked = same ? own : { mode: system.mode, paths: system.paths };
    }
    if (picked === null || picked.paths.length === 0) {
      notices.show('Nothing to paste');
      return;
    }
    await transfer(picked.paths, pane.location, picked.mode, pane.visible);
    if (picked.mode === 'move' && picked === own) {
      // Cut files paste once.
      clipboard.value = null;
    }
  }

  /**
   * Drops dragged items into `folder`: Ctrl or Alt copies and Shift moves;
   * otherwise items move within one device and copy between devices.
   */
  async function drop(paths: readonly string[], folder: string, modifiers: DropModifiers, known: readonly Entry[]): Promise<void> {
    const local = paths.every(isLocal) && isLocal(folder);
    const sameDevice =
      !modifiers.ctrl && !modifiers.alt && !modifiers.shift && local
        ? await call(commands.pathsSameDevice([...paths], folder)).catch(() => false)
        : false;
    await transfer(paths, folder, dropMode(modifiers, sameDevice), known);
  }

  return { clipboard, transfer, toOtherPane, duplicate, toClipboard, paste, drop };
});
