<script setup vapor lang="ts">
import { computed, ref, shallowRef, watch, nextTick } from 'vue';
import { Folder, File, FolderOpen, FolderTree, ChevronDown, ChevronRight, House, RotateCw, HardDrive, Link2, ListOrdered, PanelsTopLeft, Eye, ArrowUp, LockKeyhole, X, Search, ArrowRight } from 'lucide';
import { commands, type DiskRow_Serialize as Row } from '@/api/bindings';
import { call } from '@/api/call';
import type { Entry } from '@/model/entry';
import { formatSize } from '@/model/format';
import { treemap } from '@/model/treemap';
import { useDisk } from '@/stores/disk';
import { displayPath } from '@/stores/cleanupReview';
import { useCollection } from '@/stores/collection';
import { useDrives } from '@/stores/drives';
import { useNotices } from '@/stores/notices';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import LucideIcon from './LucideIcon.vue';
import MediaPreview from './preview/MediaPreview.vue';

const disk = useDisk();
const list = useCollection();
const drives = useDrives();
const workspace = useWorkspace();
const path = ref('');
const picking = ref(true);
const preview = shallowRef<Entry | null>(null);
const modal = shallowRef<HTMLDialogElement>();
const crumbs = shallowRef<HTMLElement>();
watch(()=>disk.scanning, busy=>{ if (busy) picking.value=false; });
watch(()=>disk.trail, async()=>{
  await nextTick();
  if (crumbs.value) crumbs.value.scrollLeft=crumbs.value.scrollWidth;
});
watch(()=>disk.visible && disk.tool==='Disk Explorer' && !list.open, visible=>{
  if (!visible) preview.value=null;
});
watch(preview, async entry=>{
  if (!entry) return;
  await nextTick();
  modal.value?.showModal();
});
function pagePreview(event:KeyboardEvent) {
  if (event.key!=='PageDown' && event.key!=='PageUp') return;
  const scroller=Array.from(modal.value?.querySelectorAll<HTMLElement>('*')??[])
    .find(el=>el.scrollHeight>el.clientHeight && /auto|scroll/.test(getComputedStyle(el).overflowY));
  if (scroller) {
    event.preventDefault();
    scroller.scrollBy(0,scroller.clientHeight*(event.key==='PageDown'?0.9:-0.9));
  }
}
const locations = computed(() => {
  const list = new Map([['~', 'Home'], ['/', 'File system']]);
  const pane = usePane(workspace.activePane).location;
  if (pane.startsWith('/') && pane !== '/') list.set(pane, 'Active folder');
  for (const d of drives.drives) {
    if (d.isMounted && d.path.startsWith('/')) list.set(d.path,d.name);
  }
  return [...list.entries()];
});
async function choose() {
  try {
    const folder = await call(commands.diskChoose(false));
    if (folder) start(folder);
  } catch (e) {useNotices().show(String(e));}
}
function start(value: string) {
  if (!value) return;
  path.value = value;
  picking.value = false;
  void disk.scan(value);
}
watch(() => disk.root, value => {path.value = value;});
function previewFile(row: Row) {
  select(row);
  if (row.folder || row.link || row.skipped) return;
  preview.value = {path: row.path, name: row.name, size: row.logical, kind: 'file', modifiedAt: null,
    isHidden:row.hidden, isSymlink:false, isReadonly:true, tagColor:null};
}
const colors = ['#aa96ea','#75afd9','#69bdae','#e5b164','#db879b','#8ba4eb','#a6bf78','#c895da'];
const color = (i: number) => colors[i % colors.length]!;
const portion = (row:Row) => disk.bytes(row) / Math.max(1,disk.bytes(disk.folder ?? row));
const tiles = computed(() => treemap(disk.children.map(disk.bytes),disk.children.reduce((n,r)=>n+disk.bytes(r),0)).map(tile => ({
  ...tile, item:disk.children[tile.index],
  style:{left:tile.left+'%',top:tile.top+'%',width:tile.width+'%',height:tile.height+'%','--tile':tile.index < 0 ? '#a3abbc' : color(tile.index)},
})));
const showingOther = ref(false);
const otherRows = computed(()=>{
  const shown = new Set(tiles.value.map(t=>t.item?.id));
  return disk.children.filter(r=>!shown.has(r.id) && disk.bytes(r)>0);
});
const compactMap = computed(()=>tiles.value.some(t=>t.index<0 && t.width*t.height>5000));
watch([()=>disk.folder,()=>disk.ranked],()=>{showingOther.value=false;});
type Line = {item:Row; depth:number; tone:string; more:boolean};
const lines = computed(() => {
  const out: Line[]=[];
  function walk(parent:Row,depth:number,tone:string){
    const rows=disk.branches.get(parent.id) ?? [];
    rows.forEach((item,i)=>{
      const c=tone || color(i);
      out.push({item, depth,tone:c,more:false});
      if(disk.expanded.has(item.id)) walk(item,depth+1,c);
    });
    if(rows.length < (disk.totals.get(parent.id) ?? 0)) out.push({item:parent,depth,tone,more:true});
  }
  if (disk.folder) walk(disk.folder,0,'');
  return out;
});
const titles = [{name:'File size',logical:true},{name:'On disk',logical:false}];
function select(item:Row) {
  disk.selected=item;
}
async function showInTree(item:Row){
  select(item);
  if (!document.getElementById('disk-node-'+item.id)) await disk.reveal(item);
  await nextTick();
  document.getElementById('disk-node-'+item.id)?.scrollIntoView({block:'nearest'});
}
async function openTile(item?:Row){
  if (!item) {
    showingOther.value=true;
    disk.selected=null;
    return;
  }
  if (item.folder) activate(item);
  else await showInTree(item);
}
async function resort(logical:boolean){
  await disk.sort(logical);
  await nextTick();
  if(disk.selected) {
    document.getElementById('disk-node-'+disk.selected.id)?.scrollIntoView({block:'nearest'});
    document.getElementById('disk-file-'+disk.selected.id)?.scrollIntoView({block:'nearest'});
  }
}
async function focus(id: number){
  await disk.focus(id);
  await nextTick();
  const tree=document.getElementById('disk-tree');
  tree?.scrollTo(0,0);
  (tree?.querySelector<HTMLElement>('button[id]') ?? tree)?.focus();
}
function activate(item:Row){
  if (item.folder && item.path.includes('�')) {
    useNotices().show('This folder name cannot be used safely. Choose a different location.', 'error');
    return;
  }
  if (item.mount) start(item.path);
  else if (item.folder) void focus(item.id);
  else previewFile(item);
}
function navigate(event: KeyboardEvent){
  if(event.target instanceof HTMLInputElement) return;
  if(event.key==='Escape') {
    if(preview.value) preview.value=null;
    else if(picking.value && disk.folder) picking.value=false;
    else disk.selected=null;
    return;
  }
  if(preview.value || picking.value || !disk.folder) return;
  const active = disk.selected;
  if (event.key.toLowerCase()==='c' && !event.ctrlKey && !event.metaKey && !event.altKey && active && !active.protected) {
    const button=event.target instanceof HTMLElement && event.target.closest('button[id^="disk-node-"],button[id^="disk-file-"]');
    if (button && button.id!=='disk-node-'+active.id && button.id!=='disk-file-'+active.id) return;
    event.preventDefault();
    list.add(active);
    return;
  }
  if(event.key==='ArrowUp' || event.key==='ArrowDown'){
    const focused = event.target instanceof HTMLElement ? event.target.closest('button[data-file]') : null;
    const ranking = !!focused;
    const rows=ranking ? disk.files.map(item=>({item})) : lines.value.filter(l=>!l.more);
    const current=rows.findIndex(l=>focused ? focused.id==='disk-file-'+l.item.id : l.item.id===active?.id);
    const line=rows[Math.min(rows.length-1,Math.max(0,current+(event.key==='ArrowDown'?1:-1)))];
    if(line){
      if(ranking) void showInTree(line.item);
      else select(line.item);
      document.getElementById((ranking?'disk-file-':'disk-node-')+line.item.id)?.focus();
    }
  }else if(active && event.key==='ArrowRight' && active.folder && !active.mount){
    if(disk.expanded.has(active.id)) activate(active);
    else void disk.toggle(active);
  }else if(event.key==='ArrowLeft' && active && disk.expanded.has(active.id)){
    void disk.toggle(active);
  }else if(event.key==='Backspace' && disk.folder.parent !== null){
    void focus(disk.folder.parent);
  }else return;
  event.preventDefault();
}
</script>

<template>
  <section
    data-disk
    aria-label="Disk Explorer"
    class="flex min-h-0 flex-1 flex-col"
    @keydown="navigate"
  >
    <div class="flex min-h-12 shrink-0 items-center gap-2 border-b border-line px-3 py-2">
      <button
        data-button
        @click="picking = !picking || !disk.folder"
      >
        <LucideIcon :icon="HardDrive" /> Locations
      </button>
      <form
        v-if="picking || !disk.folder || disk.scanning"
        class="flex min-w-0 flex-1 items-center gap-2"
        @submit.prevent="start(path || '~')"
      >
        <input
          v-model="path"
          class="h-8 min-w-0 flex-1 rounded-sm border border-line bg-surface px-3"
          placeholder="Enter a folder or mounted drive"
          aria-label="Folder to scan"
          :disabled="disk.scanning"
        >
        <button
          type="button"
          data-button
          :disabled="disk.scanning"
          @click="choose"
        >
          <LucideIcon :icon="FolderOpen" /> Browse
        </button>
        <button
          v-if="!disk.scanning"
          type="submit"
          data-button
          data-primary
        >
          <LucideIcon :icon="Search" /> Scan
        </button>
        <button
          v-else
          data-button
          type="button"
          @click="disk.stop()"
        >
          Stop scan
        </button>
      </form>
      <template v-else>
        <button
          data-tool
          aria-label="Up a folder"
          :disabled="disk.folder.parent === null"
          @click="focus(disk.folder.parent ?? 0)"
        >
          <LucideIcon :icon="ArrowUp" />
        </button>
        <nav
          ref="crumbs"
          class="flex min-w-0 flex-1 items-center overflow-x-auto"
          aria-label="Scanned folders"
        >
          <template
            v-for="(item,i) in disk.trail"
            :key="item.id"
          >
            <LucideIcon
              v-if="i"
              :icon="ChevronRight"
              class="text-fg-faint"
            />
            <button
              class="shrink-0 rounded-sm px-2 py-1 hover:bg-elevated last:font-semibold"
              :title="displayPath(item.path)"
              @click="focus(item.id)"
            >
              {{ displayPath(item.name) }}
            </button>
          </template>
        </nav>
        <button
          data-tool
          :title="'Refresh scan of '+disk.root"
          aria-label="Refresh scan"
          @click="start(disk.root)"
        >
          <LucideIcon :icon="RotateCw" />
        </button>
        <span class="text-sm text-fg-muted">{{ disk.folder.files.toLocaleString() }} files</span>
        <strong class="pr-2 text-md font-semibold">{{ formatSize(disk.bytes(disk.folder)) }}</strong>
        <label class="flex items-center gap-1 text-sm"><input
          type="checkbox"
          :checked="disk.hidden"
          @change="disk.sort(disk.logical,!disk.hidden)"
        > Hidden files</label>
      </template>
    </div>
    <div
      v-if="disk.error"
      class="border-b border-line bg-surface px-4 py-2 text-warning"
      role="alert"
    >
      {{ disk.error }}
    </div>
    <div
      v-if="disk.scanning"
      class="m-auto flex flex-col items-center gap-3"
      role="status"
    >
      <LucideIcon
        :icon="FolderTree"
        size="lg"
        class="text-accent"
      />
      <strong class="text-xl font-medium">Scanning {{ disk.count.toLocaleString() }} entries</strong>
      <span class="break-all text-fg-muted">{{ disk.pendingPath }}</span>
    </div>
    <div
      v-else-if="picking || !disk.folder"
      class="min-h-0 flex-1 overflow-y-auto"
    >
      <div data-locations>
        <div class="mb-5 flex items-center gap-4">
          <div
            data-mark
            aria-hidden="true"
          >
            <span /><span /><span /><span />
          </div>
          <div>
            <h1 class="text-xl font-semibold">
              Disk Explorer
            </h1><p class="mt-1 text-fg-muted">
              Choose a folder or drive to see what takes up space.
            </p>
          </div>
        </div>
        <button
          v-for="[place,label] in locations"
          :key="place"
          data-location
          @click="start(place)"
        >
          <LucideIcon
            :icon="place === '~' ? House : place === '/' ? HardDrive : Folder"
            class="text-accent"
          />
          <span class="min-w-0 flex-1 truncate text-left">{{ label }} <span class="ml-2 text-sm text-fg-muted">{{ place }}</span></span>
          <LucideIcon
            :icon="ArrowRight"
            class="text-fg-muted"
          />
        </button>
        <button
          data-location
          @click="choose"
        >
          <LucideIcon
            :icon="FolderOpen"
            class="text-accent"
          />Choose another folder…
        </button>
        <button
          v-if="disk.folder"
          data-button
          class="mt-5"
          @click="picking=false"
        >
          Return to {{ disk.folder.name }}
        </button>
      </div>
    </div>
    <template v-else>
      <div
        v-if="disk.folder.skipped"
        role="status"
        class="border-b border-line px-4 py-2 text-sm text-warning"
      >
        Partial results · {{ disk.folder.skipped }} unreadable entries
      </div>
      <div data-split>
        <div class="flex min-h-0 min-w-0 flex-col">
          <div
            data-columns
            data-heading
          >
            <span>Name</span><span>Share</span>
            <button
              v-for="t in titles"
              :key="t.name"
              :aria-pressed="disk.logical===t.logical"
              @click="resort(t.logical)"
            >
              {{ t.name }}{{ disk.logical===t.logical ? ' ↓' : '' }}
            </button>
          </div>
          <div
            id="disk-tree"
            tabindex="-1"
            class="min-h-0 flex-1 overflow-auto"
            aria-label="Size tree"
          >
            <template
              v-for="{item,tone,depth,more} in lines"
              :key="item.id+'-'+more"
            >
              <button
                v-if="more"
                data-button
                class="m-2"
                @click="disk.more(item.id,false)"
              >
                Show more in {{ displayPath(item.name) }}
              </button>
              <div
                v-else
                data-columns
                data-item
                :data-active="disk.selected?.id===item.id"
                :style="{'--tone':tone}"
                @click="select(item)"
                @dblclick="activate(item)"
              >
                <div
                  class="flex min-w-0 items-center"
                  :style="{paddingLeft:'min('+Math.min(depth*16,96)+'px, 18%)'}"
                >
                  <button
                    v-if="item.folder && !item.mount"
                    data-tool
                    :aria-expanded="disk.expanded.has(item.id)"
                    :aria-label="(disk.expanded.has(item.id)?'Collapse ':'Expand ')+item.name"
                    @click.stop="disk.toggle(item)"
                    @dblclick.stop
                  >
                    <LucideIcon :icon="disk.expanded.has(item.id)?ChevronDown:ChevronRight" />
                  </button>
                  <span
                    v-else
                    class="w-6 shrink-0"
                  />
                  <button
                    :id="'disk-node-'+item.id"
                    class="flex min-w-0 flex-1 items-center gap-2 text-left"
                    :title="displayPath(item.path)"
                    @click.stop="select(item)"
                    @keydown.enter.prevent="activate(item)"
                    @keydown.space.prevent="previewFile(item)"
                  >
                    <LucideIcon
                      :icon="item.mount?HardDrive:item.folder?Folder:item.link?Link2:File"
                      style="color:var(--tone)"
                    />
                    <span
                      class="min-w-0 flex-1 truncate whitespace-pre"
                      :class="{'font-medium':item.folder}"
                    >{{ displayPath(item.name) }}</span>
                    <span
                      v-if="item.mount"
                      class="text-xs text-accent"
                    >Scan separately</span>
                    <span
                      v-else-if="item.skipped"
                      class="text-xs text-warning"
                    >Partial</span>
                    <span
                      v-else-if="item.shared"
                      class="text-xs text-fg-muted"
                    >Shared</span>
                    <LucideIcon
                      v-else-if="item.protected"
                      :icon="LockKeyhole"
                      class="text-fg-faint"
                    />
                  </button>
                </div>
                <div class="flex items-center gap-2">
                  <div class="h-2 flex-1 overflow-hidden rounded-sm bg-elevated">
                    <div
                      class="h-full rounded-sm"
                      :style="{width:Math.min(100,portion(item)*100)+'%',background:tone}"
                    />
                  </div>
                  <span class="w-11 text-right text-xs text-fg-muted">{{ (portion(item)*100).toFixed(1) }}%</span>
                </div>
                <span :class="{'text-fg-muted':!disk.logical}">{{ item.mount?'—':formatSize(item.logical) }}</span>
                <span :class="{'text-fg-muted':disk.logical}">{{ item.mount?'—':formatSize(item.disk) }}</span>
              </div>
            </template>
            <p
              v-if="!lines.length"
              class="p-5 text-fg-muted"
            >
              No visible entries in this folder.
            </p>
          </div>
        </div>
        <div class="flex min-h-0 min-w-0 flex-col border-l border-line">
          <div
            data-heading
            class="flex items-center gap-2 px-2"
          >
            <button
              :aria-pressed="!disk.ranked"
              @click="showingOther=false; disk.rank(false)"
            >
              <LucideIcon :icon="PanelsTopLeft" />Treemap
            </button>
            <button
              :aria-pressed="disk.ranked"
              @click="disk.rank(true)"
            >
              <LucideIcon :icon="ListOrdered" />Largest Files
            </button>
          </div>
          <p
            v-if="!disk.ranked && disk.children.length < (disk.totals.get(disk.folder.id) ?? 0)"
            class="px-3 py-1 text-xs text-fg-muted"
          >
            Showing the first {{ disk.children.length }} entries. Load more in the tree to include them here.
          </p>
          <div
            v-if="!disk.ranked && showingOther"
            class="min-h-0 flex-1 overflow-auto"
            aria-label="Other entries"
          >
            <button
              data-button
              class="m-2"
              @click="showingOther=false"
            >
              Back to treemap
            </button>
            <button
              v-for="item in otherRows"
              :key="item.id"
              data-item
              class="flex w-full items-center gap-2 px-3 py-2 text-left"
              :data-active="disk.selected?.id===item.id"
              @click="showInTree(item)"
              @dblclick="activate(item)"
            >
              <span class="min-w-0 flex-1 truncate whitespace-pre">{{ displayPath(item.name) }}</span>
              <span>{{ formatSize(disk.bytes(item)) }}</span>
            </button>
          </div>
          <div
            v-else-if="!disk.ranked"
            class="relative m-2 min-h-0 flex-1"
            :class="{'overflow-auto':compactMap}"
            :data-grid="compactMap"
            aria-label="Treemap"
          >
            <div
              v-for="tile in tiles"
              :key="tile.index"
              data-tile
              :style="compactMap ? {'--tile':tile.style['--tile']} : tile.style"
            >
              <button
                :title="(tile.item?.name ?? 'Other entries')+' · '+formatSize(tile.bytes)"
                :aria-pressed="!!tile.item && disk.selected?.id===tile.item.id"
                @click="openTile(tile.item)"
              >
                <span>{{ tile.item?.name ?? 'Other' }}</span>
                <small>{{ formatSize(tile.bytes) }}</small>
                <span
                  v-if="tile.item?.folder"
                  data-count
                >{{ tile.item.files.toLocaleString() }} files</span>
              </button>
            </div>
            <p
              v-if="!tiles.length"
              class="p-4 text-fg-muted"
            >
              No space used by visible entries.
            </p>
          </div>
          <div
            v-else
            class="min-h-0 flex-1 overflow-auto"
          >
            <div
              data-file
              data-heading
            >
              <span>File</span>
              <button
                v-for="t in titles"
                :key="t.name"
                :aria-pressed="disk.logical===t.logical"
                @click="resort(t.logical)"
              >
                {{ t.name }}{{ disk.logical===t.logical ? ' ↓' : '' }}
              </button>
            </div>
            <button
              v-for="item in disk.files"
              :id="'disk-file-'+item.id"
              :key="item.id"
              data-file
              data-item
              :data-active="disk.selected?.id===item.id"
              :title="displayPath(item.path)"
              @keydown.space.prevent="previewFile(item)"
              @click="showInTree(item)"
              @dblclick="previewFile(item)"
            >
              <span class="min-w-0 text-left"><span class="block truncate text-base">{{ displayPath(item.name) }}</span><span
                class="block truncate text-xs text-fg-muted"
                dir="ltr"
              >{{ displayPath(item.path.slice(0,-item.name.length)) }}</span></span>
              <span>{{ formatSize(item.logical) }}</span><span>{{ formatSize(item.disk) }}</span>
            </button>
            <button
              v-if="disk.files.length<disk.fileCount"
              data-button
              class="m-2"
              @click="disk.more(disk.folder.id,true)"
            >
              Show more files
            </button>
            <p
              v-if="!disk.fileCount"
              class="p-4 text-fg-muted"
            >
              No files to rank.
            </p>
          </div>
        </div>
      </div>
      <footer class="flex min-h-12 shrink-0 items-center gap-2 border-t border-line bg-surface px-3">
        <span
          v-if="disk.selected"
          class="min-w-0 flex-1 truncate"
          :title="disk.selected.path"
        >{{ disk.selected.name }} · {{ formatSize(disk.selected.disk) }} on disk</span>
        <span
          v-else
          class="min-w-0 flex-1 truncate text-sm text-fg-muted"
        >Scanned at {{ disk.lastScan }} · Double-click a folder to explore it</span>
        <button
          v-if="disk.selected && !disk.selected.link && !disk.selected.skipped"
          data-button
          @click="activate(disk.selected)"
        >
          {{ disk.selected.folder?'Open folder':'Preview' }}
        </button>
        <template v-if="disk.selected && !disk.selected.protected">
          <button
            data-button
            :disabled="list.busy"
            @click="list.submit('move',disk.selected)"
          >
            Move…
          </button>
          <button
            data-button
            :disabled="list.busy"
            @click="list.submit('trash',disk.selected)"
          >
            Trash…
          </button>
          <button
            data-button
            :disabled="list.busy"
            @click="list.submit('permanent',disk.selected)"
          >
            <span class="text-danger">Delete permanently…</span>
          </button>
          <button
            data-button
            data-primary
            title="Add to cleanup list (C)"
            :disabled="list.busy"
            @click="list.add(disk.selected)"
          >
            {{ list.items.some(r=>r.path===disk.selected?.path) ? 'Collected' : 'Collect' }}
          </button>
        </template>
        <span
          v-else-if="disk.selected"
          class="text-sm text-fg-muted"
        >Protected or incomplete</span>
      </footer>
    </template>
    <dialog
      v-if="preview"
      ref="modal"
      role="dialog"
      data-overlay
      aria-label="Preview"
      @keydown="pagePreview"
      @close="preview=null"
      @keydown.esc="preview=null"
    >
      <div class="flex items-center gap-2 border-b border-line bg-surface p-2">
        <LucideIcon :icon="Eye" /><span class="flex-1 truncate">{{ preview.name }}</span><button
          data-tool
          aria-label="Close preview"
          @click="preview=null"
        >
          <LucideIcon :icon="X" />
        </button>
      </div>
      <MediaPreview
        class="min-h-0 flex-1"
        :entry="preview"
        size="full"
      />
    </dialog>
  </section>
</template>

<style>
[data-disk] {container:explorer / inline-size; position:relative; font-variant-numeric:tabular-nums; user-select:none;}
[data-disk] button:focus-visible {outline:2px solid var(--palette-accent);outline-offset:-2px}
[data-disk] button:disabled {opacity:.5}
[data-disk] [data-button], [data-disk] [data-tool] {display:inline-flex;align-items:center;justify-content:center;gap:6px;min-width:24px;height:28px;flex-shrink:0;border-radius:4px;color:var(--palette-fg-muted)}
[data-disk] [data-button]{height:30px;padding:0 10px;border:1px solid var(--palette-line);background:var(--palette-surface);color:var(--palette-fg)}
[data-disk] [data-button]:hover,[data-disk] [data-tool]:hover {background:var(--palette-elevated);color:var(--palette-fg)}
[data-disk] [data-button][data-primary]{background:var(--palette-accent);color:var(--palette-on-accent);font-weight:600}
[data-disk] [data-locations]{max-width:630px;margin:clamp(36px,10vh,130px) auto;padding:0 24px}
[data-disk] [data-mark]{display:grid;gap:3px;grid-template-columns:1.2fr 1fr .65fr;grid-template-rows:1.5fr 1fr;width:56px;height:48px}
[data-disk] [data-mark] span{border-radius:4px;background:#b7a2f1}
[data-disk] [data-mark] span:first-child{grid-row:span 2}
[data-disk] [data-mark] span:nth-child(2){grid-column:span 2;background:#88c0d0}
[data-disk] [data-mark] span:nth-child(3){background:#78c5af}
[data-disk] [data-mark] span:last-child{background:#efbc7a}
[data-disk] [data-location]{width:100%;display:flex;align-items:center;gap:12px;padding:15px 12px;border-top:1px solid var(--palette-line)}
[data-disk] [data-location]:hover{background:var(--palette-surface)}
[data-disk] [data-split]{min-height:0;flex:1;display:grid;grid-template-columns:minmax(0,56fr) minmax(0,44fr)}
[data-disk] [data-columns],[data-disk] [data-file]{display:grid;grid-template-columns:minmax(0,1.35fr) minmax(66px,.8fr) 82px 82px;gap:10px;align-items:center;text-align:right;min-height:36px;padding:0 14px 0 8px;width:100%;font-size:12px}
[data-disk] [data-file]{grid-template-columns:minmax(0,1fr) 82px 82px;padding:9px 14px; border-bottom:1px solid var(--palette-line)}
[data-disk] [data-heading]{height:36px;flex-shrink:0;background:var(--palette-surface);border-bottom:1px solid var(--palette-line);color:var(--palette-fg-muted);font-size:12px;position:sticky;top:0;z-index:1;padding-block:0}
[data-disk] [data-heading]>span{text-align:left;padding-left:6px}
[data-disk] [data-heading] button{display:inline-flex;align-items:center;gap:6px;height:28px;justify-content:flex-end}
[data-disk] [data-heading] button:hover,[data-disk] [data-heading] button[aria-pressed=true]{color:var(--palette-fg);font-weight:600}
[data-disk] [data-heading].flex button{padding:0 8px;border-radius:4px}
[data-disk] [data-heading].flex button[aria-pressed=true]{background:var(--palette-elevated)}
[data-disk] [data-item]:hover{background:var(--palette-bg-subtle)}
[data-disk] [data-item][data-active=true]{background:color-mix(in srgb,var(--tone,var(--palette-accent)) 18%,var(--palette-bg));box-shadow:inset 3px 0 var(--tone,var(--palette-accent))}
[data-disk] [data-grid=true]{display:grid;grid-template-columns:repeat(auto-fit,minmax(104px,1fr));grid-auto-rows:minmax(62px,1fr)}
[data-disk] [data-grid=true] [data-tile]{position:static}
[data-disk] [data-tile]{position:absolute;padding:2px;container-type:size}
[data-disk] [data-tile] button{display:flex;flex-direction:column;align-items:flex-start;width:100%;height:100%;padding:10px;border-radius:5px;text-align:left;background:var(--tile);color:#18202a;overflow:hidden}
[data-disk] [data-tile] button:hover{filter:brightness(1.09)}
[data-disk] [data-tile] button[aria-pressed=true] span:first-child{text-decoration:underline}
[data-disk] [data-tile] span,[data-disk] [data-tile] small{max-width:100%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
[data-disk] [data-tile] span{font-weight:600;font-size:14px}
[data-disk] [data-tile] small{font-size:12px}
[data-disk] [data-tile] [data-count]{margin-top:auto;font-weight:400;font-size:12px}
@container (max-height:84px) or (max-width:100px){[data-disk] [data-tile] [data-count]{display:none}[data-disk] [data-tile] button{padding:4px 6px}[data-disk] [data-tile] span{font-size:12px}}
@container (max-height:44px){[data-disk] [data-tile] small{display:none}}
[data-disk] [data-overlay]::backdrop {background:rgb(0 0 0 / .4)}
[data-disk] [data-overlay]{position:fixed;inset:0;margin:auto;width:90vw;height:90vh;color:inherit;display:flex;flex-direction:column;z-index:var(--layer-raised);border:1px solid var(--palette-line);background:var(--palette-bg);box-shadow:var(--shadow-overlay);border-radius:6px;overflow:hidden}
@container explorer (max-width: 799px) {
  [data-disk] [data-split] {grid-template-columns:minmax(0,1fr);grid-template-rows:55% 45%}
  [data-disk] [data-split]>:last-child {border-top:1px solid var(--palette-line);border-left:none}
  [data-disk] footer,[data-disk]>div:first-child {flex-wrap:wrap;padding-block:6px}
}
@container explorer (max-width: 540px) or ((min-width: 800px) and (max-width: 980px)) {
  [data-disk] [data-columns] {grid-template-columns:minmax(130px,1fr) 68px 68px;gap:4px;padding-inline:6px}
  [data-disk] [data-columns]>:nth-child(2) {display:none}
  [data-disk] [data-file] {grid-template-columns:minmax(120px,1fr) 68px 68px;gap:4px;padding-inline:6px}
}
</style>
