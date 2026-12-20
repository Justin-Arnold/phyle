import { useSurface } from '@/stores/surface';
import { defineStore } from 'pinia';
import { computed, ref, shallowRef, watch } from 'vue';
import { commands, type Value } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import {
  defaultSession,
  readSession,
  SESSION_LIMITS,
  type PaneSession,
  type Session,
  type TabSession,
  type Workspace,
} from '@/model/session';
import { useDialogs } from './dialogs';
import { useLayout } from './layout';
import { useNotices } from './notices';
import { usePane, type PaneStore } from './pane';
import { useSettings } from './settings';
import { useWorkspace } from './workspace';

const KEY = 'ui:session';
const SAVE_AFTER_MS = 500;
/**
 * Every pane's tabs and the active pane, saved under ui:session and restored
 * at start. A session lists its panes in order; this interface shows the
 * first two, as its left and right panes.
 */
export const useSession = defineStore('session', () => {
  const settings = useSettings();
  const workspace = useWorkspace();
  const left = usePane('left');
  const right = usePane('right');

  const layout = useLayout();
  const dialogs = useDialogs();
  const notices = useNotices();
  const workspaces = shallowRef<readonly Workspace[]>([]);
  /** The workspace the panes were last set from, until they change. */
  const activeWorkspace = ref<string | null>(null);
  /** The workspace last opened or saved, which stays after the panes change, so it can be updated. */
  const lastWorkspace = ref<string | null>(null);

  // The parts the interface doesn't change yet, such as panes past the first two, are kept as loaded.
  let loaded: Session | null = null;
  let pendingSave: ReturnType<typeof setTimeout> | null = null;
  let writes = Promise.resolve();

  const sidebarWorkspace = computed(() => settings.settings.features.workspaces
    ? workspaces.value.find((each) => each.id === lastWorkspace.value)
    : undefined);
  const collapsedSections = computed(() => sidebarWorkspace.value?.collapsedSections ?? layout.layout.collapsedSections);

  function setCollapsed(ids: readonly string[], collapsed: boolean): void {
    const next = new Set(collapsedSections.value);
    for (const id of ids) {
      if (collapsed) {
        next.add(id);
      } else {
        next.delete(id);
      }
    }
    const owner = sidebarWorkspace.value;
    if (owner) {
      workspaces.value = workspaces.value.map((item) => item.id === owner.id ? { ...item, collapsedSections: [...next] } : item);
    } else {
      layout.set({ collapsedSections: [...next] });
    }
  }

  function paneSession(pane: PaneStore): PaneSession {
    const tabs: TabSession[] = [];
    for (const tab of pane.tabList) {
      const seed = pane.seedOf(tab.id);
      if (seed && seed.path) {
        tabs.push({
          path: seed.path,
          view: seed.view ?? 'list',
          sortKey: seed.sortKey ?? 'name',
          sortDirection: seed.sortDirection ?? 'asc',
          history: seed.history ?? { entries: [seed.path], index: 0 },
        });
      }
    }
    const active = Math.max(0, pane.tabList.findIndex((tab) => tab.active));
    return { tabs, active };
  }

  const snapshot = computed<Session | null>(() => {
    if (!loaded) {
      return null;
    }
    return {
      ...loaded,
      // Panes past the first two aren't shown yet, and keep what was saved for them.
      panes: [paneSession(left), paneSession(right), ...loaded.panes.slice(2)],
      activePane: workspace.activePane === 'right' ? 1 : 0,
      layout: layout.layout,
      workspaces: workspaces.value,
      activeWorkspace: activeWorkspace.value,
      lastWorkspace: lastWorkspace.value,
    };
  });

  /**
   * What makes the panes match a workspace: each pane's folders and active
   * tab, and the active pane. Null while a tab is still opening its folder.
   */
  const currentPanes = computed<string | null>(() => {
    const lists = [left.tabList, right.tabList];
    if (lists.some((list) => list.some((tab) => tab.location === ''))) {
      return null;
    }
    const panes = lists.map((list) => [list.findIndex((tab) => tab.active), list.map((tab) => tab.location)]);
    return JSON.stringify([workspace.activePane === 'right' ? 1 : 0, panes]);
  });

  function signatureOf(saved: Workspace): string {
    const panes = saved.panes.slice(0, 2).map((pane) => [pane.active, pane.tabs.map((tab) => tab.path)]);
    return JSON.stringify([saved.activePane, panes]);
  }

  // The active workspace lets go once the panes no longer match it.
  watch(currentPanes, (now) => {
    const active = workspaces.value.find((each) => each.id === activeWorkspace.value);
    if (now !== null && active && now !== signatureOf(active)) {
      activeWorkspace.value = null;
    }
  });

  let workspaceCounter = 0;

  /** Asks for a name; the name trimmed and cut to the limit, or null if cancelled. */
  async function askName(title: string, value: string): Promise<string | null> {
    const typed = await dialogs.prompt({ title, confirmLabel: 'Save', value, selection: [0, value.length] });
    const name = typed?.trim().slice(0, SESSION_LIMITS.workspaceName) ?? '';
    return name === '' ? null : name;
  }

  /** Saves both panes as a new workspace, asking for its name. */
  async function saveWorkspace(): Promise<void> {
    if (workspaces.value.length >= SESSION_LIMITS.workspaces) {
      notices.show(`Phyle keeps at most ${SESSION_LIMITS.workspaces} workspaces. Delete one first.`, 'error');
      return;
    }
    const name = await askName('Save as workspace', `Workspace ${workspaces.value.length + 1}`);
    if (name === null) {
      return;
    }
    const now = Date.now();
    workspaceCounter += 1;
    const saved: Workspace = {
      id: `workspace-${now.toString(36)}-${workspaceCounter}`,
      name,
      panes: [paneSession(left), paneSession(right)],
      activePane: workspace.activePane === 'right' ? 1 : 0,
      collapsedSections: collapsedSections.value,
      createdAt: now,
      updatedAt: now,
    };
    workspaces.value = [...workspaces.value, saved];
    activeWorkspace.value = saved.id;
    lastWorkspace.value = saved.id;
    notices.show(`Saved the workspace “${name}”`);
  }

  /** Sets both panes from a workspace. */
  function applyWorkspace(id: string): void {
    const saved = workspaces.value.find((each) => each.id === id);
    if (!saved) {
      return;
    }
    useSurface().showFiles();
    const [first, second] = saved.panes;
    if (first) {
      apply(left, first);
    }
    if (second) {
      apply(right, second);
    }
    workspace.focusPane(saved.activePane === 1 ? 'right' : 'left');
    activeWorkspace.value = id;
    lastWorkspace.value = id;
  }

  /** Saves the panes as they are now into a workspace. */
  function updateWorkspace(id: string): void {
    workspaces.value = workspaces.value.map((each) =>
      each.id === id
        ? {
            ...each,
            panes: [paneSession(left), paneSession(right), ...each.panes.slice(2)],
            activePane: workspace.activePane === 'right' ? 1 : 0,
            updatedAt: Date.now(),
          }
        : each,
    );
    activeWorkspace.value = id;
    const name = workspaces.value.find((each) => each.id === id)?.name ?? '';
    notices.show(`Updated the workspace “${name}”`);
  }

  async function renameWorkspace(id: string): Promise<void> {
    const saved = workspaces.value.find((each) => each.id === id);
    if (!saved) {
      return;
    }
    const name = await askName('Rename workspace', saved.name);
    if (name !== null) {
      workspaces.value = workspaces.value.map((each) => (each.id === id ? { ...each, name, updatedAt: Date.now() } : each));
    }
  }

  async function deleteWorkspace(id: string): Promise<void> {
    const saved = workspaces.value.find((each) => each.id === id);
    if (!saved) {
      return;
    }
    const ok = await dialogs.confirm({
      title: `Delete the workspace “${saved.name}”?`,
      description: 'Its saved tabs are forgotten. The tabs open now stay as they are.',
      confirmLabel: 'Delete Workspace',
      danger: true,
    });
    if (ok) {
      workspaces.value = workspaces.value.filter((each) => each.id !== id);
      if (activeWorkspace.value === id) {
        activeWorkspace.value = null;
      }
      if (lastWorkspace.value === id) {
        lastWorkspace.value = null;
      }
    }
  }

  async function save(session: Session): Promise<void> {
    if (inDesktopApp()) {
      await call(commands.prefsSave(KEY, session as unknown as Value));
    }
  }

  // Serialize writes of the whole session. A slower tab save must never overwrite a newer fold.
  function flush(): Promise<void> {
    if (pendingSave !== null) {
      clearTimeout(pendingSave);
      pendingSave = null;
      const next = snapshot.value;
      if (next) {
        writes = writes.then(() => save(next)).catch((error: unknown) => {
          notices.failed('Couldn’t save the session', error);
        });
      }
    }
    return writes;
  }

  function apply(pane: PaneStore, saved: PaneSession): void {
    pane.replaceTabs(
      saved.tabs.map((tab) => ({
        path: tab.path,
        view: tab.view,
        sortKey: tab.sortKey,
        sortDirection: tab.sortDirection,
        history: tab.history,
      })),
      saved.active,
    );
  }

  /**
   * Loads the session and opens its tabs, or opens `home` in both panes when
   * restoring is off or nothing was saved.
   */
  async function restore(home: string): Promise<void> {
    let session = defaultSession(home);
    if (inDesktopApp()) {
      try {
        const stored = await call(commands.prefsLoad(KEY));
        if (stored !== null) {
          session = readSession(stored, home);
        }
      } catch {
        // An unreadable session starts fresh.
      }
    }
    loaded = session;
    layout.set(session.layout);
    workspaces.value = session.workspaces;
    activeWorkspace.value = session.activeWorkspace;
    lastWorkspace.value = session.lastWorkspace;
    const restoring = settings.settings.restoreSession;
    // Reading a session always gives at least two panes.
    const [first, second] = restoring ? session.panes : defaultSession(home).panes;
    if (first) {
      apply(left, first);
    }
    if (second) {
      apply(right, second);
    }
    workspace.focusPane(restoring && session.activePane === 1 ? 'right' : 'left');

    watch(snapshot, (next, previous) => {
      if (!next) {
        return;
      }
      if (pendingSave !== null) {
        clearTimeout(pendingSave);
      }
      pendingSave = setTimeout(() => void flush(), SAVE_AFTER_MS);
      if (next.layout.collapsedSections !== previous?.layout.collapsedSections
        || next.lastWorkspace !== previous?.lastWorkspace || next.workspaces !== previous.workspaces) {
        void flush();
      }
    });
  }

  return {
    restore,
    flush,
    collapsedSections,
    sidebarWorkspace,
    setCollapsed,
    workspaces,
    activeWorkspace,
    lastWorkspace,
    saveWorkspace,
    applyWorkspace,
    updateWorkspace,
    renameWorkspace,
    deleteWorkspace,
  };
});
