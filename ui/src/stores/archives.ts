import { defineStore } from 'pinia';
import { ref, shallowRef } from 'vue';
import { commands, type PackFormat, type PackLevel } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { withSudo } from '@/api/sudo';
import { archiveName, archiveRoot, archiveStem, formatTakesPassword } from '@/model/archives';
import { itemCount } from '@/model/batch';
import type { Entry } from '@/model/entry';
import { childPath, nameOf, parseLocation } from '@/model/paths';
import { uniqueChildName } from '@/model/transfer';
import { useDialogs } from './dialogs';
import { useJobs } from './jobs';
import { useNotices } from './notices';
import { canChange, useOperations } from './operations';
import type { PaneStore } from './pane';

/** What the Create Archive dialog is making, while it's open. */
export interface ArchiveRequest {
  readonly pane: PaneStore;
  readonly paths: readonly string[];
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
    const [only] = paths;
    const entry = pane.entries.find((item) => item.path === only);
    const stem = paths.length === 1 && only ? archiveStem(nameOf(only)) : nameOf(pane.location) || 'Archive';
    request.value = { pane, paths, stem, oneFolder: paths.length === 1 && entry?.kind === 'directory' };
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
    const { pane, paths } = asked;
    const folder = pane.location;
    const taken = new Set(pane.entries.map((item) => item.name));
    let name = archiveName(choices.stem.trim(), choices.format);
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
        name = uniqueChildName(name, taken);
      }
    }
    const destination = childPath(folder, name);
    if (destination === null) {
      notices.show(`“${name}” can’t be used as a name.`, 'error');
      return;
    }
    request.value = null;
    working.value = true;
    const id = jobs.begin({ operation: 'archive', label: `Packing ${quoted(destination)}`, detail: `${itemCount(paths.length)} in ${folder}` });
    const password = formatTakesPassword(choices.format) && choices.password !== '' ? choices.password : null;
    try {
      await withSudo([destination], `Packing ${quoted(destination)}`, (sudo) =>
        call(
          commands.archiveCreate(
            [...paths],
            destination,
            { format: choices.format, compressionLevel: choices.level, includeTopLevelDirectory: choices.includeTopFolder, password },
            overwrite,
            id,
            sudo,
          ),
        ),
      );
      jobs.end(id, { status: 'completed' });
      await operations.refreshShowing([folder]);
      pane.focusPath(destination);
    } catch (failure) {
      const cancelled = failure instanceof PhyleError && failure.code === 'cancelled';
      jobs.end(id, cancelled ? { status: 'cancelled' } : { status: 'failed', error: failure instanceof Error ? failure.message : String(failure) });
    } finally {
      working.value = false;
    }
  }

  /** Extracts the selected archives, each into a folder of its own beside it. */
  async function extract(pane: PaneStore): Promise<void> {
    const archives = pane.selectedPaths.filter((path) => canChange(path) && archiveRoot(path) !== null);
    if (archives.length === 0) {
      notices.show('Select an archive to extract: ZIP, TAR, TAR.GZ, TAR.ZST or 7Z.');
      return;
    }
    const folder = pane.location;
    const [only] = archives;
    const label = archives.length === 1 && only ? `Extracting ${quoted(only)}` : `Extracting ${itemCount(archives.length)}`;
    const id = jobs.begin({ operation: 'extract', label, detail: `into ${folder}` });
    try {
      const made = await withSudo([folder], label, (sudo) => call(commands.archiveExtract([...archives], folder, id, sudo)));
      jobs.end(id, { status: 'completed' });
      await operations.refreshShowing([folder]);
      const [first] = made;
      if (first) {
        pane.focusPath(first);
      }
    } catch (failure) {
      const cancelled = failure instanceof PhyleError && failure.code === 'cancelled';
      jobs.end(id, cancelled ? { status: 'cancelled' } : { status: 'failed', error: failure instanceof Error ? failure.message : String(failure) });
    }
  }

  return { request, working, browse, startCreate, cancelCreate, create, extract };
});
