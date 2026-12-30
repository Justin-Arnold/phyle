import { afterEach, beforeEach, expect, it } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { displayPath } from '@/stores/cleanupReview';
import { useDisk } from '@/stores/disk';
import { useCollection } from '@/stores/collection';
import { useNotices } from '@/stores/notices';
import type { DiskRow_Serialize as Row } from '@/api/bindings';
import '@/theme/app.css';
import DiskExplorer from './DiskExplorer.vue';
import CleanupList from './CleanupList.vue';

const sample = (id:number, name:string, logical:number, disk:number):Row => ({
  id, name, path:'/test/'+name, logical, disk, parent:0, stamp:name, files:1, hidden:false,
  folder:false, mount:false, link:false, shared:false, protected:false, skipped:0,
});
const folder = {...sample(0,'test',120,24),path:'/test',folder:true,parent:null,files:2};
const video = sample(1,'video',20,20);
const sparse = sample(2,'sparse',100,4);
let scans = 0;
let stop:()=>void;
let host:HTMLElement;

beforeEach(()=>{
  scans=0;
  const pinia=createPinia();
  setActivePinia(pinia);
  mockIPC((cmd, payload)=>{
    if(cmd==='disk_scan') { scans++; return folder; }
    if(cmd==='disk_page'){
      const {logical}=payload as {logical:boolean};
      return {rows:logical?[sparse,video]:[video,sparse],trail:[folder],total:2};
    }
    throw new Error('Unexpected command '+cmd);
  }, {shouldMockEvents:true});
  host=document.createElement('div');
  document.body.append(host);
  const app=createVaporApp(DiskExplorer);
  app.use(pinia);
  app.mount(host);
  const listHost=document.createElement('div');
  document.body.append(listHost);
  const panel=createVaporApp(CleanupList);
  panel.use(pinia);
  panel.mount(listHost);
  stop=()=>{panel.unmount();app.unmount();host.remove();listHost.remove();};
});

afterEach(()=>{stop();clearMocks();});

it('links both rankings and collects by keyboard without rescanning',async()=>{
  const disk=useDisk();
  host.querySelector<HTMLButtonElement>('[data-location]')!.click();
  await expect.poll(()=>host.querySelector('[data-tile] button')?.textContent).toContain('video');
  const row=host.querySelector<HTMLButtonElement>('#disk-node-1')!;
  row.click();
  row.dispatchEvent(new KeyboardEvent('keydown',{key:'c',bubbles:true}));
  await disk.rank(true);
  await disk.sort(true);
  await nextTick();
  expect(host.querySelector('button[data-file]')?.textContent).toContain('sparse');
  expect(host.querySelector('button[id^="disk-node-"]')?.textContent).toContain('sparse');
  expect(useCollection().items.map(r=>r.name)).toEqual(['video']);
  expect(scans).toBe(1);
});

it('retains unchecked paths and starts with an empty collection in a new session',async()=>{
  const list=useCollection();
  list.add(video);
  list.add(sparse);
  await nextTick();
  document.querySelector<HTMLInputElement>('input[aria-label="sparse"]')!.click();
  expect(list.selection.roots.map(r=>r.name)).toEqual(['video']);
  expect(list.items).toHaveLength(2);
  expect(useCollection(createPinia()).items).toEqual([]);
});

it('keeps reference folders and retained copies out of ordinary cleanup',async()=>{
  const list=useCollection();
  list.collectDuplicates([{candidate:video,keeper:sparse}]);
  await list.submit('permanent',folder);
  expect(useNotices().current?.text).toContain('protected copies');
  expect(list.keepers.get(video.path)?.path).toBe(sparse.path);
  expect(list.items).toHaveLength(1);
});

it('keeps the ranking cursor and collection on the same file',async()=>{
  const disk=useDisk();
  await disk.scan('/test');
  await disk.rank(true);
  await nextTick();
  const first=host.querySelector<HTMLButtonElement>('#disk-file-1')!;
  first.click();
  first.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowDown',bubbles:true}));
  await nextTick();
  expect(document.activeElement?.id).toBe('disk-file-2');
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown',{key:'c',bubbles:true}));
  expect(useCollection().items.map(r=>r.name)).toEqual(['sparse']);
});

it('keeps the last published results and clears a collapsed child selection',async()=>{
  const disk=useDisk();
  await disk.scan('/test');
  disk.expanded.add(folder.id);
  disk.selected=video;
  await disk.toggle(folder);
  expect(disk.selected).toBeNull();
  mockIPC(cmd=>{
    if(cmd==='disk_scan')throw new Error('Offline');
    throw new Error('Unexpected '+cmd);
  });
  await disk.scan('/offline');
  expect(disk.root).toBe('/test');
  expect(disk.children).toEqual([video,sparse]);
  expect(disk.error).toBeTruthy();
});

it('uses a modal preview and closes it on a change of view',async()=>{
  const disk=useDisk();
  disk.visible=true;
  await disk.scan('/test');
  const row=host.querySelector<HTMLButtonElement>('#disk-node-2')!;
  row.focus();
  row.dispatchEvent(new KeyboardEvent('keydown',{key:' ',bubbles:true}));
  await expect.poll(()=>host.querySelector('dialog:modal')).not.toBeNull();
  expect(disk.selected?.id).toBe(2);
  expect(document.activeElement?.closest('dialog')).toBeTruthy();
  disk.visible=false;
  await nextTick();
  expect(host.querySelector('dialog')).toBeNull();
});

it('does not preview an unrepresentable path or collect a hidden old selection',async()=>{
  const disk=useDisk();
  await disk.scan('/test');
  disk.selected=video;
  const invalid={...sparse,skipped:1,protected:true};
  disk.branches=new Map([[0,[video,invalid]]]);
  await nextTick();
  const row=host.querySelector<HTMLButtonElement>('#disk-node-2')!;
  row.dispatchEvent(new KeyboardEvent('keydown',{key:' ',bubbles:true}));
  row.dispatchEvent(new KeyboardEvent('keydown',{key:'c',bubbles:true}));
  await nextTick();
  expect(host.querySelector('dialog')).toBeNull();
  expect(useCollection().items).toHaveLength(0);
});

it('collapses nested duplicates and rejects a reversed keeper dependency',()=>{
  const list=useCollection();
  const copy={...folder,path:'/backup'};
  list.collectDuplicates([{candidate:video,keeper:sparse},{candidate:folder,keeper:copy}]);
  expect(list.items).toEqual([folder]);
  list.collectDuplicates([{candidate:copy,keeper:folder}]);
  expect(list.items).toEqual([folder]);
  expect(list.keepers.get(folder.path)?.path).toBe(copy.path);
  list.completed([folder.path]);
  expect(list.keepers.size).toBe(0);
  expect(list.checked.size).toBe(0);
});

it('opens the remaining visible entries instead of an unrelated ranking',async()=>{
  const disk=useDisk();
  await disk.scan('/test');
  const rows=Array.from({length:100},(_,i)=>sample(i+1,'name-'+i,1,1));
  disk.branches=new Map([[0,rows]]);
  disk.totals=new Map([[0,rows.length]]);
  await nextTick();
  const other=Array.from(host.querySelectorAll<HTMLButtonElement>('[data-tile] button')).find(b=>b.textContent?.includes('Other'))!;
  expect(other).toBeTruthy();
  expect(host.querySelector('[data-grid="true"]')).toBeTruthy();
  other.click();
  await nextTick();
  const rest=host.querySelector('[aria-label="Other entries"]')!;
  expect(rest.querySelectorAll('[data-item]')).toHaveLength(82);
  expect(rest.textContent).toContain('name-99');
  expect(disk.ranked).toBe(false);
});

it('does not turn hidden bytes into an Other tile',async()=>{
  const disk=useDisk();
  await disk.scan('/test');
  disk.hidden=false;
  disk.branches=new Map([[0,[sparse]]]);
  await nextTick();
  expect(host.querySelectorAll('[data-tile]')).toHaveLength(1);
  expect(host.querySelector('[data-tile]')?.textContent).toContain('sparse');
});

it('publishes the current library and retained copies for resumed cleanup',async()=>{
  const list=useCollection();
  let seen:string[]=[];
  mockIPC((cmd,args)=>{
    if(cmd!=='disk_protect')throw new Error('Unexpected '+cmd);
    seen=(args as {paths:string[]}).paths;
    return null;
  });
  list.references.push('/new/library');
  list.collectDuplicates([{candidate:video,keeper:sparse}]);
  await list.syncProtection();
  expect(seen).toEqual(['/new/library',sparse.path]);
  list.drop(video.path);
  await list.syncProtection();
  expect(seen).toEqual(['/new/library']);
});

it('visibly separates significant spaces and isolates mixed-direction names',()=>{
  expect(displayPath('file  name')).toBe('file\\u0020\\u0020name');
  expect(displayPath('file ')).not.toBe(displayPath('file'));
  expect(displayPath('file ')).not.toBe(displayPath('file\\u0020'));
  expect(displayPath('/2026/שלום/12')).toBe('/2026/\u2068שלום\u2069/12');
  expect(displayPath('notes\nnext')).toBe('notes\\nnext');
});
