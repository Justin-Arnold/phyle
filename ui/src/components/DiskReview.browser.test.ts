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

it('clears the active installation when filtering it away',async()=>{
  useDisk().tool='Applications';
  await expect.poll(()=>host.textContent).toContain('Player');
  Array.from(host.querySelectorAll('button')).find(b=>b.textContent?.includes('Player'))!.click();
  await nextTick();
  const field=host.querySelector<HTMLInputElement>('input[placeholder="Search apps or sources"]')!;
  field.value='nothing matches';
  field.dispatchEvent(new Event('input',{bubbles:true}));
  await nextTick();
  expect(host.textContent).not.toContain('Several installations');
});

it('separates the pair limit from skipped files and clears an image error on a new pair',async()=>{
  const disk=useDisk();
  disk.trail=[folder];
  disk.tool='Similar Media';
  mockIPC(cmd=>{
    if(cmd==='disk_media')return {
      pairs:[1,3].map(i=>({
        left:item(i,i+'.png'),right:item(i+1,(i+1)+'.png'),
        start_left:0,start_right:0,score:99,reason:'Layout',
      })),checked:4,skipped:[],omitted:0,limited:true,
    };
    if(cmd==='preview_stream_url')return 'data:image/svg+xml,%3Csvg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/%3E';
    throw new Error('Unexpected '+cmd);
  });
  await nextTick();
  button('Compare').click();
  await expect.poll(()=>host.querySelectorAll('img').length).toBe(2);
  expect(host.textContent).toContain('Pair limit reached');
  expect(host.textContent).not.toContain('0 files omitted');
  const zoom=host.querySelector<HTMLInputElement>('input[type="range"]')!;
  zoom.value='3';
  zoom.dispatchEvent(new Event('input',{bubbles:true}));
  const first=host.querySelector('img')!;
  first.dispatchEvent(new Event('error'));
  await nextTick();
  expect(first.style.width).toBe('300%');
  expect(host.textContent).toContain('Image unavailable');
  button('Keep both').click();
  await expect.poll(()=>host.querySelector('img')?.alt).toBe('3.png');
  expect(host.textContent).not.toContain('Image unavailable');
});

it('uses the requested position on the first paired seek',async()=>{
  const disk=useDisk();
  disk.trail=[folder];
  disk.tool='Similar Media';
  await nextTick();
  const mode=host.querySelector<HTMLSelectElement>('[aria-label="Media type"]')!;
  mode.value='Videos';
  mode.dispatchEvent(new Event('change',{bubbles:true}));
  await nextTick();
  button('Compare').click();
  await expect.poll(()=>host.querySelectorAll('video').length).toBe(2);
  const players=Array.from(host.querySelectorAll('video'));
  for (const player of players) {
    Object.defineProperty(player,'duration',{value:20});
    Object.defineProperty(player,'currentTime',{value:0,writable:true});
    player.dispatchEvent(new Event('loadedmetadata'));
  }
  await nextTick();
  const range=host.querySelector<HTMLInputElement>('[aria-label="Shared playback position"]')!;
  range.value='2.5';
  range.dispatchEvent(new Event('input',{bubbles:true}));
  await nextTick();
  expect(players.map(p=>p.currentTime)).toEqual([2.5,2.5]);
});
