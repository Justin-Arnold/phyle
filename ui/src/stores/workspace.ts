import { defineStore } from 'pinia';
import { ref, watch } from 'vue';
import { clearSelection } from '@/model/selection';
import { folderSource } from '@/sources';
import type { PaneCommandContext } from '@/commands/pane';
import { usePane, type PaneId } from './pane';
import { useSettings } from './settings';

/** How long a folder must be quiet after a change before it reloads. */
const RELOAD_AFTER_MS = 120;

/** Which pane is active, and the folders the backend watches for changes. */
export const useWorkspace = defineStore('workspace', () => {
  const activePane = ref<PaneId>('left');
  const focusers = new Map<PaneId, () => void>();
  const contexts = new Map<PaneId, PaneCommandContext>();

  const left = usePane('left');
  const right = usePane('right');
  const other = (id: PaneId): PaneId => (id === 'left' ? 'right' : 'left');

  /** Makes a pane active. The other pane's picks are cleared, as clicking into a pane does. */
  function activate(id: PaneId): void {
    if (activePane.value === id) {
      return;
    }
    activePane.value = id;
    usePane(other(id)).select((sel) => clearSelection(sel));
  }

  /** Lets a pane's list say how to give it keyboard focus. */
  function registerFocus(id: PaneId, focus: () => void): () => void {
    focusers.set(id, focus);
    return () => focusers.delete(id);
  }

  /** Lets a pane's list give the context its commands run in. */
  function registerCommands(id: PaneId, context: PaneCommandContext): () => void {
    contexts.set(id, context);
    return () => contexts.delete(id);
  }

  /** The active pane's command context, for commands run from outside it. */
  const activeCommands = (): PaneCommandContext | null => contexts.get(activePane.value) ?? null;

  function focusPane(id: PaneId): void {
    activate(id);
    focusers.get(id)?.();
  }

  const switchPane = () => focusPane(other(activePane.value));

  /** Swaps the two panes' tabs; the active side stays active. */
  function swapPanes(): void {
    const seedsOf = (pane: typeof left) => ({
      seeds: pane.tabList.map((tab) => pane.seedOf(tab.id)).filter((seed): seed is NonNullable<typeof seed> => seed !== null && seed.path !== ''),
      shown: Math.max(0, pane.tabList.findIndex((tab) => tab.active)),
    });
    const fromLeft = seedsOf(left);
    const fromRight = seedsOf(right);
    left.replaceTabs(fromRight.seeds, fromRight.shown);
    right.replaceTabs(fromLeft.seeds, fromLeft.shown);
    focusPane(activePane.value);
  }

  /** Opens `path` in the active pane, or in a new tab there, and focuses the pane. */
  function openHere(path: string, inNewTab = false): void {
    const pane = usePane(activePane.value);
    if (inNewTab) {
      pane.newTab({ path });
    } else {
      void pane.open(path);
    }
    focusPane(activePane.value);
  }

  const settings = useSettings();

  /** Shows or hides hidden files in both panes; each keeps its selection. */
  function toggleHidden(): void {
    const before = [left.paths, right.paths] as const;
    settings.update({ showHidden: !settings.settings.showHidden });
    left.keepSelection(before[0]);
    right.keepSelection(before[1]);
  }

  // Watch the folders both panes show, open folders included, and reload a pane when one changes.
  watch(
    () => [...left.shownFolders, ...right.shownFolders].join('\n'),
    () => {
      void folderSource()
        .watch([...new Set([...left.shownFolders, ...right.shownFolders])])
        .catch(() => {});
    },
  );
  // Changes come in bursts (a copy, a build), so each folder reloads once
  // things have been quiet for a moment.
  const pendingReloads = new Map<string, ReturnType<typeof setTimeout>>();
  folderSource().onChanged((path) => {
    const pending = pendingReloads.get(path);
    if (pending !== undefined) {
      clearTimeout(pending);
    }
    pendingReloads.set(
      path,
      setTimeout(() => {
        pendingReloads.delete(path);
        for (const pane of [left, right]) {
          if (pane.showsFolder(path)) {
            void pane.reloadFolder(path);
          }
        }
      }, RELOAD_AFTER_MS),
    );
  });

  /** Counts up each time Ctrl+F asks for the toolbar's filter, which focuses it on each change. */
  const filterRequest = ref(0);
  const requestFilter = () => {
    filterRequest.value += 1;
  };

  /** The home folder, for the path bar's first crumb and for `~`. */
  const home = ref('');
  void folderSource()
    .home()
    .then((path) => {
      home.value = path;
    })
    .catch(() => {});

  return {
    activePane,
    home,
    activate,
    registerFocus,
    registerCommands,
    activeCommands,
    focusPane,
    switchPane,
    openHere,
    swapPanes,
    toggleHidden,
    filterRequest,
    requestFilter,
  };
});
