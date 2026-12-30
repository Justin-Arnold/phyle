<script setup vapor lang="ts">
import { computed, ref, shallowRef, watch } from 'vue';
import { FolderSearch, RefreshCw } from 'lucide';
import type { JunkFinding_Serialize as Finding } from '@/api/bindings';
import { useDisk } from '@/stores/disk';
import { useCollection } from '@/stores/collection';
import { formatSize } from '@/model/format';
import LucideIcon from './LucideIcon.vue';

const disk=useDisk();
const list=useCollection();
const findings=shallowRef<Finding[]>([]);
const category=ref('');
const pending=ref(false);
const error=ref('');
const limit=ref(100);
const categories=computed(()=>[...new Set(findings.value.map(r=>r.category))]);
watch(category,()=>{limit.value=100;});
const shown=computed(()=>findings.value.filter(r=>!category.value||r.category===category.value));
const size=computed(()=>shown.value.reduce((sum,r)=>sum+r.item.disk,0));
let version=0;
async function read(folder:number){
  if(!disk.folder)return;
  const mine=++version;
  findings.value=[];
  category.value='';
  limit.value=100;
  pending.value=true;
  error.value='';
  try {
    // Aggregate the snapshot before publishing filters and byte totals.
    const rows:Finding[]=[];
    while(mine===version) {
      const page=await disk.junkPage(folder,rows.length);
      if (mine!==version) return;
      rows.push(...page.findings);
      if(rows.length>=page.total || !page.findings.length) break;
    }
    findings.value=rows;
  } catch(e){if(mine===version)error.value=e instanceof Error?e.message:String(e);}
  finally{if(mine===version)pending.value=false;}
}
watch(()=>disk.tool==='Junk Finder'?disk.folder:null,folder=>{
  version++;
  pending.value=false;
  if(folder)void read(folder.id);
},{immediate:true});
</script>

<template>
  <section
    data-disk
    class="flex min-h-0 flex-1 flex-col"
    aria-label="Junk Finder"
  >
    <header class="flex min-h-12 items-center gap-2 border-b border-line px-3">
      <button
        data-button
        @click="disk.tool='Disk Explorer'"
      >
        <LucideIcon :icon="FolderSearch" /> Choose location
      </button>
      <span
        class="min-w-0 flex-1 truncate"
        :title="disk.folder?.path"
      >{{ disk.folder?.path }}</span>
      <button
        v-if="disk.folder"
        data-button
        :disabled="pending||disk.scanning"
        @click="disk.scan(disk.folder.path)"
      >
        <LucideIcon :icon="RefreshCw" /> Rescan
      </button>
    </header>
    <div
      v-if="!disk.folder || error"
      class="mx-auto mt-16 flex max-w-96 flex-col items-center gap-3 text-center"
    >
      <LucideIcon
        :icon="FolderSearch"
        size="lg"
        class="text-accent"
      />
      <strong>{{ error || (disk.scanning ? 'Scanning…' : 'Start with a Disk Explorer scan') }}</strong>
      <p class="text-fg-muted">
        Use the current scan to review caches, project outputs, older downloads and possible leftovers. Nothing is selected automatically.
      </p>
    </div>
    <div
      v-else
      class="flex min-h-0 flex-1"
    >
      <aside class="w-60 shrink-0 overflow-y-auto border-r border-line bg-surface p-3">
        <h2 class="mb-3 font-semibold">
          Categories
        </h2>
        <button
          v-for="c in ['',...categories]"
          :key="c"
          class="flex w-full justify-between gap-2 rounded-sm px-2 py-2 text-left hover:bg-elevated"
          :class="{'text-accent':category===c}"
          :aria-pressed="category===c"
          @click="category=c"
        >
          <span>{{ c || 'All findings' }}</span><span class="text-sm text-fg-muted">{{ c ? findings.filter(r=>r.category===c).length : findings.length }}</span>
        </button>
        <p class="mt-4 border-t border-line pt-3 text-sm text-fg-muted">
          Review each item. Managed data and uncertain matches stay out of the cleanup list.
        </p>
      </aside>
      <div class="flex min-w-0 flex-1 flex-col">
        <div class="flex items-center gap-3 border-b border-line bg-surface px-4 py-2">
          <strong>{{ category || 'All findings' }}</strong>
          <span
            v-if="disk.folder.skipped"
            class="text-warning"
          >Partial scan</span>
          <span class="flex-1" />
          <span>{{ formatSize(size) }} on disk</span>
        </div>
        <div class="min-h-0 flex-1 overflow-y-auto px-4">
          <p
            v-if="pending"
            class="py-6 text-fg-muted"
          >
            Checking known locations…
          </p>
          <p
            v-else-if="!findings.length"
            class="py-6 text-fg-muted"
          >
            No recognized cleanup candidates in this scan.
          </p>
          <article
            v-for="r in shown.slice(0,limit)"
            :key="r.item.path"
            class="flex items-center gap-4 border-b border-line py-3"
          >
            <div class="min-w-0 flex-1">
              <span class="text-xs text-accent">{{ r.category }} · {{ r.owner }}</span>
              <h3 class="my-1 font-semibold wrap-anywhere">
                {{ r.item.path }}
              </h3>
              <p class="text-sm text-fg-muted">
                {{ r.reason }} {{ r.impact }}
              </p>
            </div>
            <span>{{ formatSize(r.item.disk) }}</span>
            <button
              v-if="r.collect"
              data-button
              :disabled="list.busy || list.items.some(item=>item.path===r.item.path)"
              @click="list.add(r.item)"
            >
              {{ list.items.some(item=>item.path===r.item.path) ? 'Collected' : 'Collect' }}
            </button>
            <span
              v-else
              class="text-sm text-fg-muted"
            >Review only</span>
          </article>
          <button
            v-if="shown.length>limit"
            data-button
            class="my-3"
            :disabled="pending"
            @click="limit+=100"
          >
            Show more · {{ limit }} of {{ shown.length }}
          </button>
        </div>
      </div>
    </div>
  </section>
</template>
