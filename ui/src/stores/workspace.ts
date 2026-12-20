import { useSurface } from '@/stores/surface';
import { defineStore } from 'pinia';
import { computed, ref, shallowRef, watch } from 'vue';
import { PhyleError } from '@/api/call';
import type { Navigation } from '@/model/history';
import { isSameOrInside, matchingFolder, nameOf } from '@/model/paths';
import { clearSelection } from '@/model/selection';
import { folderSource } from '@/sources';
import type { PaneCommandContext } from '@/commands/pane';
import { useNotices, type Notice } from './notices';
import { isRecordable, usePane, type PaneId } from './pane';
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

  // A link belongs to exactly these two visible tabs, never to a saved session.
  const link = shallowRef<Record<PaneId, { tab: string; root: string }> | null>(null);
  const browsingInStep = computed(() => link.value !== null);
  const waitingForMatch = ref(false);
  const canLink = computed(() => [left, right].every((pane) =>
    isRecordable(pane.location) && !pane.error && !pane.loading,
  ));
  let pending: AbortController | null = null;
  let mismatch: Notice | null = null;

  function clearMismatch(): void {
    if (mismatch && useNotices().current === mismatch) {
      useNotices().clear();
    }
    mismatch = null;
    waitingForMatch.value = false;
  }

  function unlink(): void {
    pending?.abort();
    pending = null;
    link.value = null;
    clearMismatch();
  }

  function toggleBrowsing(): void {
    if (link.value) {
      unlink();
    } else if (canLink.value) {
      link.value = {
        left: { tab: left.activeTabId, root: left.location },
        right: { tab: right.activeTabId, root: right.location },
      };
    } else {
      useNotices().show('Open a local or remote folder in each pane to browse in step.');
    }
  }

  function startNavigation(id: PaneId, direction: Navigation) {
    const pair = link.value;
    if (!pair) {
      return;
    }
    // Either side can take the lead while the other is still waiting.
    pending?.abort();
    pending = new AbortController();
    const { signal } = pending;
    const target = usePane(other(id));
    return (path: string) => {
      if (signal.aborted) {
        return;
      }
      const match = matchingFolder(path, pair[id].root, pair[target.id].root);
      if (!match || !isRecordable(match)) {
        unlink();
        return;
      }
      clearMismatch();
      if (target.location === match) {
        return;
      }
      const allow = () => {
        if (signal.aborted) {
          return false;
        }
        if (target.selection.picked.size > 0) {
          unlink();
          useNotices().show('Stopped browsing in step to keep your selection.');
          return false;
        }
        return true;
      };
      void target.followFolder(match, direction, { signal, allow }).catch((error: unknown) => {
        if (signal.aborted) {
          return;
        }
        waitingForMatch.value = true;
        const code = error instanceof PhyleError ? error.code : null;
        const folder = nameOf(match) || match;
        const reason = code === 'missing' ? `No matching folder for “${folder}”.`
          : code === 'denied' ? `Permission denied for “${folder}”.`
          : `“${folder}” is unavailable.`;
        useNotices().show(`${reason} Still linked.`);
        mismatch = useNotices().current;
      });
    };
  }

  for (const pane of [left, right]) {
    pane.onNavigation((direction) => startNavigation(pane.id, direction));
    watch([() => pane.activeTabId, () => pane.location], ([tab, path]) => {
      const side = link.value?.[pane.id];
      if (side && (side.tab !== tab || !isRecordable(path) || !isSameOrInside(path, side.root))) {
        unlink();
      }
    }, { flush: 'sync' });
  }

  /** Keep picks while linked so a follow can protect them after focus changes. */
  function activate(id: PaneId): void {
    if (activePane.value === id) {
      return;
    }
    activePane.value = id;
    if (!browsingInStep.value) {
      usePane(other(id)).select((sel) => clearSelection(sel));
    }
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
    useSurface().showFiles();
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
    browsingInStep,
    waitingForMatch,
    canLink,
    toggleBrowsing,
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
