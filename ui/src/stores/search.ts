import { defineStore } from 'pinia';
import { computed, ref, shallowRef, watch } from 'vue';
import { commands, events, type Hit_Serialize } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { parseLocation } from '@/model/paths';
import { defaultFilters, searchOptions, type SearchFilters, type SearchMatch } from '@/model/search';
import { usePane } from './pane';
import { useWorkspace } from './workspace';

/** How long typing must pause before a search starts. */
const WAIT_MS = 90;

export type SearchState = 'idle' | 'searching' | 'done' | 'stopped' | 'failed';

/**
 * The search dialog's state: what's typed, the filters, and the results,
 * which the backend streams as it finds better ones. Each search runs as a
 * backend job, cancelled when a newer one starts or the dialog closes.
 */
export const useSearch = defineStore('search', () => {
  const workspace = useWorkspace();
  const isOpen = ref(false);
  const query = ref('');
  const filters = shallowRef<SearchFilters>(defaultFilters);
  const results = shallowRef<readonly Hit_Serialize[]>([]);
  const counts = shallowRef({ scanned: 0, matched: 0 });
  const state = ref<SearchState>('idle');
  const problem = ref<string | null>(null);
  let jobId: string | null = null;
  let runs = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let listening = false;

  /** The folder searched: the active pane's, or the home folder. */
  const root = computed(() =>
    filters.value.root === 'home' ? workspace.home : usePane(workspace.activePane).location,
  );
  const isLocal = computed(() => parseLocation(root.value)?.kind === 'local');

  function listen(): void {
    if (listening || !inDesktopApp()) {
      return;
    }
    listening = true;
    void events.searchResults.listen(({ payload }) => {
      if (payload.jobId !== jobId) {
        return;
      }
      results.value = payload.results;
      counts.value = { scanned: payload.scannedEntries, matched: payload.matchedEntries };
    });
  }

  /** Cancels the search running now, if any. */
  function stop(): void {
    if (jobId !== null && state.value === 'searching') {
      void call(commands.jobCancel(jobId)).catch(() => {});
      state.value = 'stopped';
    }
    jobId = null;
  }

  async function run(): Promise<void> {
    stop();
    problem.value = null;
    const text = query.value.trim();
    const where = root.value;
    if (text === '' || where === '') {
      results.value = [];
      counts.value = { scanned: 0, matched: 0 };
      state.value = 'idle';
      return;
    }
    if (parseLocation(where)?.kind === 'archive') {
      results.value = [];
      problem.value = 'Archives can’t be searched. Extract it first, or search the folder it’s in.';
      state.value = 'failed';
      return;
    }
    if (!inDesktopApp()) {
      return;
    }
    listen();
    runs += 1;
    const id = `search-${Date.now().toString(36)}-${runs}`;
    jobId = id;
    state.value = 'searching';
    counts.value = { scanned: 0, matched: 0 };
    try {
      const found = await call(commands.searchRun(where, text, searchOptions(filters.value, isLocal.value, new Date()), id));
      if (jobId === id) {
        results.value = found.results;
        counts.value = { scanned: found.scannedEntries, matched: found.matchedEntries };
        state.value = 'done';
        jobId = null;
      }
    } catch (failure) {
      if (jobId !== id) {
        return;
      }
      jobId = null;
      if (failure instanceof PhyleError && failure.code === 'cancelled') {
        state.value = 'stopped';
      } else {
        problem.value = failure instanceof Error ? failure.message : String(failure);
        state.value = 'failed';
      }
    }
  }

  function schedule(): void {
    if (timer !== null) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      timer = null;
      void run();
    }, WAIT_MS);
  }

  watch([query, filters, root], () => {
    if (isOpen.value) {
      schedule();
    }
  });

  /** Opens the dialog matching names, contents or both. */
  function show(match: SearchMatch): void {
    filters.value = { ...filters.value, match };
    isOpen.value = true;
    schedule();
  }

  function close(): void {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    stop();
    isOpen.value = false;
  }

  /** Shows a result in the active pane: its folder, with it focused. */
  async function reveal(hit: Hit_Serialize): Promise<void> {
    const paneId = workspace.activePane;
    const pane = usePane(paneId);
    close();
    if (pane.location !== hit.parentPath) {
      await pane.open(hit.parentPath, { focus: hit.path });
    }
    pane.focusPath(hit.path);
    workspace.focusPane(paneId);
  }

  return {
    isOpen,
    query,
    filters,
    results,
    counts,
    state,
    problem,
    root,
    isLocal,
    show,
    close,
    stop,
    reveal,
    setFilters: (next: SearchFilters) => {
      filters.value = next;
    },
  };
});
