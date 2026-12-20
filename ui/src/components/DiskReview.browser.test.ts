import { afterEach, beforeEach, expect, it } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { useDisk } from '@/stores/disk';
import { useCollection } from '@/stores/collection';
import type { DiskRow_Serialize as Row } from '@/api/bindings';
import '@/theme/app.css';
import SimilarMedia from './SimilarMedia.vue';
import AppInventory from './AppInventory.vue';

const item = (id:number,name:string):Row => ({
  id,name,path:'/scan/'+name,logical:100,disk:4096,parent:0,stamp:name,files:1,hidden:false,
  folder:false,mount:false,link:false,shared:false,protected:false,skipped:0,
});
const folder = {...item(0,'scan'),path:'/scan',folder:true,parent:null,files:2};
let host:HTMLElement;
let stop:()=>void;
let actions:string[];
const button=(label:string)=>Array.from(host.querySelectorAll('button')).find(b=>b.textContent?.trim()===label)!;

beforeEach(()=>{
  const pinia=createPinia();
  setActivePinia(pinia);
  actions=[];
  mockIPC((cmd,payload)=>{
    if(cmd==='disk_tracking'){
      actions.push((payload as {action:string}).action);
      return {enabled:false,running:false,paused:false,supported:false,installed:false,records:0};
    }
    if(cmd==='disk_apps')return {apps:[{
      id:'org.example.Player',name:'Player',path:'/etc/profiles/example',source:'Nix · managed profile',
      shared:true,seen:null,requested:null,package:null,data:[],stamp:'stamp',
    }],runtimes:[],languages:null,flatpak:null};
    if(cmd==='disk_media')return {pairs:[{
      left:item(1,'a.png'),right:item(2,'b.png'),start_left:0,start_right:0,score:98,reason:'Colour and layout',
    }],checked:2,skipped:[],omitted:0,limited:false};
    if(cmd==='preview_stream_url')return 'data:image/svg+xml,%3Csvg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/%3E';
    throw new Error('Unexpected command '+cmd);
  },{shouldMockEvents:true});
  host=document.createElement('div');
  document.body.append(host);
  const mount=(component:typeof SimilarMedia | typeof AppInventory)=>{
    const area=document.createElement('div');
    host.append(area);
    const app=createVaporApp(component);
    app.use(pinia);
    app.mount(area);
    return app;
  };
  const media=mount(SimilarMedia);
  const apps=mount(AppInventory);
  stop=()=>{media.unmount();apps.unmount();host.remove();};
});

afterEach(()=>{stop();clearMocks();});

it('compares side by side and dismisses both files without submitting a cleanup',async()=>{
  const disk=useDisk();
  disk.trail=[folder];
  disk.tool='Similar Media';
  await nextTick();
  button('Compare').click();
  await expect.poll(()=>host.querySelectorAll('img').length).toBe(2);
  expect(host.textContent).toContain('98% similarity');
  button('Keep both').click();
  await nextTick();
  expect(host.textContent).toContain('Review complete');
  expect(useCollection().items).toHaveLength(0);
  expect(actions).toEqual([]);
});

it('leaves ambiguous installations unknown and never enables the helper on open',async()=>{
  useDisk().tool='Applications';
  await expect.poll(()=>host.textContent).toContain('Player');
  Array.from(host.querySelectorAll('button')).find(b=>b.textContent?.includes('Player'))!.click();
  await nextTick();
  expect(host.textContent).toContain('Several installations');
  expect(host.textContent).toContain('Unknown');
  expect(button('Uninstall…')).toBeUndefined();
  button('Activity').click();
  await nextTick();
  expect(button('Enable tracking…').disabled).toBe(true);
  expect(actions).toEqual(['status']);
});
