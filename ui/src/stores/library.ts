import { defineStore } from 'pinia';
import { computed, shallowRef } from 'vue';
import { commands, events, type Bookmark_Serialize, type BookmarkGroup, type Recent } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { fullLocation, nameOf, parentOf } from '@/model/paths';
import { useDialogs } from './dialogs';
import { useNotices } from './notices';
import { useOperations } from './operations';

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

  /**
   * Adds `path` to a group, at `index` when given, else at its end. Names it after the folder.
   * A folder already saved in another group moves to this one: a folder is saved once.
   */
  async function addFavorite(path: string, groupId: string = DEFAULT_GROUP_ID, index?: number): Promise<void> {
    if (favorites.value.some((favorite) => favorite.path === path && favorite.groupId === groupId)) {
      notices.show(`${quoted(nameOf(path) || path)} is already in that group.`);
      return;
    }
    try {
      const added = await call(commands.favoriteAdd({ groupId, path, name: nameOf(path) || path }));
      favorites.value = [...favorites.value.filter((favorite) => favorite.id !== added.id), added];
      if (index !== undefined || added.groupId !== groupId) {
        const end = favorites.value.filter((favorite) => favorite.groupId === groupId && favorite.id !== added.id).length;
        favorites.value = await call(commands.favoriteMove(added.id, groupId, index ?? end));
      }
    } catch (failure) {
      notices.failed('Couldn’t add the favourite', failure);
    }
  }

  /** Adds each folder of `paths` to a group, in order. */
  async function addFavorites(paths: readonly string[], groupId: string = DEFAULT_GROUP_ID): Promise<void> {
    for (const path of paths) {
      await addFavorite(path, groupId);
    }
  }

  async function removeFavorite(id: string): Promise<void> {
    try {
      await call(commands.favoriteRemove(id));
      favorites.value = favorites.value.filter((favorite) => favorite.id !== id);
    } catch (failure) {
      notices.failed('Couldn’t remove the favourite', failure);
    }
  }

  /** The favourite that opens `path`, in any group; one saved as `~/…` counts. */
  function favoriteAt(path: string, home: string): Bookmark_Serialize | null {
    return favorites.value.find((favorite) => fullLocation(favorite.path, home) === path) ?? null;
  }

  /** Adds `path` to Favorites, or removes the favourite that opens it. */
  async function toggleFavorite(path: string, home: string): Promise<void> {
    const found = favoriteAt(path, home);
    await (found ? removeFavorite(found.id) : addFavorite(path));
  }

  /** Moves a favourite to `index` in a group, its own or another. */
  async function moveFavorite(id: string, groupId: string, index: number): Promise<void> {
    try {
      favorites.value = await call(commands.favoriteMove(id, groupId, index));
    } catch (failure) {
      notices.failed('Couldn’t move the favourite', failure);
    }
  }

  /** Asks for a name and makes a group; its id, or null if cancelled or refused. */
  async function addGroup(): Promise<string | null> {
    const name = await dialogs.prompt({ title: 'New group', confirmLabel: 'Create', value: 'New Group' });
    if (name === null) {
      return null;
    }
    try {
      const group = await call(commands.groupAdd(name.trim()));
      groups.value = [...groups.value, group];
      return group.id;
    } catch (failure) {
      notices.failed('Couldn’t make the group', failure);
      return null;
    }
  }

  /** Removes a group and its favourites, after asking when it has any. */
  async function removeGroup(id: string): Promise<void> {
    const group = groups.value.find((each) => each.id === id);
    if (!group || id === DEFAULT_GROUP_ID) {
      return;
    }
    const count = favorites.value.filter((favorite) => favorite.groupId === id).length;
    if (count > 0) {
      const ok = await dialogs.confirm({
        title: `Remove the group ${quoted(group.name)}?`,
        description: `${count === 1 ? 'Its favourite goes' : `Its ${count} favourites go`} with it. The folders themselves stay where they are.`,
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
    addFavorite,
    addFavorites,
    removeFavorite,
    favoriteAt,
    toggleFavorite,
    moveFavorite,
    addGroup,
    removeGroup,
    removeRecent,
    clearRecents,
    setTag,
  };
});
