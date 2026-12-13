import { defineStore } from 'pinia';
import { ref, shallowRef } from 'vue';
import type { PackFormat, PackLevel } from '@/api/bindings';
import { runAsRootWhenDenied } from '@/api/sudo';
import { archiveName, archiveRoot, archiveStem, canExtract, formatTakesPassword, uniqueArchiveName } from '@/model/archives';
import { itemCount } from '@/model/batch';
import { commonParent } from '@/model/customTools';
import type { Entry } from '@/model/entry';
import { childPath, nameOf, parseLocation } from '@/model/paths';
import { useDialogs } from './dialogs';
import { useJobs } from './jobs';
import { useNotices } from './notices';
import { canChange, useOperations } from './operations';
import type { PaneStore } from './pane';

/** What the Create Archive dialog is making, while it's open. */
export interface ArchiveRequest {
  readonly pane: PaneStore;
  readonly paths: readonly string[];
  /** Where the archive goes: the folder holding the items. */
  readonly folder: string;
  /** The suggested name, without an ending. */
  readonly stem: string;
  /** Whether one folder is being packed, which may keep its own folder inside the archive. */
  readonly oneFolder: boolean;
}

export interface ArchiveChoices {
  readonly stem: string;
  readonly format: PackFormat;
  readonly level: PackLevel;
  readonly password: string;
  readonly includeTopFolder: boolean;
}

const quoted = (path: string) => `“${nameOf(path) || path}”`;
const isArchivePath = (path: string) => parseLocation(path)?.kind === 'archive';

/** Archives: browsing one as a folder, making one from the selection, and extracting. */
export const useArchives = defineStore('archives', () => {
  const dialogs = useDialogs();
  const jobs = useJobs();
  const notices = useNotices();
  const operations = useOperations();
  const request = shallowRef<ArchiveRequest | null>(null);
  const working = ref(false);

  /** Opens an archive file in the pane as a read-only folder. Returns false when it isn't one. */
  function browse(pane: PaneStore, entry: Entry): boolean {
    const root = entry.kind === 'directory' ? null : archiveRoot(entry.path);
    if (root === null) {
      return false;
    }
    void pane.open(root);
    return true;
  }

  /** Opens the Create Archive dialog for the pane's selection. */
  function startCreate(pane: PaneStore): void {
    const paths = pane.selectedPaths.filter(canChange);
    if (paths.length === 0) {
      return;
    }
    if (isArchivePath(pane.location) || paths.some(isArchivePath)) {
      notices.show('Archives can’t be made inside an archive. Extract its items first.', 'error');
      return;
    }
    // The archive goes beside the items, which may be inside a folder open in place.
    const folder = commonParent(paths, pane.location);
    const [only] = paths;
    const entry = (pane.entriesIn(folder) ?? []).find((item) => item.path === only);
    const stem = paths.length === 1 && only ? archiveStem(nameOf(only)) : nameOf(folder) || 'Archive';
    request.value = { pane, paths, folder, stem, oneFolder: paths.length === 1 && entry?.kind === 'directory' };
  }

  function cancelCreate(): void {
    request.value = null;
  }

  /** Makes the archive the dialog describes, asking first when its name is taken. */
  async function create(choices: ArchiveChoices): Promise<void> {
    const asked = request.value;
    if (!asked || working.value) {
      return;
    }
    const { pane, paths, folder } = asked;
    const taken = new Set((pane.entriesIn(folder) ?? []).map((item) => item.name));
    const stem = choices.stem.trim();
    let name = archiveName(stem, choices.format);
    let overwrite = false;
    if (taken.has(name)) {
      const answer = await dialogs.choose({
        title: `“${name}” already exists`,
        description: 'Replace it with the new archive, or keep both under another name?',
        choices: [
          { id: 'keep-both', label: 'Keep Both' },
          { id: 'replace', label: 'Replace', danger: true },
        ],
      });
      if (answer === null) {
        return;
      }
      overwrite = answer === 'replace';
      if (!overwrite) {
        name = uniqueArchiveName(stem, choices.format, taken);
      }
    }
    const destination = childPath(folder, name);
    if (destination === null) {
      notices.show(`“${name}” can’t be used as a name.`, 'error');
      return;
    }
    request.value = null;
    working.value = true;
    const label = `Packing ${quoted(destination)}`;
    const password = formatTakesPassword(choices.format) && choices.password !== '' ? choices.password : null;
    const options = { format: choices.format, compressionLevel: choices.level, includeTopLevelDirectory: choices.includeTopFolder, password };
    try {
      const ended = await runAsRootWhenDenied(
        [destination],
        label,
        (sudo) =>
          jobs.run(
            { request: { kind: 'archive', paths: [...paths], destination, options, overwrite }, label, detail: `${itemCount(paths.length)} in ${folder}` },
            { sudo },
          ),
        jobs.dismiss,
      );
      await operations.refreshShowing([folder]);
      if (ended.status === 'completed') {
        pane.focusPath(destination);
      }
    } catch (failure) {
      notices.failed(`Couldn’t start ${label}`, failure);
    } finally {
      working.value = false;
    }
  }

  /** Extracts the selected archives, local or remote, each into a folder of its own beside it. */
  async function extract(pane: PaneStore): Promise<void> {
    const archives = pane.selectedPaths.filter((path) => canChange(path) && canExtract(path));
    if (archives.length === 0) {
      notices.show('Select an archive to extract: ZIP, TAR, TAR.GZ, TAR.ZST or 7Z.');
      return;
    }
    const folder = commonParent(archives, pane.location);
    const [only] = archives;
    const label = archives.length === 1 && only ? `Extracting ${quoted(only)}` : `Extracting ${itemCount(archives.length)}`;
    try {
      const ended = await runAsRootWhenDenied(
        [folder],
        label,
        (sudo) =>
          jobs.run({ request: { kind: 'extract', paths: [...archives], destinationDirectory: folder }, label, detail: `into ${folder}` }, { sudo }),
        jobs.dismiss,
      );
      await operations.refreshShowing([folder]);
      const [first] = ended.outcome?.kind === 'extracted' ? ended.outcome.paths : [];
      if (first) {
        pane.focusPath(first);
      }
    } catch (failure) {
      notices.failed(`Couldn’t start ${label}`, failure);
    }
  }

  return { request, working, browse, startCreate, cancelCreate, create, extract };
});
