import { computed, ref, shallowRef, toRef } from 'vue';
import { defineStore } from 'pinia';
import { commands, type DiskRow_Serialize as DiskRow } from '@/api/bindings';
import { call } from '@/api/call';
import { useNotices } from './notices';

import { useSurface } from './surface';
export { diskBuild } from './surface';

export const useDisk = defineStore('disk', () => {
  const visible = toRef(useSurface(), 'disk');
  const tools = ['Disk Explorer', 'Duplicate Finder', 'Junk Finder', 'Nix', 'Applications', 'Similar Media'] as const;
  const tool = ref<typeof tools[number]>('Disk Explorer');
  const root = ref('');
  const comparisonRoots = ref<string[]>([]);
  const pendingPath = ref('');
  const scanning = ref(false);
  const count = ref(0);
  const error = ref('');
  const hidden = ref(true);
  const logical = ref(false);
  const ranked = ref(false);
  const lastScan = ref('');
  const selected = shallowRef<DiskRow | null>(null);
  const trail = shallowRef<DiskRow[]>([]);
  const folder = computed(() => trail.value.at(-1));
  const branches = shallowRef(new Map<number, DiskRow[]>());
  const totals = shallowRef(new Map<number, number>());
  const files = shallowRef<DiskRow[]>([]);
  const fileCount = ref(0);
  const expanded = ref(new Set<number>());
  const notices = useNotices();
  let scanId = '';
  let pendingId = '';
  let version = 0;
  const bytes = (r: DiskRow) => logical.value ? r.logical : r.disk;
  const children = computed(() => branches.value.get(folder.value?.id ?? -1) ?? []);
  const say = (e: unknown) => e instanceof Error ? e.message : String(e);

  async function page(id: number, rank: boolean, offset = 0) {
    return call(commands.diskPage(scanId, id, rank, logical.value, hidden.value, offset));
  }
  function save(id: number, rows: DiskRow[], total: number) {
    branches.value = new Map(branches.value).set(id, rows);
    totals.value = new Map(totals.value).set(id, total);
  }
  async function more(id: number, rank: boolean) {
    const mine = version;
    const current = rank ? files.value : branches.value.get(id) ?? [];
    try {
      const result = await page(id, rank, current.length);
      if (mine !== version) return;
      if (rank) {
        files.value = current.concat(result.rows);
        fileCount.value = result.total;
      } else {
        save(id, current.concat(result.rows), result.total);
      }
    } catch (e) { notices.show(say(e)); }
  }
  async function toggle(item: DiskRow) {
    if (expanded.value.delete(item.id)) {
      if (selected.value?.path.startsWith(item.path+'/')) selected.value = null;
      return;
    }
    expanded.value.add(item.id);
    if (!branches.value.has(item.id)) await more(item.id, false);
  }
  async function focus(id: number) {
    const mine = ++version;
    try {
      const result = await page(id, false);
      if (mine !== version) return;
      trail.value = result.trail;
      save(id, result.rows, result.total);
      selected.value = null;
      files.value = [];
      fileCount.value = 0;
      if (ranked.value) await more(id, true);
    } catch(e) { if (mine === version) error.value = say(e); }
  }
  async function rank(show: boolean) {
    ranked.value = show;
    if (folder.value && show && !files.value.length) await more(folder.value.id, true);
  }
  async function sort(bySize: boolean, showHidden = hidden.value) {
    const id = folder.value?.id;
    if (id == null) return;
    const sameFilter = hidden.value === showHidden;
    const keep = sameFilter && selected.value;
    const wasRanked = keep && files.value.some(r=>r.id===keep.id);
    logical.value = bySize;
    hidden.value = showHidden;
    branches.value = new Map();
    totals.value = new Map();
    if (!sameFilter) expanded.value.clear();
    const focusing = focus(id);
    const mine = version;
    await focusing;
    if (mine !== version) return;
    for (const branch of expanded.value) {
      if (branch !== id) await more(branch, false);
      if (mine !== version) return;
    }
    if (keep) {
      await reveal(keep);
      while (mine===version && wasRanked && files.value.length<fileCount.value && !files.value.some(r=>r.id===keep.id)) {
        const before = files.value.length;
        await more(id,true);
        if (before >= files.value.length) break;
      }
    }
  }
  async function scan(path: string) {
    if (scanning.value || !path) return;
    // A session identifier also works on WebKit origins without randomUUID.
    const id = pendingId = `scan-${Date.now()}-${++version}`;
    scanning.value = true;
    pendingPath.value = path;
    error.value = '';
    count.value = 0;
    const timer = setInterval(() => {
      void call(commands.diskProgress(id, false)).then(n => {
        if (pendingId === id && scanning.value) count.value = n;
      }).catch(() => {});
    }, 300);
    try {
      const result = await call(commands.diskScan(id, path));
      scanId = id;
      selected.value = null;
      expanded.value.clear();
      branches.value = new Map();
      totals.value = new Map();
      files.value = [];
      fileCount.value = 0;
      trail.value = [result];
      root.value = result.path;
      lastScan.value = new Date().toLocaleTimeString();
      await focus(result.id);
    } catch(e) { error.value = say(e); }
    finally {
      clearInterval(timer);
      scanning.value = false;
    }
  }
  function stop() { void call(commands.diskProgress(pendingId, true)).catch(e => notices.show(say(e))); }
  function activate(row: DiskRow) {
    if (row.mount) void scan(row.path);
    else if (row.folder) void focus(row.id);
    else selected.value = row;
  }
  async function reveal(row: DiskRow) {
    if (row.parent === null) return;
    const mine = version;
    selected.value = row;
    const here = folder.value?.id;
    try {
      const containing = await page(row.parent, false);
      const start = containing.trail.findIndex(item => item.id === here);
      if (mine !== version || start < 0 || selected.value?.id!==row.id) return;
      const route = [...containing.trail.slice(start), row];
      for (let i = 0; i < route.length - 1; i++) {
        const id = route[i]!.id;
        if (id !== here) expanded.value.add(id);
        if (!branches.value.has(id)) await more(id, false);
        while (mine === version && !branches.value.get(id)?.some(n => n.id === route[i + 1]!.id)) {
          const before = branches.value.get(id)?.length ?? 0;
          if (before >= (totals.value.get(id) ?? 0)) break;
          await more(id, false);
          if (before === branches.value.get(id)?.length) break;
        }
        if (mine !== version) return;
      }
    } catch (e) { notices.show(say(e)); }
  }
  const junkPage = (id:number, offset:number) => call(commands.diskJunk(scanId,id,offset));
  function mediaTask() {
    const id = scanId;
    return {
      progress: (stop:boolean) => call(commands.diskMediaProgress(id,stop)),
      run: (folder:number,mode:string,partial:boolean,loose:boolean) => call(commands.diskMedia(id,folder,mode,partial,loose)),
    };
  }
  return { visible, comparisonRoots, pendingPath, tools, tool, junkPage, mediaTask, root, scanning, count, error, hidden, logical, ranked, lastScan,
    selected, trail, folder, branches, totals, files, fileCount, expanded, children,
    bytes, scan, stop, activate, toggle, reveal, more, focus, sort, rank };
});
