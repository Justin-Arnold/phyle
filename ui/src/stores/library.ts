import { defineStore } from 'pinia';
import { computed, shallowRef } from 'vue';
import { commands, events, type Bookmark_Serialize, type BookmarkGroup, type FavoriteChange, type FavoriteItem, type Recent } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import type { Entry } from '@/model/entry';
import { fullLocation, parentOf, parseLocation, shortcutName } from '@/model/paths';
import { useSession } from './session';
import { useDialogs } from './dialogs';
import { useNotices } from './notices';
import { useWorkspace } from './workspace';
import { canChange, useOperations } from './operations';

export type ListedItem = Pick<Entry, 'path' | 'kind'>;

function canFavorite(item: ListedItem): boolean {
  return canChange(item.path) && (item.kind === 'directory'
    || (item.kind === 'file' && parseLocation(item.path)?.kind !== 'archive'));
}

function favoriteItem(item: ListedItem, home: string): FavoriteItem {
  return { path: item.path, name: shortcutName(item.path, home), isFile: item.kind === 'file' };
}

/** The group every favourite goes to unless another is picked; it can't be removed. */
export const DEFAULT_GROUP_ID = 'favorites';
/** How many recent folders the sidebar shows, of the 50 the backend keeps. */
export const SHOWN_RECENTS = 5;

const quoted = (text: string) => `“${text}”`;

/** Favourites and their groups, recent folders, and tags: what the sidebar lists. */
export const useLibrary = defineStore('library', () => {
  const dialogs = useDialogs();
  const notices = useNotices();
  const groups = shallowRef<readonly BookmarkGroup[]>([]);
  const favorites = shallowRef<readonly Bookmark_Serialize[]>([]);
  const recents = shallowRef<readonly Recent[]>([]);
  const tags = shallowRef<ReadonlyMap<string, string>>(new Map());

  /** Each group with its favourites, in order. */
  const grouped = computed(() =>
    [...groups.value]
      .sort((a, b) => a.sortOrder - b.sortOrder)
      .map((group) => ({
        group,
        favorites: favorites.value
          .filter((favorite) => favorite.groupId === group.id)
          .sort((a, b) => a.sortOrder - b.sortOrder),
      })),
  );

  async function loadFavorites(): Promise<void> {
    const [listedGroups, listed] = await Promise.all([call(commands.groupsList()), call(commands.favoritesList())]);
    groups.value = listedGroups;
    favorites.value = listed;
  }

  async function loadRecents(): Promise<void> {
    recents.value = await call(commands.recentsList());
  }

  async function loadTags(): Promise<void> {
    tags.value = new Map(Object.entries(await call(commands.tagsList())));
  }

  let following = false;

  /**
   * Reads the tags again whenever a job moves some with its items, and
   * everything again when a remote is added, edited or removed: a removed
   * one takes its favourites, recent places and tags with it.
   */
  function follow(): void {
    if (following) {
      return;
    }
    following = true;
    void events.tagsMoved.listen(() => void loadTags().catch(() => {}));
    void events.remotesChanged.listen(
      () => void Promise.all([loadFavorites(), loadRecents(), loadTags()]).catch(() => {}),
    );
  }

  async function load(): Promise<void> {
    if (!inDesktopApp()) {
      return;
    }
    follow();
    await Promise.all([loadFavorites(), loadRecents(), loadTags()]).catch((failure: unknown) =>
      notices.failed('Couldn’t read the sidebar', failure),
    );
  }

  /** Freeze the action as well as the targets while the menu closes. */
  function menuChange(entries: readonly ListedItem[], home: string): Extract<FavoriteChange, { action: 'add' | 'remove' }> | null {
    if (!entries.length || !entries.every(canFavorite)) {
      return null;
    }
    const selected = new Set(entries.map(({ path }) => fullLocation(path, home)));
    const missing = new Set(selected);
    const ids: string[] = [];
    for (const saved of favorites.value) {
      if (saved.groupId !== DEFAULT_GROUP_ID) {
        continue;
      }
      const path = fullLocation(saved.path, home);
      if (selected.has(path)) {
        missing.delete(path);
        ids.push(saved.id);
      }
    }
    return missing.size === 0
      ? { action: 'remove', ids }
      : { action: 'add', items: entries.filter(({ path }) => missing.has(fullLocation(path, home))).map((item) => favoriteItem(item, home)) };
  }

  async function changeFavorites(change: FavoriteChange): Promise<void> {
    try {
      const before = favorites.value.length;
      favorites.value = await call(commands.favoritesChange(change));
      if ((change.action === 'drop' || change.action === 'copy') && favorites.value.length > before
        && useSession().collapsedSections.includes('group:' + change.group)) {
        const destination = groups.value.find((group) => group.id === change.group);
        if (destination) {
          notices.show('Added to ' + destination.name);
        }
      }
    } catch (failure) {
      notices.failed('Couldn’t update favourites', failure);
    }
  }

  async function dropFavorites(entries: readonly ListedItem[], group: string, index: number | null = null): Promise<void> {
    if (!entries.length || !entries.every(canFavorite)) {
      notices.show('Only files and folders can be added as shortcuts. Extract files from archives first.', 'error');
      return;
    }
    const home = useWorkspace().home;
    await changeFavorites({ action: 'drop', group, index, items: entries.map((item) => favoriteItem(item, home)) });
  }

  /** Tauri supplies paths only. Check every item before submitting the group drop. */
  async function dropExternalFavorites(paths: readonly string[], group: string, index: number | null = null): Promise<void> {
    try {
      const entries = await Promise.all(paths.map((path) => call(commands.entryDetails(path, null))));
      await dropFavorites(entries, group, index);
    } catch (failure) {
      notices.failed('Couldn’t add the dropped shortcuts', failure);
    }
  }

  function removeFavorite(id: string): Promise<void> {
    return changeFavorites({ action: 'remove', ids: [id] });
  }

  async function renameFavorite(id: string, name: string): Promise<void> {
    try {
      const saved = await call(commands.favoriteRename(id, name));
      favorites.value = favorites.value.map((item) =>
        item.id === id ? { ...item, name: saved.name, updatedAt: saved.updatedAt } : item,
      );
    } catch (failure) {
      notices.failed('Couldn’t rename the shortcut', failure);
    }
  }

  /** The star reflects only the built-in Favorites group. */
  function favoriteAt(path: string, home: string): Bookmark_Serialize | null {
    return shortcutAt(DEFAULT_GROUP_ID, path, home);
  }

  function shortcutAt(group: string, path: string, home: string): Bookmark_Serialize | null {
    const target = fullLocation(path, home);
    return favorites.value.find((row) => row.groupId === group && fullLocation(row.path, home) === target) ?? null;
  }

  async function toggleFavorite(path: string, home: string): Promise<void> {
    const change = menuChange([{ path, kind: 'directory' }], home);
    if (change) {
      await changeFavorites(change);
    }
  }

  /** Moves a favourite to `index` in a group, its own or another. */
  async function moveFavorite(id: string, groupId: string, index: number): Promise<void> {
    try {
      favorites.value = await call(commands.favoriteMove(id, groupId, index));
    } catch (failure) {
      notices.failed('Couldn’t move the favourite', failure);
    }
  }

  function groupNameProblem(name: string, except?: string): string | undefined {
    const key = name.trim().toLowerCase();
    if (!key) {
      return 'Enter a group name.';
    }
    if (groups.value.some((other) => other.id !== except && other.name.trim().toLowerCase() === key)) {
      return 'A group with this name already exists.';
    }
    return undefined;
  }

  async function addGroup(): Promise<string | null> {
    let value = 'New Group';
    let problem: string | undefined;
    for (;;) {
      const name = await dialogs.prompt({
        title: 'New group',
        confirmLabel: 'Create',
        value,
        problem,
        validate: groupNameProblem,
      });
      if (name === null) {
        return null;
      }
      value = name.trim();
      try {
        const group = await call(commands.groupAdd(value));
        groups.value = [...groups.value, group];
        return group.id;
      } catch (failure) {
        if (failure instanceof PhyleError && failure.code === 'invalid_input') {
          problem = failure.message;
          continue;
        }
        notices.failed('Couldn’t save the group', failure);
        return null;
      }
    }
  }

  async function renameGroup(id: string, name: string): Promise<void> {
    try {
      const group = await call(commands.groupRename(id, name));
      groups.value = groups.value.map((other) => other.id === id ? group : other);
    } catch (failure) {
      notices.failed('Couldn’t rename the group', failure);
    }
  }

  async function removeGroup(id: string): Promise<void> {
    const group = groups.value.find((each) => each.id === id);
    if (!group || id === DEFAULT_GROUP_ID) {
      return;
    }
    const count = favorites.value.filter((favorite) => favorite.groupId === id).length;
    if (count > 0) {
      const ok = await dialogs.confirm({
        title: `Remove the group ${quoted(group.name)}?`,
        description: `${count === 1 ? 'Its shortcut goes' : `Its ${count} shortcuts go`} with it. Files, folders and shortcuts in other groups stay where they are.`,
        confirmLabel: 'Remove Group',
        danger: true,
      });
      if (!ok) {
        return;
      }
    }
    try {
      await call(commands.groupRemove(id));
      groups.value = groups.value.filter((each) => each.id !== id);
      favorites.value = favorites.value.filter((favorite) => favorite.groupId !== id);
    } catch (failure) {
      notices.failed('Couldn’t remove the group', failure);
    }
  }

  async function removeRecent(path: string): Promise<void> {
    try {
      await call(commands.recentsRemove(path));
      recents.value = recents.value.filter((recent) => recent.path !== path);
    } catch (failure) {
      notices.failed('Couldn’t remove the recent folder', failure);
    }
  }

  async function clearRecents(): Promise<void> {
    try {
      await call(commands.recentsClear());
      recents.value = [];
    } catch (failure) {
      notices.failed('Couldn’t clear the recent folders', failure);
    }
  }

  /** Tags `paths` with `color`, or clears their tags with null, and reloads the panes showing them. */
  async function setTag(paths: readonly string[], color: string | null): Promise<void> {
    if (paths.length === 0) {
      return;
    }
    try {
      await call(commands.tagsSet([...paths], color));
    } catch (failure) {
      notices.failed('Couldn’t set the tag', failure);
      return;
    }
    const next = new Map(tags.value);
    for (const path of paths) {
      if (color === null) {
        next.delete(path);
      } else {
        next.set(path, color);
      }
    }
    tags.value = next;
    await useOperations().refreshShowing(paths.map(parentOf));
  }

  return {
    groups,
    favorites,
    grouped,
    recents,
    shownRecents: computed(() => recents.value.slice(0, SHOWN_RECENTS)),
    tags,
    tagOf: (path: string) => tags.value.get(path) ?? null,
    load,
    loadRecents,
    loadTags,
    menuChange,
    changeFavorites,
    dropFavorites,
    dropExternalFavorites,
    removeFavorite,
    renameFavorite,
    favoriteAt,
    shortcutAt,
    toggleFavorite,
    moveFavorite,
    copyFavorite: (id: string, group: string, index: number) => changeFavorites({ action: 'copy', id, group, index }),
    addGroup,
    groupNameProblem,
    renameGroup,
    removeGroup,
    removeRecent,
    clearRecents,
    setTag,
  };
});
