<script setup vapor lang="ts">
import { computed, ref, shallowRef, watch } from 'vue';
import { RefreshCw, Search, LockKeyhole } from 'lucide';
import { commands, type AppInventory_Serialize as Inventory, type Installation_Serialize as App, type Tracking } from '@/api/bindings';
import { call } from '@/api/call';
import { useDisk } from '@/stores/disk';
import { useDialogs } from '@/stores/dialogs';
import LucideIcon from './LucideIcon.vue';

const disk=useDisk();
const dialogs=useDialogs();
const info=shallowRef<Inventory|null>(null);
const tracking=shallowRef<Tracking|null>(null);
const selected=shallowRef<App|null>(null);
const mode=ref('Applications');
const tabs=['Applications','Runtimes','Activity'];
const filter=ref('');
const language=ref('');
const sort=ref('Name');
const busy=ref(false);
const message=ref('');
const error=ref('');
const remaining=ref<string[]>([]);
const matches=computed(()=>{
  const query=filter.value.trim().toLowerCase();
  const rows=info.value?.apps.filter(a=>[a.id,a.source,a.name].some(k=>k.toLowerCase().includes(query)))??[];
  if(sort.value==='Last seen')rows.sort((a,b)=>(a.seen??'9999').localeCompare(b.seen??'9999','en',{ignorePunctuation:false}) || a.name.localeCompare(b.name));
  else if(sort.value==='Open request')rows.sort((a,b)=>(a.requested??'9999').localeCompare(b.requested??'9999'));
  return rows;
});
watch(matches, visible=>{
  if (selected.value && !visible.includes(selected.value)) selected.value=null;
},{flush:'sync'});
async function run(task:()=>Promise<void>){
  if(busy.value)return;
  busy.value=true;
  error.value='';
  message.value='';
  try{await task();}
  catch(e){error.value=e instanceof Error?e.message:String(e);}
  finally{busy.value=false;}
}
async function refresh(){
  const [apps,state]=await Promise.all([call(commands.diskApps()),call(commands.diskTracking('status'))]);
  info.value=apps;
  tracking.value=state;
  language.value=apps.languages??'';
  selected.value=apps.apps.find(a=>a.stamp===selected.value?.stamp)??null;
}
watch(()=>disk.tool,tool=>{if(tool==='Applications')void run(refresh);});
function remove(app:App){
  return run(async()=>{
    if(!matches.value.includes(app)||!app.package||!await dialogs.confirm({
      title:'Uninstall '+app.name+'?',
      description:app.source+'\n'+app.package+'\n\nThe package manager will remove this package and any launchers it provides. Your personal files and settings stay in place.',
      confirmLabel:'Uninstall',danger:true,
    }))return;
    if(!matches.value.includes(app))return;
    remaining.value=await call(commands.diskUninstall(app.stamp));
    selected.value=null;
    await refresh();
    message.value=app.name+' was uninstalled. Any remaining data is separate.';
  });
}
function configure(stamp:string,value:string|null){
  return run(async()=>{
    const clean=value===null;
    if(!await dialogs.confirm({
      title:clean?'Remove unused Flatpak components?':'Change Flatpak languages?',
      description:clean?'Flatpak will remove all components it identifies as unused in your user installation. Shared components required by installed apps stay in place. You may need to download removed components again.':
        'This applies to all user Flatpaks on their next update. '+(value?'Only these language packs will be requested — '+value:'Restore the system language selection.'),
      confirmLabel:clean?'Remove unused':'Save preference',danger:clean,
    }))return;
    await call(commands.diskFlatpak(stamp,value));
    await refresh();
    message.value=clean?'Flatpak finished checking unused components.':'Language preference saved.';
  });
}
function activity(action:string){
  return run(async()=>{
    if(action==='on'&&!tracking.value?.enabled && !await dialogs.confirm({
      title:'Track app activity on this desktop?',
      description:'A local helper will start now and at login. It reads Hyprland window events even when Phyle is closed and saves only the app ID and last date seen. Pause or turn it off at any time.',
      confirmLabel:'Enable tracking',
    }))return;
    if(action==='erase'&&!await dialogs.confirm({
      title:'Erase recorded activity?',
      description:'Tracking will stop. This removes last-seen dates saved by Phyle. Desktop open requests stay in the system history.',
      confirmLabel:'Erase dates',danger:true,
    }))return;
    tracking.value=await call(commands.diskTracking(action));
    await refresh();
  });
}
function inspect(path:string){
  disk.tool='Disk Explorer';
  void disk.scan(path);
}
</script>

<template>
  <section
    data-disk
    class="flex min-h-0 flex-1 flex-col"
    aria-label="Applications and runtimes"
  >
    <header class="flex min-h-12 items-center gap-2 border-b border-line px-3">
      <button
        v-for="tab in tabs"
        :key="tab"
        class="rounded-sm px-3 py-1 text-fg-muted hover:bg-elevated"
        :aria-pressed="mode===tab"
        :class="{'bg-elevated text-fg':mode===tab}"
        @click="mode=tab"
      >
        {{ tab }}
      </button>
      <span class="flex-1" />
      <span
        v-if="tracking"
        class="text-sm text-fg-muted"
      >Tracking {{ tracking.running?'active':tracking.paused?'paused':tracking.enabled?'unavailable':'off' }}</span>
      <button
        data-button
        :disabled="busy"
        @click="run(refresh)"
      >
        <LucideIcon :icon="RefreshCw" /> Refresh
      </button>
    </header>
    <p
      v-if="busy || error || message"
      class="border-b border-line px-4 py-2 wrap-anywhere"
      :class="{'text-danger':!!error}"
    >
      {{ busy?'Checking applications…':error || message }}
    </p>
    <div
      v-if="info && mode==='Applications'"
      class="flex min-h-0 flex-1"
    >
      <div class="flex min-w-0 flex-1 flex-col">
        <div class="flex items-center gap-2 border-b border-line px-4 py-2">
          <LucideIcon
            :icon="Search"
            class="text-fg-muted"
          />
          <input
            v-model="filter"
            type="search"
            placeholder="Search apps or sources"
            aria-label="Search apps or sources"
            class="min-w-0 flex-1 border-b border-line bg-bg p-1"
          >
          <label class="text-sm text-fg-muted">Sort by <select
            v-model="sort"
            class="rounded-sm border border-line bg-bg p-1"
          ><option>Name</option><option>Last seen</option><option>Open request</option></select></label>
        </div>
        <p class="px-4 pt-2 text-xs text-fg-muted">
          Only top-level desktop launchers are listed. Launchers in subfolders are omitted.
        </p>
        <div class="min-h-0 flex-1 overflow-y-auto">
          <button
            v-for="app in matches"
            :key="app.stamp"
            class="flex w-full items-center gap-3 border-b border-line px-4 py-3 text-left hover:bg-elevated"
            :class="{'bg-elevated':app.stamp===selected?.stamp}"
            @click="selected=app"
          >
            <span class="min-w-0 flex-1"><strong class="block truncate">{{ app.name }}</strong><span class="block truncate text-sm text-fg-muted">{{ app.source }}</span></span>
            <LucideIcon
              v-if="!app.package"
              :icon="LockKeyhole"
              class="text-fg-faint"
            />
            <span class="text-right text-sm text-fg-muted">{{ sort==='Open request'?'Open request':'Last seen' }}<span class="block text-fg">{{ (sort==='Open request'?app.requested:app.seen)??'Unknown' }}</span></span>
          </button>
          <p
            v-if="!matches.length"
            class="p-4 text-fg-muted"
          >
            No matching applications
          </p>
        </div>
      </div>
      <aside class="w-80 shrink-0 overflow-y-auto border-l border-line bg-surface p-4 wrap-anywhere">
        <template v-if="selected">
          <h2 class="text-lg font-semibold">
            {{ selected.name }}
          </h2>
          <p class="text-sm text-fg-muted">
            {{ selected.id }}
          </p>
          <p class="mt-4 font-semibold">
            {{ selected.source }}
          </p>
          <p class="mt-1 text-sm text-fg-muted">
            {{ selected.path }}
          </p>
          <p class="mt-4">
            Last seen · {{ selected.seen??'Unknown' }}
          </p>
          <p>Open request · {{ selected.requested??'Unknown' }}</p>
          <p class="mt-2 text-sm text-fg-muted">
            {{ selected.shared?'Several installations share this ID. Activity cannot be attributed to one of them.':'Dates are in UTC. Desktop open requests do not prove the app ran.' }}
          </p>
          <button
            v-if="selected.package"
            data-button
            class="mt-4"
            :disabled="busy"
            @click="remove(selected)"
          >
            Uninstall…
          </button>
          <p
            v-else
            class="mt-4 text-sm text-fg-muted"
          >
            {{ selected.source.startsWith('Nix')?'Check environment.systemPackages or home.packages in the owning configuration.':'Manage this installation at its source.' }}
          </p>
        </template>
        <p
          v-else
          class="text-fg-muted"
        >
          Select an installation to review its source, activity and remaining data.
        </p>
        <template v-if="(selected?.data??remaining).length">
          <h3 class="mt-5 font-semibold">
            Related folders
          </h3>
          <p class="mb-2 text-sm text-fg-muted">
            These may contain documents or settings shared by another installation. Scan each folder separately.
          </p>
          <button
            v-for="path in selected?.data??remaining"
            :key="path"
            class="block py-1 text-left text-accent hover:underline"
            :disabled="disk.scanning"
            @click="inspect(path)"
          >
            {{ path }}
          </button>
        </template>
      </aside>
    </div>
    <div
      v-else-if="info && mode==='Runtimes'"
      class="flex-1 overflow-y-auto p-5"
    >
      <template v-if="info.flatpak">
        <h2 class="text-lg font-semibold">
          Flatpak · user installation
        </h2>
        <p class="mt-2 text-fg-muted">
          Choose languages for future updates across all user apps. Leave blank for the system default.
        </p>
        <div class="my-3 flex gap-2">
          <input
            v-model="language"
            placeholder="en;de"
            aria-label="Flatpak languages"
            class="rounded-sm border border-line bg-bg px-2"
          >
          <button
            data-button
            :disabled="busy||language===(info.languages??'')"
            @click="configure(info.flatpak,language)"
          >
            Save languages…
          </button>
        </div>
        <h3 class="mt-6 font-semibold">
          Installed components · {{ info.runtimes.length }}
        </h3>
        <p class="my-2 text-fg-muted">
          This includes shared runtimes. Flatpak checks which components are unused when cleanup runs.
        </p>
        <button
          data-button
          :disabled="busy||!info.runtimes.length"
          @click="configure(info.flatpak,null)"
        >
          Remove unused…
        </button>
        <p
          v-for="runtime in info.runtimes"
          :key="runtime"
          class="border-b border-line py-2"
        >
          {{ runtime }}
        </p>
      </template>
      <p v-else>
        Flatpak is unavailable.
      </p>
    </div>
    <div
      v-else-if="tracking && mode==='Activity'"
      class="max-w-160 overflow-y-auto p-5"
    >
      <h2 class="text-lg font-semibold">
        Desktop activity
      </h2>
      <p class="my-3">
        The optional local helper records the last date a recognized app opened or received focus on Hyprland. It runs while Phyle is closed. Login startup depends on your session supporting XDG autostart.
      </p>
      <p class="my-3 text-fg-muted">
        Phyle stores only app IDs and UTC dates. Missing events, ambiguous IDs and time spent paused leave gaps. Open requests come from the desktop’s recent-file history.
      </p>
      <p
        v-if="!tracking.supported || !tracking.installed"
        class="my-3 text-accent"
      >
        {{ !tracking.supported?'Hyprland window events are unavailable.':'This launcher does not have the optional helper installed.' }}
      </p>
      <div class="flex items-center gap-2">
        <button
          v-if="!tracking.running"
          data-button
          :disabled="busy||!tracking.supported||!tracking.installed"
          @click="activity('on')"
        >
          {{ tracking.enabled?'Resume':'Enable tracking…' }}
        </button>
        <button
          v-else
          data-button
          :disabled="busy"
          @click="activity('pause')"
        >
          Pause
        </button>
        <button
          v-if="tracking.enabled"
          data-button
          :disabled="busy"
          @click="activity('off')"
        >
          Turn off
        </button>
        <button
          data-button
          :disabled="busy||!tracking.records"
          @click="activity('erase')"
        >
          Erase {{ tracking.records }} saved dates…
        </button>
      </div>
    </div>
  </section>
</template>
