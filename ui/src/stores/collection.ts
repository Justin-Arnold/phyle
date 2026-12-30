import { computed, ref, shallowRef, toRef, watch } from 'vue';
import { defineStore } from 'pinia';
import { commands, type DiskRow_Serialize as Row, type CleanupAction } from '@/api/bindings';
import { call } from '@/api/call';
import { cleanupSelection, included } from '@/model/cleanup';
import { useJobs } from './jobs';
import { diskBuild, useSurface } from './surface';
import { useDisk } from './disk';
import { usePane } from './pane';
import { useWorkspace } from './workspace';
import { useNotices } from './notices';
import { actionName, confirmCleanup } from './cleanupReview';

export const useCollection = defineStore('collection', () => {
  const items = shallowRef<Row[]>([]);
  const checked = ref(new Set<string>());
  const references = ref<string[]>([]);
  const keepers = ref(new Map<string,{path:string;stamp:string}>());
  const open = toRef(useSurface(), 'cleanup');
  const busy = ref(false);
  const status = ref('');
  const outcomes = shallowRef<{path:string; result:string}[]>([]);
  const disk = useDisk();
  const notices = useNotices();
  const jobs = useJobs();
  const selected = computed(() => items.value.filter(r => checked.value.has(r.path)));
  const excluded = computed(() => items.value.filter(r => !checked.value.has(r.path)).map(r => r.path));
  const selection = computed(() => cleanupSelection(selected.value, excluded.value));
  const bytes = computed(() => selection.value.roots.reduce((n,r) => n + r.disk, 0));
  const protections = computed(() => [...new Set([...references.value, ...Array.from(keepers.value.values(), k => k.path)])]);
  // Serialize changes so a slow response cannot restore an older policy.
  let pending = Promise.resolve();
  function syncProtection() {
    const paths = protections.value;
    pending = pending.catch(() => {}).then(async () => { await call(commands.diskProtect(paths)); });
    return pending;
  }
  if (diskBuild) watch(protections, () => {
    void syncProtection().catch(e => notices.failed('Could not update cleanup protections', e));
  });

  const removed = shallowRef<string[]>([]);
  function completed(paths:string[]) {
    if (!paths.length) return;
    for (const item of items.value) {
      if (paths.some(p => included(item.path,p))) drop(item.path);
    }
    removed.value = paths;
  }
  function add(row: Row) {
    if (busy.value || row.protected) return;
    items.value = [...items.value.filter(r => r.path !== row.path), row];
    checked.value.add(row.path);
    status.value = '';
    notices.show('Collected ' + row.name, 'info', {label:'Review', run:() => {open.value=true;}});
  }
  function drop(path:string) {
    keepers.value.delete(path);
    items.value = items.value.filter(item => item.path !== path);
    checked.value.delete(path);
  }
  function all(value:boolean) {
    checked.value = new Set(value ? items.value.map(r => r.path) : []);
  }
  function collectDuplicates(pairs:{candidate:Row;keeper:Row}[]) {
    if (busy.value) return;
    const roots = cleanupSelection(pairs.map(p=>p.candidate), []).roots;
    const proposed = pairs.filter(p=>roots.includes(p.candidate));
    const dependencies = new Map(keepers.value);
    for (const {candidate,keeper} of proposed) dependencies.set(candidate.path,keeper);
    const candidates = [...new Set([...dependencies.keys(), ...items.value.map(r=>r.path)])];
    for (const keeper of dependencies.values()) {
      if (candidates.some(p=>included(keeper.path,p)||included(p,keeper.path))) {
        notices.show('A copy to keep is already in cleanup. Remove it before changing the keep rule.', 'error');
        return;
      }
    }
    const combined=new Map(items.value.map(r=>[r.path,r]));
    for (const {candidate,keeper} of proposed) {
      if(candidate.protected) continue;
      keepers.value.set(candidate.path,{path:keeper.path,stamp:keeper.stamp});
      combined.set(candidate.path,candidate);
      checked.value.add(candidate.path);
    }
    items.value=[...combined.values()];
    open.value=true;
  }
  async function fromFiles() {
    if (busy.value) return;
    const paths = new Set(usePane(useWorkspace().activePane).selectedPaths);
    if (!paths.size) return notices.show('Select files or folders in the active pane.');
    busy.value = true;
    status.value = 'Checking selection…';
    const accepted = [];
    const skipped = [];
    for (const path of paths) {
      try {
        if (path.includes('�')) throw new Error('Ambiguous filename. Nothing collected.');
        if (!path.startsWith('/')) throw new Error('Choose a mounted location.');
        const row = await call(commands.diskInspect(path));
        if (row.path.includes('�') || row.protected) throw new Error('Protected or incomplete.');
        accepted.push(row);
      } catch(e) { skipped.push({path, result:e instanceof Error ? e.message : String(e)}); }
    }
    busy.value = false;
    const combined = new Map(items.value.map(r=>[r.path,r]));
    for (const item of accepted) {
      combined.set(item.path,item);
      checked.value.add(item.path);
    }
    items.value = [...combined.values()];
    outcomes.value = skipped;
    status.value = accepted.length + ' collected' + (skipped.length ? ' · ' + skipped.length + ' skipped' : '');
    open.value = true;
  }
  async function submit(action:CleanupAction, direct?:Row) {
    if (busy.value) return;
    const {roots, conflict} = direct ? cleanupSelection([direct], excluded.value) : selection.value;
    if (conflict) return notices.show('Unchecked item in selection · ' + conflict, 'error');
    if (!roots.length || roots.some(row=>row.protected)) return;
    const protectedPaths=protections.value;
    const blocked=roots.find(row=>protectedPaths.some(path=>included(path,row.path)||included(row.path,path)) ||
      Array.from(keepers.value.keys()).some(path=>path!==row.path && included(path,row.path)));
    if (blocked) return notices.show('Review protected copies inside '+blocked.path+' in Duplicate Finder.', 'error');
    busy.value = true;
    status.value = 'Checking files and drives…';
    const root = disk.root;
    try {
      let destination = null;
      if (action === 'move') {
        const path = await call(commands.diskChoose(true));
        if (!path) return;
        destination = await call(commands.diskDestination(path));
      }
      const entries = roots.map(({path,stamp})=>({path,stamp,keep:keepers.value.get(path) ?? null}));
      await syncProtection();
      const review = await call(commands.diskReview({action,destination,items:entries},null));
      if (!await confirmCleanup(review)) return;
      const ready = new Set(review.ready);
      const request = {kind:'cleanup' as const, action, destination, items:entries.filter(p=>ready.has(p.path))};
      const label = actionName[action] + ' · ' + ready.size + (ready.size === 1 ? ' item' : ' items');
      const original = root && disk.folder ? await call(commands.diskDestination(root)).catch(()=>null) : null;
      status.value = label;
      await syncProtection();
      const end = await jobs.run({request,label,detail:destination?.path ?? request.items[0]!.path});
      const results = end.outcome?.kind === 'batch' ? end.outcome.report.items : [];
      outcomes.value = [
        ...results.map(item => ({path:item.from, result:item.errors[0]?.message ?? item.status})),
        ...review.held.map(path => ({path, result:'Held for review'})),
      ];
      const done = results.filter(item=>item.status === 'completed').map(r=>r.from);
      completed(done);
      const left = entries.length - done.length;
      const summary = done.length + ' completed' + (left ? ' · ' + left + ' need review' : '');
      notices.show(summary, left ? 'error' : 'info', {label:'Details',run:()=>{open.value=true;}});
      if (root && disk.root === root && original && !disk.scanning) {
        const current = await call(commands.diskDestination(root)).catch(()=>null);
        if (current?.stamp === original.stamp) await disk.scan(root);
        else disk.error = 'The scan location changed. Choose a location again.';
      }
    } catch(e) {
      notices.failed('Cleanup could not start',e);
    } finally {
      busy.value = false;
      status.value = '';
    }
  }
  return {syncProtection,removed,completed,items,checked,open,busy,status,outcomes,selection,bytes,add,drop,all,fromFiles,submit,collectDuplicates,references,keepers};
});
