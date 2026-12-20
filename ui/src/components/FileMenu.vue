<script setup vapor lang="ts">
import { computed, ref, useTemplateRef, watch } from 'vue';
import {
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuPortal,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from 'reka-ui/vapor';
import { appCommandById, appKeymap } from '@/commands/app';
import { paneCommandById, paneKeymap } from '@/commands/pane';
import type { Entry } from '@/model/entry';
import { formatChord, keysFor, parseChord } from '@/model/keymap';
import { archiveRoot, canExtract } from '@/model/archives';
import { toolTarget } from '@/model/customTools';
import { parseLocation } from '@/model/paths';
import { ICONS } from '@/model/icons';
import type { OpenWithPick } from '@/stores/launching';
import OpenWithMenu from './OpenWithMenu.vue';
import ShortcutGroupMenu from './ShortcutGroupMenu.vue';
import LucideIcon from './LucideIcon.vue';
import { TAG_COLORS, tagFill } from '@/model/tags';
import type { CreateKind } from '@/stores/creation';
import { useSettings } from '@/stores/settings';

const props = defineProps<{
  /** The menu for an item, or for the folder's empty space. */
  folder: string;
  kind: 'entry' | 'background' | 'column';
  newItems: readonly CreateKind[];
  /** The item the menu is for. */
  entry: Entry | null;
  /** The selected items, which the custom tools must fit. */
  entries: readonly Entry[];
  shortcutPaths: readonly string[];
  favoriteAction?: 'add' | 'remove';
}>();
const emit = defineEmits<{ openWith: [pick: OpenWithPick]; run: [command: string]; closeAutoFocus: [event: Event] }>();

const favoriteLabel = computed(() => props.favoriteAction === 'remove' ? 'Remove from Favorites' : 'Add to Favorites');
const showGroups = computed(() => props.favoriteAction && props.kind !== 'column'
  && 'add to group'.includes(query.value.trim().toLowerCase()));
const settings = useSettings();
const query = ref('');
const filterField = useTemplateRef<HTMLInputElement>('filter');

watch(
  () => [props.kind, props.entry],
  () => {
    query.value = '';
  },
);

/** Shorter names for menus than the palette's, where they differ. */
const menuTitles = computed<Record<string, string>>(() => ({
  'entry.open-with': 'Open with',
  'tab.focused-folder': 'Open in new tab',
  'entry.reveal': 'Show in file manager',
  'clipboard.path': 'Copy path',
  'entry.rename': 'Rename…',
  'entry.copy-other': 'Copy to other pane',
  'entry.move-other': 'Move to other pane',
  'entry.delete': settings.settings.deleteMode === 'trash' ? 'Move to Trash' : 'Delete…',
  'entry.new-folder': 'New folder…',
  'entry.new-file': 'New file…',
  'tab.new': 'Open in new tab',
  'clipboard.folder-path': 'Copy folder path',
  'entry.batch-rename': 'Batch rename…',
  'entry.permissions': 'Permissions…',
  'entry.checksum': 'Checksum…',
  'entry.create-archive': 'Create archive…',
  'folder.open-focused': 'Browse archive',
  'entry.extract': 'Extract here',
  'folder.terminal': 'Open terminal here',
  'folders.compare': 'Compare with other pane…',
}));

interface MenuItem {
  readonly id: string;
  readonly title: string;
  readonly keys: string;
}

/** The menu's items, in groups split by separators; commands come from the command table. */
const groups = computed<MenuItem[][]>(() => {
  const entry = props.entry;
  const isFolder = entry?.kind === 'directory';
  const isLocal = entry !== null && parseLocation(entry.path)?.kind === 'local';
  const canBrowse = entry !== null && !isFolder && archiveRoot(entry.path) !== null;
  const extractable = entry !== null && !isFolder && canExtract(entry.path);
  const isOneFile = entry !== null && !isFolder && props.entries.length <= 1;
  const create = props.newItems.map((kind) => `entry.new-${kind}`);
  const ids: (string | false)[][] =
    props.kind === 'column' ? [create] : props.kind === 'entry'
      ? [
          ['entry.open', !isFolder && 'entry.open-with', 'entry.edit', isFolder && 'tab.focused-folder', isLocal && 'entry.reveal'],
          create,
          ['clipboard.path', 'entry.rename', 'entry.batch-rename', 'entry.permissions', isOneFile && 'entry.checksum'],
          ['entry.copy-other', 'entry.move-other'],
          ['entry.create-archive', canBrowse && 'folder.open-focused', extractable && 'entry.extract'],
          ['entry.delete'],
        ]
      : [
          create,
          ['folder.refresh', 'tab.new', 'clipboard.folder-path', 'folder.terminal'],
          ['folders.compare'],
        ];
  const wanted = query.value.trim().toLowerCase();
  const result = ids
    .map((group) =>
      group
        .filter((id): id is string => id !== false && (paneCommandById.has(id) || appCommandById.has(id)))
        .map((id) => {
          // Compare is the app's command, not the pane's.
          const key = (paneCommandById.has(id) ? keysFor(paneKeymap, id) : keysFor(appKeymap, id))[0];
          return {
            id,
            title: menuTitles.value[id] ?? paneCommandById.get(id)?.title ?? appCommandById.get(id)?.title ?? id,
            // F7 creates in the pane, even when the highlighted row is a folder.
            keys: key && (props.kind === 'background' || !create.includes(id)) ? formatChord(parseChord(key)) : '',
          };
        })
        .filter((item) => wanted === '' || item.title.toLowerCase().includes(wanted)),
    )
    .filter((group) => group.length > 0);
  if (props.favoriteAction && (props.kind === 'background' || (wanted && favoriteLabel.value.toLowerCase().includes(wanted)))) {
    result.push([{ id: 'favorite', title: favoriteLabel.value, keys: '' }]);
  }
  return result;
});

// The menu opens with its first item highlighted, so typing goes to the
// filter only once it's clicked or reached with ↑ from the first item.
function onFilterKeydown(event: KeyboardEvent): void {
  if (event.key === 'ArrowDown') {
    event.preventDefault();
    firstItem(event)?.focus();
  } else if (event.key !== 'Escape' && event.key !== 'Tab') {
    // Letters stay in the field rather than jumping to a matching item.
    event.stopPropagation();
  }
}

/** The menu's first item, found from an element inside the menu. */
function firstItem(event: Event): HTMLElement | null {
  const menu = (event.currentTarget as HTMLElement | null)?.closest<HTMLElement>('[role=menu]');
  return menu?.querySelector<HTMLElement>('[role=menuitem]') ?? null;
}

function onContentKeydown(event: KeyboardEvent): void {
  if (event.key === 'ArrowUp' && document.activeElement === firstItem(event)) {
    event.preventDefault();
    filterField.value?.focus();
  }
}

/** The custom tools that fit the selection, for the Tools submenu. */
const tools = computed(() => {
  if (props.kind === 'column') return [];
  const input = props.kind === 'entry' ? 'selection' : 'folder';
  return settings.settings.customTools.filter(tool =>
    (tool.input ?? 'selection') === input && toolTarget(tool, props.entries, props.folder) !== null);
});

const item =
  'flex h-7 items-center gap-6 rounded-sm px-2 outline-none data-highlighted:bg-selection data-disabled:text-fg-faint';
</script>

<template>
  <ContextMenuPortal>
    <ContextMenuContent
      class="z-(--layer-popover) min-w-56 rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none"
      @keydown="onContentKeydown"
      @close-auto-focus="(event: Event) => emit('closeAutoFocus', event)"
    >
      <input
        v-if="kind === 'entry'"
        ref="filter"
        v-model="query"
        type="search"
        placeholder="Filter"
        aria-label="Filter the menu"
        class="mb-1 h-6 w-full rounded-sm border border-line bg-bg px-2 text-sm text-fg outline-none placeholder:text-fg-faint focus:border-accent"
        @keydown="onFilterKeydown"
      >
      <template
        v-for="(group, index) in groups"
        :key="index"
      >
        <ContextMenuSeparator
          v-if="index > 0"
          class="my-1 h-px bg-line"
        />
        <template
          v-for="each in group"
          :key="each.id"
        >
          <OpenWithMenu
            v-if="each.id === 'entry.open-with' && entry"
            :entries="entries"
            @pick="emit('openWith', $event)"
          />
          <ContextMenuItem
            v-else
            :class="item"
            @select="emit('run', each.id)"
          >
            <span class="flex-1">{{ each.title }}</span>
            <kbd
              v-if="each.keys"
              class="font-sans text-xs text-fg-faint"
            >{{ each.keys }}</kbd>
          </ContextMenuItem>
        </template>
      </template>
      <template v-if="showGroups">
        <ContextMenuSeparator
          v-if="groups.length"
          class="my-1 h-px bg-line"
        />
        <ShortcutGroupMenu
          :paths="shortcutPaths"
          @pick="(id: string | null) => emit('run', 'add-to:' + (id ?? ''))"
        />
      </template>
      <p
        v-if="!showGroups && groups.length === 0"
        class="px-2 py-1 text-fg-faint"
      >
        Nothing matches
      </p>
      <template v-if="tools.length > 0 && query === ''">
        <ContextMenuSeparator class="my-1 h-px bg-line" />
        <ContextMenuSub>
          <ContextMenuSubTrigger :class="[item, 'justify-between']">
            Tools <span aria-hidden="true">›</span>
          </ContextMenuSubTrigger>
          <ContextMenuPortal>
            <ContextMenuSubContent
              class="z-(--layer-popover) min-w-48 rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none"
            >
              <ContextMenuItem
                v-for="tool in tools"
                :key="tool.id"
                :class="item"
                @select="emit('run', `tool:${tool.id}`)"
              >
                {{ tool.name }}
              </ContextMenuItem>
            </ContextMenuSubContent>
          </ContextMenuPortal>
        </ContextMenuSub>
      </template>
      <template v-if="kind === 'entry' && query === ''">
        <ContextMenuSeparator class="my-1 h-px bg-line" />
        <div
          class="flex items-center gap-1 px-1"
          role="group"
          aria-label="Tags and favourites"
        >
          <ContextMenuItem
            v-if="favoriteAction"
            class="mr-1 grid size-6 place-items-center rounded-sm outline-none data-highlighted:bg-selection"
            :class="favoriteAction === 'remove' ? 'text-tag-yellow' : 'text-fg-muted'"
            :aria-label="favoriteLabel"
            :title="favoriteLabel"
            @select="emit('run', 'favorite')"
          >
            <LucideIcon
              :icon="ICONS.star"
              :filled="favoriteAction === 'remove'"
            />
          </ContextMenuItem>
          <ContextMenuItem
            class="grid size-6 place-items-center rounded-sm outline-none data-highlighted:bg-selection"
            aria-label="No tag"
            title="No tag"
            @select="emit('run', 'tag:')"
          >
            <span
              class="size-3 rounded-full border border-fg-faint"
              aria-hidden="true"
            />
          </ContextMenuItem>
          <ContextMenuItem
            v-for="tag in TAG_COLORS"
            :key="tag.id"
            class="grid size-6 place-items-center rounded-sm outline-none data-highlighted:bg-selection"
            :aria-label="`Tag ${tag.label}`"
            :title="tag.label"
            @select="emit('run', `tag:${tag.id}`)"
          >
            <span
              class="size-3 rounded-full"
              :class="tagFill(tag.id)"
              aria-hidden="true"
            />
          </ContextMenuItem>
        </div>
      </template>
    </ContextMenuContent>
  </ContextMenuPortal>
</template>
