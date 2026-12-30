<script setup vapor lang="ts">
import { computed, ref, shallowRef, watch } from 'vue';
import { Files, FolderPlus, LockKeyhole, X } from 'lucide';
import { commands, type DuplicateReport_Serialize as Report, type DuplicateGroup_Serialize as Group } from '@/api/bindings';
import { call } from '@/api/call';
import { suggestions, retention, type Rule } from '@/model/duplicates';
import { formatSize } from '@/model/format';
import { useCollection } from '@/stores/collection';
import { useDisk } from '@/stores/disk';
import { useNotices } from '@/stores/notices';
import LucideIcon from './LucideIcon.vue';

const disk=useDisk();
const list=useCollection();
const notices=useNotices();
const folders=ref<string[]>([]);
const result=shallowRef<Report|null>(null);
const mode=ref<'files'|'folders'|'overlap'>('files');
const rule=ref<Rule>('oldest');
const preferred=ref('');
const separate=ref(false);
const chosen=ref(new Set<string>());
const busy=ref(false);
const count=ref(0);
let id='';
const groups=computed(()=>result.value?.groups.filter(g=>g.copies[0]?.item.folder===(mode.value==='folders')) ?? []);
const planned=computed(()=>groups.value.map(g=>retention(g.copies,chosen.value)));
const valid=computed(()=>planned.value.every(p=>p!==null));
const pairs=computed(()=>planned.value.flatMap(p=>p??[]));
const rules: {value:Rule;label:string}[]=[{value:'oldest',label:'Keep oldest'},{value:'newest',label:'Keep newest'},{value:'shortest',label:'Keep shortest name'}];
const modes=['files','folders','overlap'] as const;
const roots=computed(()=>[...folders.value,...list.references]);
watch(()=>list.removed, () => {
  if (result.value) reset();
});
watch(roots, paths=>{disk.comparisonRoots = paths;},{immediate:true});
function reset(){
  chosen.value.clear();
  result.value=null;
}
async function add(library:boolean, current=false) {
  try {
    const raw=current?disk.folder?.path:await call(commands.diskChoose(false));
    if(!raw) return;
    const {path}=await call(commands.diskDestination(raw));
    if(roots.value.includes(path))return;
    if(library)list.references.push(path);
    else folders.value.push(path);
    reset();
  } catch(e) {notices.failed('Could not add folder',e);}
}
function remove(path:string){
  folders.value=folders.value.filter(p=>p!==path);
  list.references=list.references.filter(p=>p!==path);
  if(preferred.value===path) preferred.value='';
  reset();
}
async function search(){
  reset();
  id='compare-'+Date.now();
  busy.value=true;
  count.value=0;
  const timer=setInterval(()=>{void call(commands.diskCompareProgress(id,false)).then(n=>{count.value=n;}).catch(()=>{});},400);
  try { result.value=await call(commands.diskCompare(id,folders.value,list.references)); }
  catch(e){notices.failed('Could not compare folders',e);}
  finally{clearInterval(timer);busy.value=false;}
}
async function more(){
  const old=result.value;
  if(!old || busy.value) return;
  busy.value=true;
  try{
    const page=await call(commands.diskMatches(id,old.groups.length));
    result.value={...old,groups:old.groups.concat(page.groups)};
  }catch(e){notices.failed('Could not load matches',e);}
  finally{busy.value=false;}
}
function plan(group:Group) {
  return suggestions(group.copies,rule.value,preferred.value,separate.value);
}
function suggest(){
  const next=new Set<string>();
  for(const g of groups.value){
    const {keep}=plan(g);
    for(const {item} of g.copies)if(!keep.has(item.path))next.add(item.path);
  }
  chosen.value=next;
}
function explain(g:Group,path:string){
  const {keep,ordered}=plan(g);
  if(!keep.has(path))return '';
  if(ordered[0]?.item.path!==path)return 'Keep on this drive';
  if(preferred.value && path.startsWith(preferred.value+'/'))return 'Preferred folder';
  return rules.find(r=>r.value===rule.value)?.label;
}
</script>

<template>
  <section
    data-disk
    class="flex min-h-0 flex-1 flex-col"
    aria-label="Duplicate Finder"
  >
    <header class="flex min-h-12 items-center gap-2 border-b border-line px-3">
      <button
        data-button
        :disabled="busy"
        @click="add(false)"
      >
        <LucideIcon :icon="FolderPlus" /> Search folder…
      </button>
      <button
        v-if="disk.folder"
        data-button
        :disabled="busy"
        @click="add(false,true)"
      >
        Use current folder
      </button>
      <button
        data-button
        :disabled="busy"
        @click="add(true)"
      >
        <LucideIcon :icon="LockKeyhole" /> Protected library…
      </button>
      <span class="flex-1" />
      <template v-if="busy">
        <span class="text-fg-muted">{{ count.toLocaleString() }} entries</span>
        <button
          data-button
          @click="commands.diskCompareProgress(id,true)"
        >
          Stop
        </button>
      </template>
      <button
        v-else
        data-button
        data-primary
        :disabled="!folders.length"
        @click="search"
      >
        Find duplicates
      </button>
    </header>
    <div class="flex min-h-0 flex-1">
      <aside class="w-60 shrink-0 overflow-y-auto border-r border-line bg-surface p-3">
        <h2 class="pb-2 font-semibold">
          Locations
        </h2>
        <p
          v-if="!folders.length"
          class="text-sm text-fg-muted"
        >
          Add a folder or drive to search. Add a library to compare against copies you want to keep.
        </p>
        <div
          v-for="path in roots"
          :key="path"
          class="mb-2 flex items-center gap-1 border-b border-line pb-2"
        >
          <div class="min-w-0 flex-1">
            <span class="text-xs text-fg-muted">{{ list.references.includes(path)?'Protected library':'Search' }}</span>
            <p class="wrap-anywhere">
              {{ path }}
            </p>
          </div>
          <button
            data-tool
            :aria-label="'Remove '+path"
            :disabled="busy"
            @click="remove(path)"
          >
            <LucideIcon :icon="X" />
          </button>
        </div>
        <template v-if="mode!=='overlap'">
          <h2 class="mt-5 mb-3 font-semibold">
            Copies to keep
          </h2>
          <select
            v-model="rule"
            class="mb-2 w-full rounded-sm border border-line bg-bg p-2"
            aria-label="Keep rule"
            @change="chosen.clear()"
          >
            <option
              v-for="r in rules"
              :key="r.value"
              :value="r.value"
            >
              {{ r.label }}
            </option>
          </select>
          <select
            v-model="preferred"
            aria-label="Preferred location"
            class="mb-3 w-full rounded-sm border border-line bg-bg p-2"
            @change="chosen.clear()"
          >
            <option value="">
              No preferred folder
            </option>
            <option
              v-for="p in folders"
              :key="p"
              :value="p"
            >
              {{ p }}
            </option>
          </select>
          <label class="flex items-center gap-2 text-sm"><input
            v-model="separate"
            type="checkbox"
            @change="chosen.clear()"
          > Keep one on each drive</label>
          <button
            data-button
            class="mt-3 w-full"
            :disabled="!groups.length"
            @click="suggest"
          >
            Suggest selections
          </button>
          <p class="mt-3 text-sm text-fg-muted">
            Check copies for cleanup. The remaining copies will be verified again before removal.
          </p>
        </template>
      </aside>
      <div class="flex min-w-0 flex-1 flex-col">
        <nav
          data-heading
          class="flex items-center gap-2 px-3"
        >
          <button
            v-for="name in modes"
            :key="name"
            :aria-pressed="mode===name"
            @click="mode=name; chosen.clear()"
          >
            {{ name==='files'?'Exact files':name==='folders'?'Identical folders':'Overlapping folders' }}
          </button>
        </nav>
        <div class="min-h-0 flex-1 overflow-y-auto px-4">
          <div
            v-if="!result"
            class="mx-auto mt-16 flex max-w-96 flex-col items-center gap-3 text-center"
          >
            <LucideIcon
              :icon="Files"
              size="lg"
              class="text-accent"
            />
            <strong>{{ busy?'Comparing file contents…':'Find copies across folders' }}</strong>
            <span class="text-fg-muted">Match renamed files by contents, compare whole folder trees or inspect what differs between locations.</span>
          </div>
          <template v-else>
            <details
              v-if="result.skipped.length"
              class="my-3 text-warning"
            >
              <summary>Incomplete comparison · {{ result.skipped.length }} skipped paths</summary>
              <p
                v-for="path in result.skipped"
                :key="path"
                class="wrap-anywhere"
              >
                {{ path }}
              </p>
            </details>
            <template v-if="mode==='overlap'">
              <p
                v-if="!result.overlaps.length"
                class="py-5 text-fg-muted"
              >
                Add another folder and search again to compare locations.
              </p>
              <div
                v-for="pair in result.overlaps"
                :key="pair.left+'|'+pair.right"
                class="border-b border-line py-4"
              >
                <strong class="wrap-anywhere">{{ pair.left }} ↔ {{ pair.right }}</strong>
                <p class="mb-2 text-sm text-fg-muted">
                  {{ pair.common.length }} shared · {{ pair.unique.length }} unmatched {{ pair.incomplete?'· Incomplete':'' }}
                </p>
                <details>
                  <summary>Matching contents</summary>
                  <div
                    v-for="[a,b] in pair.common"
                    :key="a"
                    class="grid grid-cols-2 gap-4 py-1 text-sm wrap-anywhere"
                  >
                    <span>{{ a }}</span><span>{{ b }}</span>
                  </div>
                </details>
                <details>
                  <summary>Unmatched files</summary><p
                    v-for="path in pair.unique"
                    :key="path"
                    class="py-1 text-sm wrap-anywhere"
                  >
                    {{ path }}
                  </p>
                </details>
              </div>
            </template>
            <template v-else>
              <p
                v-if="!groups.length"
                class="py-5 text-fg-muted"
              >
                No matches in the loaded groups.
              </p>
              <section
                v-for="g in groups"
                :key="g.copies[0]?.item.path"
                class="pt-4"
              >
                <h3 class="flex items-center gap-2 py-2 font-semibold">
                  {{ g.copies.length }} copies · {{ formatSize(g.copies[0]!.item.logical) }}
                  <span
                    v-if="list.references.length"
                    class="text-sm font-normal text-accent"
                  >{{ g.copies.some(c=>c.library)?'Verified in library':result.skipped.length?'Library unverified':'Search folders only' }}</span>
                </h3>
                <label
                  v-for="copy in g.copies"
                  :key="copy.item.path"
                  class="flex items-center gap-2 border-t border-line py-2 hover:bg-surface"
                >
                  <input
                    v-model="chosen"
                    type="checkbox"
                    :disabled="copy.item.protected"
                    :value="copy.item.path"
                    :aria-label="copy.item.path"
                  >
                  <span class="min-w-0 flex-1 wrap-anywhere">{{ copy.item.path }}</span>
                  <span class="text-sm text-accent">{{ copy.library?'Protected library':copy.item.shared?'Shared inode':copy.item.protected?'Protected':chosen.has(copy.item.path)?'Selected':explain(g,copy.item.path) }}</span>
                  <span class="text-sm text-fg-muted">{{ new Date(copy.modified*1000).toLocaleDateString() }}</span>
                </label>
              </section>
              <button
                v-if="result.groups.length<result.total"
                data-button
                class="my-3"
                :disabled="busy"
                @click="more"
              >
                More results · {{ result.groups.length }} of {{ result.total }}
              </button>
            </template>
          </template>
        </div>
      </div>
    </div>
    <footer class="flex min-h-12 items-center gap-2 border-t border-line bg-surface px-3">
      <span class="flex-1 text-fg-muted">{{ !valid?'Keep at least one independent copy per group.':mode==='overlap'?'Overlaps are for comparison only.':pairs.length+' selected for review' }}</span>
      <button
        v-if="mode!=='overlap'"
        data-button
        data-primary
        :disabled="list.busy || !valid || !pairs.length"
        @click="list.collectDuplicates(pairs)"
      >
        Add to cleanup list
      </button>
    </footer>
  </section>
</template>
