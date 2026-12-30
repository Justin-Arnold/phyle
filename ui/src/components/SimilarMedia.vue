<script setup vapor lang="ts">
import { computed, ref, shallowRef, useTemplateRef, watch } from 'vue';
import { FolderSearch } from 'lucide';
import { forgetMedia, mediaUrl } from '@/api/media';
import { formatSize } from '@/model/format';
import type { MediaMatches_Serialize as Results, MediaPair_Serialize as Pair } from '@/api/bindings';
import { useSurface } from '@/stores/surface';
import { useDisk } from '@/stores/disk';
import LucideIcon from './LucideIcon.vue';

const disk=useDisk();
const surface=useSurface();
const mode=ref('Photos');
const partial=ref(false);
const loose=ref(false);
const busy=ref(false);
const report=shallowRef<Results|null>(null);
const pairs=shallowRef<Pair[]>([]);
const selected=shallowRef<Pair|null>(null);
const checked=ref(0);
const error=ref('');
const zoom=ref(1);
const urls=ref<string[]>([]);
const details=ref(['','']);
const holder=useTemplateRef<HTMLElement>('holder');
const players=()=>Array.from(holder.value?.querySelectorAll<HTMLMediaElement>('video,audio')??[]);
const right=ref(false);
const playing=ref(false);
const position=ref(0);
const duration=ref(0);
const start=(index:number)=>index?(selected.value?.start_right??0):(selected.value?.start_left??0);
const sides=computed(()=>selected.value?[selected.value.left,selected.value.right]:[]);
let version=0;
let playback=0;
function pause(){
  playback++;
  playing.value=false;
  for(const player of players())player.pause();
}
function reset(){
  ++version;
  pause();
  report.value=null;
  selected.value=null;
  pairs.value=[];
  error.value='';
}
watch([mode,partial,loose,()=>disk.folder],()=>{if(busy.value)cancel();reset();});
watch(()=>disk.visible && !surface.cleanup && disk.tool==='Similar Media',active=>{
  if(!active) pause();
  else if(selected.value && mode.value!=='Photos') {
    // WebKit may suspend either player when its panel is hidden.
    error.value='';
    duration.value=0;
    for(const player of players()) player.load();
  }
});
async function compare(){
  if(!disk.folder || busy.value)return;
  reset();
  const mine=version;
  busy.value=true;
  checked.value=0;
  const task=disk.mediaTask();
  cancel=()=>{void task.progress(true).catch(()=>{});};
  const timer=setInterval(()=>{void task.progress(false).then(n=>{if(mine===version)checked.value=n;}).catch(()=>{});},300);
  try{
    const result=await task.run(disk.folder.id,mode.value,partial.value,loose.value);
    if(version!==mine)return;
    report.value=result;
    pairs.value=result.pairs;
    selected.value=result.pairs[0]??null;
  }catch(e){if(version===mine)error.value=e instanceof Error?e.message:String(e);}
  finally{clearInterval(timer);busy.value=false;}
}
let cancel=()=>{};
watch(selected,async pair=>{
  pause();
  if (pair) error.value='';
  zoom.value=1;
  urls.value=[];
  details.value=['',''];
  position.value=duration.value=0;
  right.value=false;
  if(!pair)return;
  try{
    forgetMedia([pair.left.path,pair.right.path]);
    const found=await Promise.all([pair.left,pair.right].map(async item=>{
      const url=new URL(await mediaUrl(item.path));
      if (url.protocol==='http:') url.searchParams.set('stamp',item.stamp);
      return url.href;
    }));
    if(pair===selected.value)urls.value=found;
  }catch{if(pair===selected.value)error.value='Unable to load one of these files.';}
});
function metadata(event:Event,index:number){
  const el=event.target;
  if(el instanceof HTMLImageElement){details.value[index]=el.naturalWidth+' × '+el.naturalHeight;return;}
  if(!(el instanceof HTMLMediaElement) || !players().includes(el))return;
  el.currentTime=start(index)+position.value;
  el.muted=index!==Number(right.value);
  const size=el instanceof HTMLVideoElement?el.videoWidth+' × '+el.videoHeight+' · ':'';
  details.value[index]=size+Math.round(el.duration)+' s';
  const times=players().map((p,i)=>p.duration-start(i));
  if(times.length===2 && times.every(Number.isFinite))duration.value=Math.min(...times);
}
function seek(){
  players().forEach((p,i)=>{p.currentTime=start(i)+position.value;});
}
function tick(){
  const [a,b]=players();
  if(!a||!b||!playing.value)return;
  position.value=Math.max(0,a.currentTime-start(0));
  if(position.value>=duration.value){pause();return;}
  if(Math.abs(b.currentTime-start(1)-position.value)>0.2)b.currentTime=start(1)+position.value;
}
async function play(){
  if(playing.value){pause();return;}
  if(players().length!==2 || !duration.value)return;
  error.value='';
  const token=++playback;
  if(position.value>=duration.value)position.value=0;
  seek();
  playing.value=true;
  try{await Promise.all(players().map(p=>p.play()));}
  catch{if(token===playback){pause();error.value='Playback is unavailable for this format.';}}
}
function switchAudio(){
  right.value=!right.value;
  players().forEach((p,i)=>{p.muted=i!==Number(right.value);});
}
function keep(){
  pairs.value=pairs.value.filter(p=>p!==selected.value);
  selected.value=pairs.value[0]??null;
}
</script>

<template>
  <section
    data-disk
    aria-label="Similar Media"
    class="flex min-h-0 flex-1 flex-col"
  >
    <header class="flex min-h-12 items-center gap-3 border-b border-line px-3">
      <button
        data-button
        class="min-w-0"
        title="Choose a folder in Disk Explorer"
        @click="disk.tool='Disk Explorer'"
      >
        <LucideIcon :icon="FolderSearch" /><span class="truncate">{{ disk.folder?.path??'Scan a folder' }}</span>
      </button>
      <span class="flex-1" />
      <select
        v-model="mode"
        :disabled="busy"
        aria-label="Media type"
        class="rounded-sm border border-line bg-bg p-1"
      >
        <option>Photos</option><option>Music</option><option>Videos</option>
      </select>
      <label class="flex shrink-0 items-center gap-2"><input
        v-model="loose"
        type="checkbox"
        :disabled="busy"
      >Broader matches</label>
      <label class="flex shrink-0 items-center gap-2"><input
        v-model="partial"
        type="checkbox"
        :disabled="busy"
      >{{ mode==='Photos'?'Centre crops':'Excerpts' }}</label>
      <button
        v-if="busy"
        data-button
        @click="cancel()"
      >
        Stop · {{ checked }}
      </button>
      <button
        v-else
        data-button
        :disabled="!disk.folder"
        @click="compare"
      >
        Compare
      </button>
    </header>
    <p
      v-if="error"
      class="px-4 py-2 text-danger"
    >
      {{ error }}
    </p>
    <div
      v-if="!report"
      class="m-auto max-w-160 p-5"
    >
      <h2 class="text-lg font-semibold">
        {{ busy?'Comparing '+mode.toLowerCase()+' locally…':'Find similar '+mode.toLowerCase() }}
      </h2>
      <p class="my-2 text-fg-muted">
        {{ mode==='Photos'?'Compare colour and layout in JPEG, PNG and WebP images. Optional centre crops cover 50% and 75% of the width and height.':'Compare '+(mode==='Music'?'audio spectra':'sampled video frames')+' across recordings of 5 seconds to 2 hours. Excerpts must match at least 10 seconds across the shorter recording.' }}
      </p>
      <p class="text-fg-muted">
        Choose a folder in Disk Explorer. Review up to 256 files and 100 pairs at a time. A match never selects a file for cleanup.
      </p>
    </div>
    <template v-else>
      <div class="flex items-center gap-3 border-b border-line px-4 py-2 text-sm text-fg-muted">
        <span>{{ report.checked }} checked · {{ pairs.length }} pairs left</span>
        <span v-if="report.limited">Pair limit reached · narrow the folder to compare more</span>
        <span v-if="report.omitted">{{ report.omitted }} files omitted · narrow the folder to see more</span>
        <details v-if="report.skipped.length">
          <summary>{{ report.skipped.length }} unreadable or changed</summary><div class="max-h-32 overflow-auto">
            <p
              v-for="path in report.skipped"
              :key="path"
              class="wrap-anywhere"
            >
              {{ path }}
            </p>
          </div>
        </details>
      </div>
      <div
        v-if="selected"
        class="flex min-h-0 flex-1"
      >
        <aside class="w-60 shrink-0 overflow-y-auto border-r border-line bg-surface">
          <button
            v-for="pair in pairs"
            :key="pair.left.id+'-'+pair.right.id"
            class="block w-full border-b border-line p-3 text-left hover:bg-elevated"
            :class="{'bg-elevated':selected===pair}"
            @click="selected=pair"
          >
            <strong class="text-accent">{{ pair.score }}% similarity</strong>
            <span class="block truncate">{{ pair.left.name }}</span>
            <span class="block truncate text-fg-muted">{{ pair.right.name }}</span>
          </button>
        </aside>
        <div class="flex min-w-0 flex-1 flex-col">
          <div class="flex items-center justify-between gap-3 border-b border-line px-4 py-2">
            <p>{{ selected.reason }}</p><button
              data-button
              title="Dismiss this pair without changing either file"
              @click="keep"
            >
              Keep both
            </button>
          </div>
          <div
            ref="holder"
            class="flex min-h-0 flex-1"
          >
            <div
              v-for="(item,i) in sides"
              :key="item.path+item.stamp+i"
              class="flex min-w-0 flex-1 flex-col border-r border-line p-3"
            >
              <strong
                class="truncate"
                :title="item.path"
              >{{ item.name }}</strong>
              <span
                class="truncate text-sm text-fg-muted"
                :title="item.path"
              >{{ item.path }}</span>
              <div
                v-if="urls[i]"
                class="relative my-3 min-h-0 flex-1 overflow-auto bg-surface"
                :class="{'flex items-center justify-center':mode!=='Photos'}"
              >
                <img
                  v-if="mode==='Photos'"
                  class="max-w-none object-contain"
                  :alt="item.name"
                  :src="urls[i]"
                  :style="{width:zoom*100+'%',height:zoom*100+'%'}"
                  @error="error='Image unavailable for this file.'"
                  @load="metadata($event,i)"
                >
                <video
                  v-else
                  :src="urls[i]"
                  preload="metadata"
                  class="size-full object-contain"
                  @loadedmetadata="metadata($event,i)"
                  @timeupdate="tick"
                  @ended="pause"
                  @error="error='Playback unavailable for this file.'"
                />
                <span
                  v-if="mode==='Music'"
                  class="absolute text-lg text-fg-muted"
                >{{ right===(i===1)?'Listening':'Muted' }}</span>
              </div>
              <p class="text-sm text-fg-muted">
                {{ formatSize(item.logical) }} · {{ details[i] }} {{ start(i)?' · starts at '+start(i)+' s':'' }}
              </p>
            </div>
          </div>
          <div class="flex h-12 shrink-0 items-center justify-center gap-3 border-t border-line px-4">
            <label
              v-if="mode==='Photos'"
              class="flex items-center gap-3"
            >Linked zoom <input
              v-model.number="zoom"
              type="range"
              min="1"
              max="4"
              step="0.1"
            >{{ Math.round(zoom*100) }}%</label>
            <template v-else>
              <button
                data-button
                :disabled="!duration"
                @click="play"
              >
                {{ playing?'Pause':'Play both' }}
              </button>
              <input
                :value="position"
                :disabled="!duration"
                type="range"
                aria-label="Shared playback position"
                class="flex-1"
                min="0"
                :max="duration"
                step="0.1"
                @input="position=($event.target as HTMLInputElement).valueAsNumber;seek()"
              >
              <span>{{ position.toFixed(1) }} s</span>
              <button
                data-button
                @click="switchAudio"
              >
                Listen to {{ right?'left':'right' }}
              </button>
            </template>
          </div>
        </div>
      </div>
      <p
        v-else
        class="m-auto text-fg-muted"
      >
        {{ report.pairs.length?'Review complete. Both files were kept.':'No matching pairs found in the checked files.' }}
      </p>
    </template>
  </section>
</template>
