import { defineStore } from 'pinia';
import { commands, events, type Show_Serialize } from '@/api/bindings';
import { inDesktopApp } from '@/api/window';
import { usePane } from './pane';
import { useWorkspace } from './workspace';

/**
 * Folders other apps ask Phyle to show: `phyle <folder>`, another Phyle
 * handing on, or "Show in folder" over D-Bus. Each opens in the active pane,
 * in a tab already showing that folder or a new one, with the cursor on the
 * item asked for.
 */
export const useShows = defineStore('shows', () => {
  let started = false;

  /** Shows `show` in the active pane. */
  async function open(show: Show_Serialize): Promise<void> {
    const workspace = useWorkspace();
    const paneId = workspace.activePane;
    const pane = usePane(paneId);
    const item = show.item ?? undefined;
    const showing = pane.tabList.find((tab) => tab.location === show.folder);
    if (showing) {
      pane.showTab(showing.id);
      if (item !== undefined && !pane.focusPath(item)) {
        await pane.open(show.folder, { record: false, focus: item });
      }
    } else if (pane.newTab({ path: show.folder }, { focus: item }) === null) {
      // The pane holds its most tabs, so the active one goes there.
      await pane.open(show.folder, { focus: item });
    }
    workspace.focusPane(paneId);
  }

  /** Shows what's waiting, in the order asked. */
  async function takeAll(): Promise<void> {
    const shows = await commands.showsTake().catch(() => []);
    for (const show of shows) {
      await open(show);
    }
  }

  /** Shows what was asked before the window was ready, then each new ask. */
  async function start(): Promise<void> {
    if (started) {
      return;
    }
    started = true;
    await events.showAsked.listen(() => void takeAll());
    await takeAll();
  }

  return { open, start };
});

/** Starts showing what other apps ask, in the desktop app. */
export function startShows(): void {
  if (inDesktopApp()) {
    void useShows().start();
  }
}
