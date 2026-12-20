import { afterEach, beforeEach, expect, it } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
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
