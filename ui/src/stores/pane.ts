import { defineStore } from 'pinia';
import {
  computed,
  effectScope,
  shallowReactive,
  shallowRef,
  type ComputedRef,
  type EffectScope,
} from 'vue';
import { commands } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { MOST_KEYS, trustHostKey } from '@/api/hostKey';
import { sudoAllowed, withPassword } from '@/api/sudo';
import { inDesktopApp } from '@/api/window';
import { measureSpan } from '@/diagnostics/latency';
import type { Entry } from '@/model/entry';
import { visibleEntries } from '@/model/filter';
import { outline } from '@/model/outline';
import {
  canGoBack,
  canGoForward,
  historyBack,
  historyForward,
  historyFollow,
  historyStart,
  historyVisit,
  type History,
  type Navigation,
} from '@/model/history';
import { mountPointOf } from '@/model/mounts';
import { formatLocation, nameOf, parentOf, parseLocation } from '@/model/paths';
import {
  clearSelection,
  createSelection,
  effectiveSelection,
  focusedPath,
  moveCursor,
  reconcileSelection,
  type Selection,
} from '@/model/selection';
import { mergeSorted, sortEntries, type SortDirection, type SortKey } from '@/model/sorting';
import {
  activateTab,
  addTab,
  canAddTab,
  closeOtherTabs,
  closeTab,
  cycleTab,
  moveTab,
  otherTabs,
  singleTab,
  type TabOrder,
} from '@/model/tabs';
import { emptyTypeAhead, typeAhead, type TypeAheadState } from '@/model/typeAhead';
import { folderSource, SYNTHETIC_ROOT, type Listing } from '@/sources';
import { remoteIdOf, useDrives } from './drives';
import { useNotices } from './notices';
import { useSettings } from './settings';

export type PaneId = 'left' | 'right';
export type ViewMode = 'list' | 'grid' | 'columns';

/** A listing this long counts as the big folder the opening time is judged on. */
const BIG_FOLDER = 50_000;

/**
 * Tabs in the background keep their listing only if they're among the two
 * used most recently and hold at most this many entries; the rest reload
 * when shown again.
 */
const KEPT_BACKGROUND_TABS = 2;
const KEPT_BACKGROUND_ENTRIES = 1500;

/** A follow waits for a real match before taking over the tab's listing. */
interface Follow {
  signal: AbortSignal;
  allow: () => boolean;
}

type NavigationStarted = (direction: Navigation) => ((path: string) => void) | undefined;

interface ListingOptions extends OpenOptions {
  history?: History;
  arrived?: (path: string) => void;
  follow?: Follow;
}

export interface OpenOptions {
  /** Add the folder to the back/forward history (the default). */
  record?: boolean;
  /** The path to put the cursor on, such as the folder just left. */
  focus?: string;
  /** Reveal this exact item. Never substitute the first row if it is absent. */
  reveal?: { path: string; kind: 'file' | 'directory' };
}

/** What a tab starts from: a new tab, one restored from the session, or one moved from the other pane. */
export interface TabSeed {
  readonly path: string;
  readonly view?: ViewMode;
  readonly sortKey?: SortKey;
  readonly sortDirection?: SortDirection;
  readonly history?: History | null;
}

/** A tab's reactive state. Only its top-level fields are reactive: listings stay plain. */
interface TabState {
  location: string;
  entries: readonly Entry[];
  loading: boolean;
  /** The tab shows the folder being listed while more of it is still coming. */
  streaming: boolean;
  /** Counts the listings of the tab's folder that finished, for views that list along with it. */
  listed: number;
  error: string | null;
  /** The folder refused access, and sudo may be offered for it. */
  denied: boolean;
  /** The folder's SFTP server has a key that isn't trusted yet. */
  untrusted: boolean;
  /** The folder's server asked for more to sign in, such as a code, and nobody answered. */
  signInNeeded: boolean;
  sortKey: SortKey;
  sortDirection: SortDirection;
  query: string;
  selection: Selection;
  history: History | null;
  view: ViewMode;
  /**
   * The folders open in place in list view, each with its listing (null
   * while it loads). Replaced, never changed, so the list follows it.
   */
  expanded: ReadonlyMap<string, readonly Entry[] | null>;
}

interface Tab {
  readonly id: string;
  readonly state: TabState;
  readonly scope: EffectScope;
  readonly visible: ComputedRef<readonly Entry[]>;
  /** Each visible row's level in list view: 0 for the folder's own items; empty when no folder is open. */
  readonly levels: ComputedRef<readonly number[]>;
  readonly paths: ComputedRef<readonly string[]>;
  latestRequest: number;
  /** Rapid history presses count from the last request, even before its first row. */
  pendingHistory?: History;
  /** The item to reveal when retrying a listing after an access prompt. */
  retryReveal?: OpenOptions['reveal'];
  /** The latest listing asked for each open folder, so an older answer is dropped. */
  folderRequests: Map<string, number>;
  /** The listing of the tab's folder under way, stopped when the tab moves on. */
  listing: Listing | null;
  /** The listings of open folders under way, stopped when the folder closes. */
  folderListings: Map<string, AbortController>;
  typed: TypeAheadState;
  lastShownAt: number;
  scrollTop: number;
  /** Set when the listing was let go; the tab reloads it when shown. */
  dropped: { focus: string | null; picked: readonly string[] } | null;
  /** The folder shown was listed with sudo, so a reload without it is expected to be refused. */
  elevated: boolean;
}

let tabCounter = 0;

/** Whether `listing` is `before` with more entries after it. */
function extendsListing(listing: readonly Entry[], before: readonly Entry[]): boolean {
  if (listing.length <= before.length || before.length === 0) {
    return false;
  }
  for (let index = 0; index < before.length; index += 1) {
    if (listing[index] !== before[index]) {
      return false;
    }
  }
  return true;
}

/**
 * `path` as a pane keeps it, with a leading `~` expanded. The backend lists
 * `~/…` too, but the items it lists, the refresh after a move and the
 * watcher's events all use full paths, and they find a pane by its location.
 */
async function fullPath(path: string): Promise<string> {
  if (path !== '~' && !path.startsWith('~/')) {
    return path;
  }
  const home = await folderSource()
    .home()
    .catch(() => '');
  const location = home ? parseLocation(path, home) : null;
  return location ? formatLocation(location) : path;
}

/** Whether a folder belongs in Recents: real local and remote folders only. */
export function isRecordable(path: string): boolean {
  if (path === SYNTHETIC_ROOT || path.startsWith(`${SYNTHETIC_ROOT}/`)) {
    return false;
  }
  const kind = parseLocation(path)?.kind;
  return kind === 'local' || kind === 'remote';
}

/** Whether `path` is inside `folder`, at any depth. */
function isInside(path: string, folder: string): boolean {
  return path.startsWith(folder.endsWith('/') ? folder : `${folder}/`);
}

const noFolders: ReadonlyMap<string, readonly Entry[] | null> = new Map();

function definePane(id: PaneId) {
  return defineStore(`pane:${id}`, () => {
    const settings = useSettings();
    const tabs = new Map<string, Tab>();
    let navigationStarted: NavigationStarted | undefined;

    function createTab(seed: TabSeed): Tab {
      const state = shallowReactive<TabState>({
        location: '',
        entries: [],
        loading: false,
        error: null,
        denied: false,
        untrusted: false,
        signInNeeded: false,
        sortKey: seed.sortKey ?? 'name',
        sortDirection: seed.sortDirection ?? 'asc',
        query: '',
        selection: createSelection([]),
        history: seed.history ?? null,
        view: seed.view ?? settings.settings.defaultView,
        expanded: noFolders,
        streaming: false,
        listed: 0,
      });
      // Each tab sorts and filters its own listing; the scope is stopped when it closes.
      const scope = effectScope(true);
      const derived = scope.run(() => {
        // Sorting is the costly step, so filtering works on the sorted list and
        // a keystroke in the filter never sorts again.
        // A folder arriving in batches only grows, so each batch is merged into the
        // order already worked out rather than the whole listing sorted again.
        let lastSort: { input: readonly Entry[]; key: SortKey; direction: SortDirection; output: Entry[] } | null = null;
        const sorted = computed(() => {
          const input = state.entries;
          const key = state.sortKey;
          const direction = state.sortDirection;
          const last = lastSort;
          const output =
            last !== null && last.key === key && last.direction === direction && extendsListing(input, last.input)
              ? mergeSorted(last.output, input.slice(last.input.length), key, direction)
              : sortEntries(input, key, direction);
          lastSort = { input, key, direction, output };
          return output;
        });
        // Each open folder's items sort the same way, once per listing and order.
        const sortedFolders = new WeakMap<readonly Entry[], { key: string; entries: readonly Entry[] }>();
        const sortedIn = (folder: string): readonly Entry[] | null | undefined => {
          const listing = state.expanded.get(folder);
          if (!listing) {
            return listing;
          }
          const key = `${state.sortKey}:${state.sortDirection}`;
          const known = sortedFolders.get(listing);
          if (known?.key === key) {
            return known.entries;
          }
          const entries = sortEntries(listing, state.sortKey, state.sortDirection);
          sortedFolders.set(listing, { key, entries });
          return entries;
        };
        // Open folders show their items in list view only; the other views show the folder's own.
        const laidOut = computed(() => {
          const filter = { showHidden: settings.settings.showHidden, query: state.query };
          if (state.view !== 'list' || state.expanded.size === 0) {
            return { entries: visibleEntries(sorted.value, filter), levels: [] };
          }
          return outline(sorted.value, sortedIn, filter);
        });
        const visible = computed(() => laidOut.value.entries);
        const levels = computed(() => laidOut.value.levels);
        const paths = computed(() => visible.value.map((entry) => entry.path));
        return { visible, levels, paths };
      });
      if (!derived) {
        throw new Error('A tab could not be set up');
      }
      const tab: Tab = {
        id: `${id}-tab-${++tabCounter}`,
        state,
        scope,
        ...derived,
        latestRequest: 0,
        folderRequests: new Map(),
        listing: null,
        folderListings: new Map(),
        typed: emptyTypeAhead,
        lastShownAt: Date.now(),
        scrollTop: 0,
        dropped: null,
        elevated: false,
      };
      state.location = seed.path;
      tabs.set(tab.id, tab);
      return tab;
    }

    const first = createTab({ path: '' });
    const order = shallowRef<TabOrder>(singleTab(first.id));

    const active = computed(() => tabs.get(order.value.active) ?? first);
    const state = computed(() => active.value.state);
    const visible = computed(() => active.value.visible.value);
    const levels = computed(() => active.value.levels.value);
    const paths = computed(() => active.value.paths.value);
    const focused = computed(() => {
      const path = focusedPath(state.value.selection, paths.value);
      return path === null ? null : (visible.value[state.value.selection.cursor] ?? null);
    });
    const selectedPaths = computed(() => effectiveSelection(state.value.selection, paths.value));

    /** Changes what a tab lists and keeps its selection on the same paths. */
    function changeList(tab: Tab, change: () => void): void {
      const before = tab.paths.value;
      change();
      tab.state.selection = reconcileSelection(tab.state.selection, before, tab.paths.value);
    }

    /**
     * Lists `path` into `tab`; with `sudoPassword`, through sudo, and a refused
     * password is thrown. A new folder shows from its first batch and fills in
     * as the rest arrives; a reload of the folder shown is swapped in whole.
     * Resolves once the whole folder has arrived.
     */
    async function openIn(
      tab: Tab,
      asked: string,
      options: ListingOptions = {},
      sudoPassword: string | null = null,
      mountTried = false,
    ): Promise<boolean> {
      const s = tab.state;
      const { follow } = options;
      const begin = () => {
        const request = ++tab.latestRequest;
        tab.pendingHistory = options.history;
        tab.retryReveal = undefined;
        tab.listing?.stop();
        tab.listing = null;
        s.loading = true;
        if (sudoPassword === null) {
          s.error = null;
          s.denied = false;
          s.untrusted = false;
          s.signInNeeded = false;
        }
        return request;
      };
      // A speculative listing must leave even a streaming or failed folder
      // alone until the other pane has a match it can actually show.
      let request = follow ? null : begin();
      const current = () => request === null ? !follow?.signal.aborted : request === tab.latestRequest;
      const path = await fullPath(asked);
      if (!current()) {
        return false;
      }
      const reload = !follow && !options.reveal && path === s.location && s.entries.length > 0;
      const gathered: Entry[] = [];
      let switched = false;
      let arrived = performance.now();
      // The item the cursor goes to once it arrives, and the items picked again, for a let-go tab.
      let want = options.reveal?.path ?? options.focus;
      let repick: readonly string[] = [];
      // The selection set while placing the cursor is still ours: you haven't moved it since.
      let placed: Selection | null = null;

      const place = () => {
        const paths = tab.paths.value;
        const selection = createSelection(paths, want);
        if (options.reveal) {
          const row = tab.visible.value[selection.cursor];
          placed = row?.path === options.reveal.path && row.kind === options.reveal.kind ? selection : createSelection([]);
          s.selection = placed;
          return;
        }
        const existing = new Set(paths);
        const picked = repick.filter((each) => existing.has(each));
        placed = picked.length > 0 ? { ...selection, picked: new Set(picked) } : selection;
        s.selection = placed;
      };

      // The tab moves to the folder: the first batch is here, or the folder is empty.
      const switchTo = (first: readonly Entry[]) => {
        if (follow) {
          if (!follow.allow()) {
            listing.stop();
            return;
          }
          follow.signal.removeEventListener('abort', cancel);
          request = begin();
          tab.listing = listing;
        }
        const restore = tab.dropped;
        tab.dropped = null;
        if (path === s.location && restore && !options.reveal) {
          // A tab whose listing was let go gets its selection back.
          s.entries = first;
          want = restore.focus ?? undefined;
          repick = restore.picked;
        } else {
          const isNewFolder = path !== s.location || s.entries.length === 0;
          s.location = path;
          s.query = '';
          stopFolderListings(tab);
          s.expanded = noFolders;
          s.entries = first;
          tab.typed = emptyTypeAhead;
          tab.scrollTop = 0;
          if (options.history) {
            s.history = options.history;
          } else if (options.record !== false) {
            s.history = s.history ? historyVisit(s.history, path) : historyStart(path);
          }
          if (isNewFolder && inDesktopApp() && isRecordable(path)) {
            void call(commands.recentsPush(path, nameOf(path) || path)).catch(() => {});
          }
          tab.elevated = false;
        }
        if (sudoPassword !== null) {
          s.error = null;
          s.denied = false;
        }
        place();
        switched = true;
        tab.pendingHistory = undefined;
        s.streaming = true;
        options.arrived?.(path);
      };

      const onBatch = (batch: readonly Entry[]) => {
        if (!current()) {
          return;
        }
        arrived = performance.now();
        if (reload) {
          for (const entry of batch) {
            gathered.push(entry);
          }
        } else if (!switched) {
          switchTo(batch);
        } else if (placed !== null && s.selection === placed) {
          s.entries = s.entries.concat(batch);
          place();
        } else {
          // You moved the cursor, so it stays on its item as rows arrive around it.
          placed = null;
          changeList(tab, () => {
            s.entries = s.entries.concat(batch);
          });
        }
      };

      const listing = folderSource().stream(path, sudoPassword, onBatch, follow !== undefined);
      const cancel = () => listing.stop();
      if (follow) {
        follow.signal.addEventListener('abort', cancel, { once: true });
      } else {
        tab.listing = listing;
      }
      try {
        await listing.done;
        if (!current()) {
          return false;
        }
        if (reload) {
          changeList(tab, () => {
            s.entries = gathered;
          });
          // Two rapid history presses can land on an earlier visit to
          // this same folder without ever displaying the one in between.
          if (options.history) {
            s.history = options.history;
            options.arrived?.(path);
          }
          // A reload of the folder reloads the folders open inside it too.
          for (const folder of s.expanded.keys()) {
            void loadFolder(tab, folder, { quiet: true });
          }
        } else {
          if (!switched) {
            switchTo([]);
            if (!switched) {
              return false;
            }
          }
          // The approved limit is for a 50,000-item folder; smaller ones are recorded apart.
          void measureSpan(s.entries.length >= BIG_FOLDER ? 'open-folder' : 'open-small-folder', arrived);
        }
        if (options.reveal && s.selection.cursor < 0 && s.selection === placed) {
          const { path: target, kind } = options.reveal;
          const entry = s.entries.find((item) => item.path === target);
          const reason = entry?.isHidden
            ? 'is hidden. Turn on Show hidden files to see it.'
            : `is no longer available as a ${kind === 'file' ? 'file' : 'folder'}.`;
          useNotices().show(`“${nameOf(target)}” ${reason}`, 'error');
        }
        s.listed += 1;
        if (sudoPassword !== null) {
          tab.elevated = true;
          s.error = null;
          s.denied = false;
        }
        return true;
      } catch (failure) {
        const code = failure instanceof PhyleError ? failure.code : null;
        if (sudoPassword !== null && (code === 'sudo_rejected' || code === 'sudo_needs_password')) {
          throw failure;
        }
        if (!current() || code === 'cancelled') {
          return false;
        }
        if (follow && !switched) {
          // No indirect mounting, elevation, sign-in or trust prompts.
          throw failure;
        }
        // A folder on a drive that isn't mounted: mount the drive and try once more.
        if (code === 'missing' && !switched && !mountTried && mountPointOf(path) !== null) {
          if (await useDrives().mountFor(path) && request === tab.latestRequest) {
            return openIn(tab, path, options, null, true);
          }
        }
        if (request === tab.latestRequest) {
          if (tab.elevated && path === s.location && code === 'denied') {
            // A folder opened with sudo can't reload without the password, so it keeps its listing.
            return false;
          }
          // A listing that failed partway keeps the rows that came, under its error.
          s.error = failure instanceof Error ? failure.message : String(failure);
          s.denied = code === 'denied' && sudoAllowed([path]);
          s.untrusted = code === 'remote_host_key_unknown';
          s.signInNeeded = code === 'remote_sign_in_needed';
          if (s.denied || s.untrusted || s.signInNeeded) {
            tab.retryReveal = options.reveal;
          }
          if (path !== s.location) {
            // A folder that wouldn't open still becomes the tab's place, so the error shows where it belongs.
            s.location = path;
            s.entries = [];
            stopFolderListings(tab);
            s.expanded = noFolders;
            s.selection = createSelection([]);
          }
        }
        return false;
      } finally {
        follow?.signal.removeEventListener('abort', cancel);
        if (request === tab.latestRequest) {
          tab.pendingHistory = undefined;
          s.loading = false;
          s.streaming = false;
          tab.listing = null;
        }
      }
    }

    /** Stops the listings of every folder open in place in `tab`. */
    function stopFolderListings(tab: Tab): void {
      for (const controller of tab.folderListings.values()) {
        controller.abort();
      }
      tab.folderListings.clear();
    }

    function open(path: string, options: OpenOptions = {}): Promise<boolean> {
      const arrived = path !== state.value.location ? navigationStarted?.('visit') : undefined;
      return openIn(active.value, path, { ...options, arrived });
    }

    function followFolder(path: string, direction: Navigation, follow: Follow): Promise<boolean> {
      const history = state.value.history;
      return openIn(active.value, path, {
        follow,
        history: history ? historyFollow(history, path, direction) : historyStart(path),
      });
    }

    /** Lists the folder that refused access again, through sudo, after asking for the password. */
    async function openAsAdministrator(): Promise<boolean> {
      const tab = active.value;
      const path = tab.state.location;
      const refusal = new PhyleError('denied', tab.state.error ?? 'Access was denied.', path);
      try {
        return await withPassword(`Opening “${nameOf(path) || path}”`, refusal, (password) =>
          openIn(tab, path, { record: false, reveal: tab.retryReveal }, password),
        );
      } catch {
        // Cancelled, or the password was refused twice: the refusal stays shown.
        return false;
      }
    }
    /**
     * Shows the key of the folder's SFTP server, and lists the folder again
     * if the user trusts it; then the next key on the way, if the server is
     * reached through jump hosts.
     */
    async function trustServerKey(): Promise<boolean> {
      const tab = active.value;
      const path = tab.state.location;
      const remote = parseLocation(path);
      if (remote?.kind !== 'remote') {
        return false;
      }
      for (let asked = 0; asked < MOST_KEYS; asked += 1) {
        try {
          if (!(await trustHostKey(remote.remoteId))) {
            return false;
          }
        } catch (failure) {
          useNotices().failed('Couldn’t trust the server’s key', failure);
          return false;
        }
        if (tab.state.location !== path || tab.state.loading) {
          return false;
        }
        const listed = await openIn(tab, path, { record: false, reveal: tab.retryReveal });
        if (listed || !tab.state.untrusted || tab.state.location !== path) {
          return listed;
        }
      }
      return false;
    }
    /** Signs in to the folder's server, answering what it asks, and lists the folder again once in. */
    async function signIn(): Promise<boolean> {
      const tab = active.value;
      const path = tab.state.location;
      const remote = parseLocation(path);
      if (remote?.kind !== 'remote' || !(await useDrives().signIn(remote.remoteId))) {
        return false;
      }
      if (tab.state.location !== path || tab.state.loading) {
        return false;
      }
      return openIn(tab, path, { record: false, reveal: tab.retryReveal });
    }
    const refresh = () => (state.value.location ? open(state.value.location) : Promise.resolve(false));

    /**
     * Lists open folder `folder` into `tab`. One that won't list closes again;
     * a quiet reload, as after a change, closes it without a notice, since a
     * folder that went away simply isn't there any more.
     */
    async function loadFolder(tab: Tab, folder: string, options: { quiet?: boolean } = {}): Promise<void> {
      const request = (tab.folderRequests.get(folder) ?? 0) + 1;
      tab.folderRequests.set(folder, request);
      const location = tab.state.location;
      const current = () =>
        tab.folderRequests.get(folder) === request && tab.state.location === location && tab.state.expanded.has(folder);
      // A newer listing of the folder replaces this one; closing the folder or leaving its parent stops it.
      tab.folderListings.get(folder)?.abort();
      const controller = new AbortController();
      tab.folderListings.set(folder, controller);
      try {
        const listing = await folderSource().list(folder, null, { signal: controller.signal });
        if (current()) {
          changeList(tab, () => {
            tab.state.expanded = new Map(tab.state.expanded).set(folder, listing);
          });
        }
      } catch (failure) {
        if (current() && !(failure instanceof PhyleError && failure.code === 'cancelled')) {
          closeFolder(tab, folder);
          if (!options.quiet) {
            const reason = failure instanceof Error ? failure.message : String(failure);
            useNotices().show(`Couldn’t open “${nameOf(folder) || folder}”: ${reason}`, 'error');
          }
        }
      } finally {
        if (tab.folderListings.get(folder) === controller) {
          tab.folderListings.delete(folder);
        }
      }
    }

    /** Closes open folder `folder`, and the folders open inside it, in `tab`. */
    function closeFolder(tab: Tab, folder: string): void {
      const s = tab.state;
      const cursorPath = tab.paths.value[s.selection.cursor];
      const cursorInside = cursorPath !== undefined && isInside(cursorPath, folder);
      changeList(tab, () => {
        s.expanded = new Map([...s.expanded].filter(([open]) => open !== folder && !isInside(open, folder)));
      });
      for (const open of tab.folderRequests.keys()) {
        if (!s.expanded.has(open)) {
          tab.folderRequests.delete(open);
        }
      }
      for (const [open, controller] of tab.folderListings) {
        if (!s.expanded.has(open)) {
          controller.abort();
          tab.folderListings.delete(open);
        }
      }
      // The cursor was on something now hidden, so it goes to the folder that held it.
      const index = tab.paths.value.indexOf(folder);
      if (cursorInside && index >= 0) {
        s.selection = { ...s.selection, cursor: index, anchor: null };
      }
    }

    /** Opens `folder` in place in the active tab's list, or closes it. */
    async function setExpanded(folder: string, open: boolean): Promise<void> {
      const tab = active.value;
      if (open === tab.state.expanded.has(folder)) {
        return;
      }
      if (!open) {
        closeFolder(tab, folder);
        return;
      }
      tab.state.expanded = new Map(tab.state.expanded).set(folder, null);
      await loadFolder(tab, folder);
    }

    const toggleExpanded = (folder: string) => setExpanded(folder, !state.value.expanded.has(folder));

    /** → in list view: opens the focused folder in place, or, when it's open, moves to its first item. */
    function expandFocused(): void {
      const entry = focused.value;
      if (entry?.kind !== 'directory') {
        return;
      }
      if (!state.value.expanded.has(entry.path)) {
        void setExpanded(entry.path, true);
        return;
      }
      const cursor = state.value.selection.cursor;
      const next = paths.value[cursor + 1];
      if (next !== undefined && isInside(next, entry.path)) {
        select((sel, list) => moveCursor(sel, list, cursor + 1));
      }
    }

    /** ← in list view: closes the focused open folder, or moves to the folder holding the focused item. */
    function collapseFocused(): void {
      const entry = focused.value;
      if (!entry) {
        return;
      }
      if (entry.kind === 'directory' && state.value.expanded.has(entry.path)) {
        void setExpanded(entry.path, false);
        return;
      }
      const holder = parentOf(entry.path);
      const index = holder !== null && state.value.expanded.has(holder) ? paths.value.indexOf(holder) : -1;
      if (index >= 0) {
        select((sel, list) => moveCursor(sel, list, index));
      }
    }

    // Child columns own their listings for as long as column view is mounted.
    interface ColumnListings {
      entriesIn(folder: string): readonly Entry[] | undefined;
      refresh(folders: readonly string[]): Promise<void>;
    }
    let columns: ColumnListings | undefined;
    function registerColumns(listings: ColumnListings): () => void {
      columns = listings;
      return () => {
        if (columns === listings) {
          columns = undefined;
        }
      };
    }

    /** Whether the active tab shows `folder`'s items: it's the tab's folder, or open in place. */
    const showsFolder = (folder: string) => state.value.location === folder || state.value.expanded.has(folder);

    /** Reloads `folder` in the active tab, when it shows it. */
    function reloadFolder(folder: string): Promise<unknown> {
      if (folder === state.value.location) {
        return refresh();
      }
      return state.value.expanded.has(folder) ? loadFolder(active.value, folder, { quiet: true }) : Promise.resolve();
    }

    /** Items already listed in the pane, an expanded folder or a child column. */
    function entriesIn(folder: string): readonly Entry[] | null {
      if (folder === state.value.location) {
        return state.value.entries;
      }
      return state.value.expanded.get(folder) ?? columns?.entriesIn(folder) ?? null;
    }

    function goParent(): Promise<boolean> {
      const parent = parentOf(state.value.location);
      return parent === null ? Promise.resolve(false) : open(parent, { focus: state.value.location });
    }

    function moveInHistory(direction: 'back' | 'forward'): Promise<boolean> {
      const tab = active.value;
      const history = tab.pendingHistory ?? tab.state.history;
      const next = history && (direction === 'back' ? historyBack(history) : historyForward(history));
      if (!next) {
        return Promise.resolve(false);
      }
      return openIn(tab, next.entries[next.index] ?? '', {
        history: next,
        focus: direction === 'back' ? tab.state.location : undefined,
        arrived: navigationStarted?.(direction),
      });
    }

    /** Applies a selection change from the model to the active tab's list. */
    function select(change: (sel: Selection, paths: readonly string[]) => Selection): void {
      const tab = active.value;
      tab.state.selection = change(tab.state.selection, tab.paths.value);
    }

    /** Shows the active tab as a list, a grid or columns. */
    function setView(view: ViewMode): void {
      const tab = active.value;
      // Open folders show only in list view, so the list can change.
      changeList(tab, () => {
        tab.state.view = view;
      });
    }

    function setSort(key: SortKey, direction?: SortDirection): void {
      const tab = active.value;
      changeList(tab, () => {
        tab.state.sortDirection =
          direction ?? (key === tab.state.sortKey && tab.state.sortDirection === 'asc' ? 'desc' : 'asc');
        tab.state.sortKey = key;
      });
    }

    function setQuery(text: string): void {
      const tab = active.value;
      changeList(tab, () => {
        tab.state.query = text;
      });
    }

    /** Moves the cursor to `path` when the active tab lists it, as after a rename. */
    function focusPath(path: string): boolean {
      const index = active.value.paths.value.indexOf(path);
      if (index < 0) {
        return false;
      }
      select((sel, list) => moveCursor(clearSelection(sel), list, index));
      return true;
    }

    /** Keeps the active tab's selection on the same paths after its list changed from outside. */
    function keepSelection(before: readonly string[]): void {
      const tab = active.value;
      tab.state.selection = reconcileSelection(tab.state.selection, before, tab.paths.value);
    }

    /** Type-to-select: moves the cursor to the first name starting with what was typed. */
    function typeToSelect(key: string, now: number, isComposing = false): boolean {
      const tab = active.value;
      const names = tab.visible.value.map((entry) => entry.name);
      const result = typeAhead(tab.typed, key, now, names, tab.state.selection.cursor, { isComposing });
      tab.typed = result.state;
      if (result.index === null) {
        return false;
      }
      select((sel, list) => moveCursor(sel, list, result.index ?? sel.cursor));
      return true;
    }

    /** Lets go of the listings of background tabs beyond the few kept, to save memory. */
    function letGoOfOldListings(): void {
      const background = order.value.ids
        .filter((tabId) => tabId !== order.value.active)
        .map((tabId) => tabs.get(tabId))
        .filter((tab): tab is Tab => tab !== undefined && tab.state.entries.length > 0)
        .sort((a, b) => b.lastShownAt - a.lastShownAt);
      let kept = 0;
      for (const tab of background) {
        if (kept < KEPT_BACKGROUND_TABS && tab.state.entries.length <= KEPT_BACKGROUND_ENTRIES) {
          kept += 1;
          continue;
        }
        tab.dropped = {
          focus: focusedPath(tab.state.selection, tab.paths.value),
          picked: [...tab.state.selection.picked],
        };
        tab.state.entries = [];
        tab.state.expanded = noFolders;
      }
    }

    /**
     * The tabs showing the remote `id`: the active one lists again, or opens
     * `home` when the remote was removed; the others let go of their
     * listing, to list afresh, or go to `home`, when next shown.
     */
    async function remoteChanged(id: string, home: string | null): Promise<void> {
      const showing = order.value.ids
        .map((tabId) => tabs.get(tabId))
        .filter((tab): tab is Tab => tab !== undefined && remoteIdOf(tab.state.location) === id);
      for (const tab of showing.filter((each) => each !== active.value)) {
        tab.state.entries = [];
        tab.state.expanded = noFolders;
        if (home !== null) {
          tab.state.location = home;
        }
      }
      if (showing.includes(active.value)) {
        await (home === null ? refresh() : open(home));
      }
    }

    /** Shows tab `tabId`, reloading its listing if it was let go. */
    function showTab(tabId: string): void {
      const next = activateTab(order.value, tabId);
      if (next === order.value) {
        return;
      }
      active.value.lastShownAt = Date.now();
      order.value = next;
      const tab = active.value;
      tab.lastShownAt = Date.now();
      letGoOfOldListings();
      if (tab.state.location && (tab.dropped || tab.state.entries.length === 0) && !tab.state.loading) {
        void openIn(tab, tab.state.location, { record: false });
      }
    }

    /**
     * Opens a new tab after the active one, at `seed.path` (the active
     * folder by default), and shows it unless `show` is false, with the cursor
     * on `focus` once it arrives. Returns its id, or null when the pane
     * already holds its most tabs.
     */
    function newTab(
      seed: Partial<TabSeed> = {},
      options: { show?: boolean; at?: number; focus?: string; reveal?: OpenOptions['reveal'] } = {},
    ): string | null {
      if (!canAddTab(order.value)) {
        return null;
      }
      const from = active.value.state;
      const tab = createTab({
        path: seed.path ?? from.location,
        view: seed.view ?? settings.settings.defaultView,
        sortKey: seed.sortKey ?? from.sortKey,
        sortDirection: seed.sortDirection ?? from.sortDirection,
        history: seed.history ?? null,
      });
      const path = tab.state.location;
      tab.state.location = '';
      const show = options.show !== false;
      if (show) {
        active.value.lastShownAt = Date.now();
      }
      order.value = addTab(order.value, tab.id, { activate: show, at: options.at });
      if (path) {
        void openIn(tab, path, { record: !seed.history, focus: options.focus, reveal: options.reveal });
        if (seed.history) {
          tab.state.history = seed.history;
        }
      }
      if (show) {
        letGoOfOldListings();
      }
      return tab.id;
    }

    function disposeTab(tabId: string): void {
      const tab = tabs.get(tabId);
      if (tab) {
        tab.latestRequest += 1;
        tab.listing?.stop();
        tab.listing = null;
        stopFolderListings(tab);
        tab.scope.stop();
        tabs.delete(tabId);
      }
    }

    /** Closes a tab; the last one stays. Returns whether it closed. */
    function closeTabById(tabId: string): boolean {
      const wasActive = order.value.active === tabId;
      const next = closeTab(order.value, tabId);
      if (next === null || next === order.value) {
        return false;
      }
      order.value = next;
      disposeTab(tabId);
      if (wasActive) {
        const tab = active.value;
        tab.lastShownAt = Date.now();
        if (tab.state.location && (tab.dropped || tab.state.entries.length === 0) && !tab.state.loading) {
          void openIn(tab, tab.state.location, { record: false });
        }
      }
      return true;
    }

    function closeOthers(keep: string): void {
      const closing = otherTabs(order.value, keep);
      showTab(keep);
      order.value = closeOtherTabs(order.value, keep);
      closing.forEach(disposeTab);
    }

    const cycle = (step: 1 | -1) => showTab(cycleTab(order.value, step).active);
    const reorder = (tabId: string, to: number) => {
      order.value = moveTab(order.value, tabId, to);
    };

    /** What a tab is, for moving or copying it to the other pane, or for the session. */
    function seedOf(tabId: string): TabSeed | null {
      const tab = tabs.get(tabId);
      if (!tab) {
        return null;
      }
      const s = tab.state;
      return { path: s.location, view: s.view, sortKey: s.sortKey, sortDirection: s.sortDirection, history: s.history };
    }

    /** Replaces every tab with `seeds`, showing `showIndex`; used to restore a session. */
    function replaceTabs(seeds: readonly TabSeed[], showIndex: number): void {
      if (seeds.length === 0) {
        return;
      }
      const old = [...order.value.ids];
      const created = seeds.map((seed) => {
        const tab = createTab(seed);
        return tab;
      });
      const shown = created[Math.max(0, Math.min(created.length - 1, showIndex))] ?? created[0];
      if (!shown) {
        return;
      }
      order.value = { ids: created.map((tab) => tab.id), active: shown.id };
      old.forEach(disposeTab);
      // Only the shown tab loads now; the others load when first shown.
      const path = shown.state.location;
      shown.state.location = '';
      void openIn(shown, path, { record: !shown.state.history });
    }

    /** The tab strip's view of each tab. */
    const tabList = computed(() =>
      order.value.ids.map((tabId) => {
        const tab = tabs.get(tabId);
        const location = tab?.state.location ?? '';
        return {
          id: tabId,
          location,
          title: nameOf(location) || location || 'New tab',
          loading: tab?.state.loading ?? false,
          active: tabId === order.value.active,
        };
      }),
    );

    return {
      id,
      // The active tab, as the panes show it.
      location: computed(() => state.value.location),
      entries: computed(() => state.value.entries),
      loading: computed(() => state.value.loading),
      /** The folder shown is still arriving. */
      streaming: computed(() => state.value.streaming),
      /** Counts the finished listings of the folder shown. */
      listed: computed(() => state.value.listed),
      error: computed(() => state.value.error),
      denied: computed(() => state.value.denied),
      untrusted: computed(() => state.value.untrusted),
      signInNeeded: computed(() => state.value.signInNeeded),
      sortKey: computed(() => state.value.sortKey),
      sortDirection: computed(() => state.value.sortDirection),
      query: computed(() => state.value.query),
      view: computed(() => state.value.view),
      showHidden: computed(() => settings.settings.showHidden),
      selection: computed(() => state.value.selection),
      history: computed(() => state.value.history),
      visible,
      levels,
      paths,
      focused,
      /** The folders open in place in list view. */
      expanded: computed(() => state.value.expanded),
      /** The folders the active tab shows items of: its own, and those open in place. */
      shownFolders: computed(() => [state.value.location, ...state.value.expanded.keys()].filter(Boolean)),
      selectedPaths,
      canGoBack: computed(() => (state.value.history ? canGoBack(state.value.history) : false)),
      canGoForward: computed(() => (state.value.history ? canGoForward(state.value.history) : false)),
      open,
      openAsAdministrator,
      trustServerKey,
      signIn,
      refresh,
      goParent,
      goBack: () => moveInHistory('back'),
      goForward: () => moveInHistory('forward'),
      onNavigation(start: NavigationStarted) {
        navigationStarted = start;
      },
      followFolder,
      select,
      setSort,
      setView,
      setQuery,
      keepSelection,
      focusPath,
      setExpanded,
      toggleExpanded,
      expandFocused,
      collapseFocused,
      showsFolder,
      reloadFolder,
      registerColumns,
      refreshColumns: (folders: readonly string[]) => columns?.refresh(folders),
      remoteChanged,
      entriesIn,
      typeToSelect,
      // Tabs.
      activeTabId: computed(() => order.value.active),
      tabList,
      canAddTab: computed(() => canAddTab(order.value)),
      newTab,
      showTab,
      closeTab: closeTabById,
      closeOthers,
      nextTab: () => cycle(1),
      previousTab: () => cycle(-1),
      reorder,
      seedOf,
      replaceTabs,
      /** The active tab's remembered scroll position. */
      scrollTop: () => active.value.scrollTop,
      rememberScroll: (top: number) => {
        active.value.scrollTop = top;
      },
    };
  });
}

const leftPane = definePane('left');
const rightPane = definePane('right');

export function usePane(id: PaneId) {
  return id === 'left' ? leftPane() : rightPane();
}

/** Reloads `folders` where a pane shows them, open in place included. */
export async function reloadShowing(folders: readonly (string | null)[]): Promise<void> {
  const wanted = [...new Set(folders.filter((folder): folder is string => folder !== null))];
  await Promise.all(
    [usePane('left'), usePane('right')].flatMap((pane) => [
      ...wanted.filter((folder) => pane.showsFolder(folder)).map((folder) => pane.reloadFolder(folder)),
      pane.refreshColumns(wanted),
    ]),
  );
}

/**
 * After the remote `id` changed, lists again what each pane's tabs show of
 * it; after it was removed, sends them to `home` instead.
 */
export async function reloadRemote(id: string, home: string | null = null): Promise<void> {
  await Promise.all([usePane('left'), usePane('right')].map((pane) => pane.remoteChanged(id, home)));
}

export type PaneStore = ReturnType<typeof usePane>;
