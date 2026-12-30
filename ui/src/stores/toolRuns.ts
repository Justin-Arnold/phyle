import { defineStore } from 'pinia';
import { computed, onScopeDispose, ref, shallowRef, watch } from 'vue';
import { commands, events, type OutputPage, type ToolRun_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import { useLayout } from './layout';
import { useNotices } from './notices';
import { useSettings } from './settings';
import { useSurface } from './surface';

// The backend owns session data and retention. This store only holds the
// visible page and the summaries needed to link Work and Log to it.
export const useToolRuns = defineStore('toolRuns', () => {
  const layout = useLayout();
  const surface = useSurface();
  const notices = useNotices();
  const runs = shallowRef<ToolRun_Serialize[]>([]);
  const active = computed(() => runs.value.filter(run => run.result === null));
  const byJournal = computed(() => new Map(runs.value.map(run => [run.journalId, run.id])));
  const selected = ref<string>();
  const current = computed(() => runs.value.find(run => run.id === selected.value));
  const page = shallowRef<OutputPage>();
  let wanted: string | undefined;
  let until: number | null = null;
  let pending: ReturnType<typeof setTimeout> | undefined;
  let revision = 0;
  let reading = 0;

  const laterEnds:number[]=[];
  function earlier() {
    if (!page.value) return;
    laterEnds.push(page.value.end);
    void read(page.value.start);
  }
  function later() {
    void read(laterEnds.pop() ?? null);
  }
  function close(): void {
    laterEnds.length=0;
    reading++;
    selected.value = undefined;
    page.value = undefined;
    until = null;
  }

  watch([() => surface.files, () => layout.previewVisible], close, { flush: 'sync' });
  watch(() => layout.previewTab, tab => {
    if (current.value && tab !== (current.value.result ? 'log' : 'work')) close();
  }, { flush: 'sync' });

  async function read(end: number | null = null): Promise<void> {
    const id = selected.value;
    if (!id) return;
    if(end===null)laterEnds.length=0;
    until = end;
    const token = ++reading;
    try {
      const data = await call(commands.toolOutput(id, end));
      if (token !== reading) return;
      if (data) page.value = data;
      else close();
    } catch (error) {
      if (token === reading) {
        close();
        notices.failed('Couldn’t read command output', error);
      }
    }
  }

  function show(id: string): void {
    const run = runs.value.find(item => item.id === id);
    if (!run) return;
    close();
    if (!layout.previewVisible) layout.togglePreview();
    layout.previewTab = run.result ? 'log' : 'work';
    selected.value = id;
    void read();
  }

  async function refresh(): Promise<void> {
    clearTimeout(pending);
    const token = ++revision;
    try {
      const updated = await commands.toolRuns();
      if (token !== revision) return;
      const wasRunning = current.value?.result === null;
      runs.value = updated;
      if (wanted && runs.value.some(run => run.id === wanted)) {
        if (surface.files) show(wanted);
        wanted = undefined;
      } else if (!current.value) close();
      else {
        if (wasRunning && current.value.result) layout.previewTab = 'log';
        await read(until);
      }
    } catch (error) {
      notices.failed('Couldn’t list running commands', error);
    } finally {
      if (token === revision && active.value.length) pending = setTimeout(refresh, 300);
    }
  }

  async function launched(id: string): Promise<void> {
    wanted = id;
    await refresh();
  }

  async function stop(id: string): Promise<void> {
    try {
      await commands.toolStop(id);
      await refresh();
    } catch (error) {
      notices.failed('Couldn’t stop command', error);
    }
  }

  function start(): void {
    const settings = useSettings();
    watch([
      () => settings.settings.outputPerRun,
      () => settings.settings.outputSession,
      () => settings.settings.outputSpill ? settings.settings.outputDisk : 0,
    ], async ([perRun, session, disk]) => {
      try {
        await call(commands.toolLimits(perRun, session, disk));
        await refresh();
      } catch (error) {
        notices.failed('Couldn’t apply output limits', error);
      }
    }, { immediate: true });
    const listening = events.journalChanged.listen(() => {
      if (runs.value.length) void refresh();
    });
    onScopeDispose(() => {
      revision++;
      clearTimeout(pending);
      void listening.then(unlisten => unlisten());
    });
  }

  return { earlier, later, page, active, current, byJournal, read, close, show, refresh, launched, stop, start };
});
