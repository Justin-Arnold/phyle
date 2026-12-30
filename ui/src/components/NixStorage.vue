<script setup vapor lang="ts">
import { computed, ref, shallowRef, watch } from 'vue';
import { RefreshCw, LockKeyhole } from 'lucide';
import { commands, type NixInfo, type NixRoot, type NixClosure, type NixGarbage } from '@/api/bindings';
import { call } from '@/api/call';
import { formatSize } from '@/model/format';
import { useDisk } from '@/stores/disk';
import { useDialogs } from '@/stores/dialogs';
import LucideIcon from './LucideIcon.vue';

const disk=useDisk();
const dialogs=useDialogs();
const info=shallowRef<NixInfo|null>(null);
const selected=shallowRef<NixRoot|null>(null);
const closure=shallowRef<NixClosure|null>(null);
const garbage=shallowRef<NixGarbage|null>(null);
const pending=ref('');
const error=ref('');
const status=ref('');
const preserve=ref(2);
const items=computed(()=>info.value?.roots??[]);
function protectedReason(root:NixRoot){
  if(root.reason)return root.reason;
  const newer=items.value.filter(r=>r.owner===root.owner && (r.generation??0)>(root.generation??0));
  return newer.length<Math.max(2,preserve.value)?'Retention rule':'';
}
async function run(label:string, task:()=>Promise<void>){
  if(pending.value)return;
  pending.value=label;
  status.value='';
  error.value='';
  try{await task();}
  catch(e){error.value=e instanceof Error?e.message:String(e);}
  finally{pending.value='';}
}
async function refresh(){
  selected.value=null;
  garbage.value=null;
  closure.value=null;
  info.value=await call(commands.diskNixRoots());
}
watch(()=>disk.tool,tool=>{
  if(tool==='Nix'){
    info.value=null;
    void run('Reading profiles…',refresh);
  }
});
function inspect(root:NixRoot){
  return run('Checking dependencies…',async()=>{
    selected.value=root;
    closure.value=null;
    garbage.value=null;
    closure.value=await call(commands.diskNixClosure(root.path,root.stamp));
  });
}
function remove(root:NixRoot){
  return run('Checking generation…',async()=>{
    if(protectedReason(root))return;
    if(!await dialogs.confirm({
      title:'Remove '+root.owner+' generation '+root.generation+'?',
      description:root.path+'\n\nThis removes one rollback choice from this profile. Store files remain until garbage collection.',
      confirmLabel:'Remove generation',danger:true,
    }))return;
    if(protectedReason(root))return;
    await call(commands.diskNixRemove(root.path,root.stamp));
    await refresh();
    status.value='Generation removed. No garbage collection ran.';
  });
}
function preview(){
  return run('Asking Nix which paths are unused…',async()=>{
    garbage.value=null;
    selected.value=null;
    closure.value=null;
    garbage.value=await call(commands.diskNixGarbage(null));
  });
}
function collect(plan:NixGarbage){
  return run('Reviewing shared store…',async()=>{
    if(!plan.count||!await dialogs.confirm({
      title:'Collect unused paths in the shared Nix store?',
      description:'Nix identified '+plan.count.toLocaleString()+' unused paths across the whole machine. All users share this store. Unreferenced builds may have to be downloaded or built again. Collection cannot be undone.',
      danger:true,confirmLabel:'Collect unused paths',
    }))return;
    pending.value='Collecting unused store paths…';
    garbage.value=null;
    const result=await call(commands.diskNixGarbage(plan.stamp));
    await refresh();
    status.value=result.result || 'Nix finished collection.';
  });
}
</script>

<template>
  <section
    data-disk
    class="flex min-h-0 flex-1 flex-col"
    aria-label="Nix storage"
  >
    <header class="flex min-h-12 items-center gap-3 border-b border-line px-3">
      <button
        data-button
        :disabled="!!pending"
        @click="run('Reading profiles…',refresh)"
      >
        <LucideIcon :icon="RefreshCw" /> Refresh
      </button>
      <span
        v-if="info"
        class="flex-1 text-sm text-fg-muted"
      >{{ info.system?'NixOS':'Nix' }} · {{ info.standalone?'Standalone Home Manager profile':'No separate Home Manager profile detected' }}</span>
      <button
        v-if="info"
        data-button
        :disabled="!!pending"
        @click="preview"
      >
        Preview garbage collection…
      </button>
    </header>
    <p
      v-if="error || pending || status"
      class="border-b border-line px-4 py-2 wrap-anywhere"
      :class="{'text-danger':!!error}"
    >
      {{ error || pending || status }}
    </p>
    <div
      v-if="info"
      class="flex min-h-0 flex-1"
    >
      <aside class="flex w-80 shrink-0 flex-col border-r border-line bg-surface">
        <label class="flex items-center gap-2 border-b border-line px-3 py-2 text-sm">Keep newest
          <input
            v-model.number="preserve"
            type="number"
            min="2"
            max="999"
            class="w-16 rounded-sm border border-line bg-bg p-1"
          > generations
        </label>
        <div class="min-h-0 flex-1 overflow-y-auto">
          <button
            v-for="r in items"
            :key="r.path"
            class="block w-full border-b border-line px-3 py-3 text-left hover:bg-elevated"
            :class="{'bg-elevated':r.path===selected?.path}"
            :title="r.path"
            :disabled="!!pending"
            @click="inspect(r)"
          >
            <span class="flex items-center justify-between gap-2"><strong>{{ r.owner }} {{ r.generation??'' }}</strong><LucideIcon
              v-if="protectedReason(r)"
              :icon="LockKeyhole"
              class="text-fg-faint"
            /></span>
            <span class="block truncate text-sm text-fg-muted">{{ protectedReason(r)||'Older generation' }}</span>
            <span class="block truncate text-xs text-fg-muted">{{ r.path }}</span>
          </button>
        </div>
      </aside>
      <div class="min-w-0 flex-1 overflow-y-auto p-4">
        <template v-if="garbage">
          <h2 class="text-lg font-semibold">
            {{ garbage.count.toLocaleString() }} unused store paths
          </h2>
          <p class="my-2 text-fg-muted">
            Store-wide preview. Nix may clear stale root registrations when checking unused paths. Up to 100 paths are shown.
          </p>
          <button
            data-button
            :disabled="!!pending || !garbage.count"
            @click="collect(garbage)"
          >
            Collect unused paths…
          </button>
          <p
            v-for="path in garbage.sample"
            :key="path"
            class="mt-2 text-sm wrap-anywhere"
          >
            {{ path }}
          </p>
        </template>
        <template v-else-if="selected">
          <p class="font-semibold wrap-anywhere">
            {{ selected.path }}
          </p>
          <p class="my-2 text-sm wrap-anywhere text-fg-muted">
            {{ selected.store }}
          </p>
          <p
            v-if="protectedReason(selected)"
            class="my-2 text-accent"
          >
            {{ protectedReason(selected) }}
          </p>
          <button
            v-else
            data-button
            :disabled="!!pending"
            @click="remove(selected)"
          >
            Remove generation…
          </button>
          <template v-if="closure">
            <h2 class="mt-5 mb-2 font-semibold">
              {{ formatSize(closure.bytes) }} · {{ closure.total.toLocaleString() }} store paths
            </h2>
            <p class="mb-4 text-sm text-fg-muted">
              Nix archive sizes include shared dependencies. Removing one reference may free no space. The largest 200 entries are shown.
            </p>
            <div
              v-for="dep in closure.dependencies"
              :key="dep.path"
              :title="dep.path"
              class="flex items-center gap-3 border-b border-line py-2"
            >
              <span class="min-w-0 flex-1 truncate">{{ dep.path.replace(/^\/nix\/store\/[^-]+-/,'') }}</span>
              <span
                v-if="dep.parents>1"
                class="text-sm text-fg-muted"
              >{{ dep.parents }} dependents</span>
              <span>{{ formatSize(dep.bytes) }}</span>
            </div>
          </template>
        </template>
        <div
          v-else
          class="mx-auto mt-12 max-w-96 text-center"
        >
          <h2 class="mb-2 text-lg font-semibold">
            Inspect a profile or project link
          </h2>
          <p class="text-fg-muted">
            Select a root to see which packages it keeps. System generations are protected. Removing a user generation and collecting garbage are separate actions.
          </p>
        </div>
      </div>
    </div>
  </section>
</template>
