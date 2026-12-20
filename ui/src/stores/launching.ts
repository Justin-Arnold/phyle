import { defineStore } from 'pinia';
import { commands, events, type AppChoices_Serialize, type SyncReport_Serialize } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { useToolRuns } from './toolRuns';
import { useSurface } from './surface';
import { toolTarget, type ToolEntry } from '@/model/customTools';
import type { Entry } from '@/model/entry';
import type { CustomTool } from '@/model/settings';
import { nameOf, parentOf, parseLocation } from '@/model/paths';
import { useDialogs } from './dialogs';
import { useJobs } from './jobs';
import { useNotices } from './notices';
import { canChange, useOperations } from './operations';
import { useSettings } from './settings';

export interface OpenWithPick {
  choices: AppChoices_Serialize;
  appId?: string;
}

const quoted = (path: string) => `“${nameOf(path) || path}”`;

/**
 * Opening files outside Phyle: in their default app, with an app picked from
 * a list, in the editor, or shown in the desktop's file manager. A remote file
 * is downloaded first and, while it's open, each save goes back to the remote.
 */
export const useLaunching = defineStore('launching', () => {
  const dialogs = useDialogs();
  const jobs = useJobs();
  const notices = useNotices();
  const operations = useOperations();
  const settings = useSettings();
  let listening = false;

  function syncNoticed(report: SyncReport_Serialize, failed: boolean): void {
    const what = quoted(report.path);
    if (failed) {
      notices.show(`Couldn’t upload ${what}: ${report.message ?? 'the remote refused it.'}`, 'error');
    } else {
      notices.show(`Saved ${what} to the remote`);
    }
    jobs.log({
      operation: 'edit-sync',
      label: failed ? `Upload of ${what} failed` : `Uploaded ${what}`,
      ...(report.message ? { detail: report.message } : {}),
      failed,
      path: report.path,
    });
    void operations.refreshShowing([parentOf(report.path)]);
  }

  /** Starts listening for remote files saved while open. */
  function start(): void {
    if (listening || !inDesktopApp()) {
      return;
    }
    listening = true;
    void events.editSyncDone.listen((event) => syncNoticed(event.payload, false));
    void events.editSyncFailed.listen((event) => syncNoticed(event.payload, true));
  }

  /** Tells what's happening while a remote file downloads before it opens. */
  function downloading(path: string): void {
    if (parseLocation(path)?.kind === 'remote') {
      notices.show(`Downloading ${quoted(path)} to open it…`);
    }
  }

  /** Opens a file in its default app, or asks which app when it has none. */
  async function open(entry: Pick<Entry, 'name' | 'kind' | 'path'>): Promise<void> {
    if (!canChange(entry.path)) {
      return;
    }
    downloading(entry.path);
    try {
      await call(commands.launchDefault(entry.path));
    } catch (failure) {
      if (failure instanceof PhyleError && failure.code === 'no_default_app') {
        await openWith([entry], { noDefault: true });
        return;
      }
      notices.failed(`Couldn’t open ${quoted(entry.path)}`, failure);
    }
  }

  /** Keep the original selection while menus, prompts and downloads run. */
  async function openWith(
    entries: readonly Pick<Entry, 'name' | 'kind' | 'path'>[],
    options: { noDefault?: boolean; pick?: OpenWithPick } = {},
  ): Promise<void> {
    const entry = entries[0];
    if (!entry || entries.some((item) => !canChange(item.path))) {
      return;
    }
    if (entries.some((item) => item.kind === 'directory')) {
      notices.show('Select files only.', 'error');
      return;
    }
    const paths = entries.map((item) => item.path);
    const target = paths.length === 1 ? quoted(entry.path) : `${paths.length} files`;
    let choices;
    try {
      choices = options.pick?.choices ?? await call(commands.launchChoices(paths));
    } catch (failure) {
      notices.failed(`Couldn’t list the apps for ${target}`, failure);
      return;
    }
    const reply = options.pick?.appId
      ? { kind: 'app' as const, appId: options.pick.appId, remember: false }
      : await dialogs.openWith({
          name: entry.name,
          count: paths.length,
          choices,
          canReveal: paths.length === 1 && parseLocation(entry.path)?.kind === 'local',
          noDefault: options.noDefault ?? false,
        });
    if (reply === null) {
      return;
    }
    if (reply.kind === 'reset') {
      try {
        await call(commands.launchResetDefault(choices.fileType.key));
        notices.show('Reset to system default');
      } catch (failure) {
        notices.failed('Couldn’t reset the default app', failure);
      }
      return;
    }
    if (reply.kind === 'reveal') {
      await reveal(entry);
      return;
    }
    const request = { paths, appId: reply.appId, remember: reply.remember };
    try {
      if (paths.length === 1) {
        downloading(entry.path);
      }
      let confirmed = await call(commands.launchWith({ ...request, confirmed: null }));
      while (confirmed) {
        const consent = await dialogs.confirm({
          title: `Open ${confirmed.count} files with ${confirmed.appName}?`,
          description: `This app requires ${confirmed.count} separate launches and may open a window for each file.`,
          confirmLabel: 'Open files',
        });
        if (!consent) {
          return;
        }
        confirmed = await call(commands.launchWith({ ...request, confirmed }));
      }
    } catch (failure) {
      notices.failed(`Couldn’t open ${target}`, failure);
    }
  }

  /** Opens an item in the editor the settings name, or the desktop's text editor. */
  async function edit(entry: Entry): Promise<void> {
    if (!canChange(entry.path)) {
      return;
    }
    downloading(entry.path);
    const command = settings.settings.editorCommand.trim();
    try {
      await call(commands.launchEditor(entry.path, command === '' ? null : command));
    } catch (failure) {
      notices.failed(`Couldn’t edit ${quoted(entry.path)}`, failure);
    }
  }

  /** Shows a local item in the desktop's file manager. */
  async function reveal(entry: Pick<Entry, 'path'>): Promise<void> {
    if (!canChange(entry.path)) {
      return;
    }
    if (parseLocation(entry.path)?.kind !== 'local') {
      notices.show('Only local items can be shown in the file manager.', 'error');
      return;
    }
    try {
      await call(commands.launchReveal(entry.path));
    } catch (failure) {
      notices.failed(`Couldn’t show ${quoted(entry.path)}`, failure);
    }
  }

  async function runTool(tool: CustomTool, entries: readonly ToolEntry[], folder: string): Promise<void> {
    const request = toolTarget(tool, entries, folder);
    if (!useSurface().files || !request || !inDesktopApp()) return;
    if (request.paths.some(path => !canChange(path)) || (request.input === 'folder' && !canChange(folder))) return;
    try {
      const id = await call(commands.launchTool({
        ...request,
        mode: tool.mode === 'terminal'
          ? { kind: 'terminal', terminal: settings.settings.terminalCommand, hold: tool.hold ?? 'onFailure' }
          : tool.mode === 'capture' ? { kind: 'capture', name: tool.name } : { kind: 'direct' },
      }));
      if (id) await useToolRuns().launched(id);
    } catch (failure) {
      notices.failed(`Couldn’t run “${tool.name}”`, failure);
    }
  }

  /** Opens the terminal from the settings, or the desktop's, in a local folder. */
  async function openTerminal(folder: string): Promise<void> {
    if (!canChange(folder)) {
      return;
    }
    if (parseLocation(folder)?.kind !== 'local') {
      notices.show('A terminal opens in local folders only.', 'error');
      return;
    }
    const command = settings.settings.terminalCommand.trim();
    try {
      await call(commands.launchTerminal(folder, command === '' ? null : command));
    } catch (failure) {
      notices.failed('Couldn’t open a terminal', failure);
    }
  }

  return { start, open, openWith, edit, reveal, runTool, openTerminal };
});
