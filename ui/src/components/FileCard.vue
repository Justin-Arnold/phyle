<script setup vapor lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { mediaUrl } from '@/api/media';
import { inDesktopApp } from '@/api/window';
import type { Entry } from '@/model/entry';
import { formatName } from '@/model/format';
import { entryIcon, ICONS } from '@/model/icons';
import { previewKind } from '@/model/previewKind';
import { tagFill, tagLabel } from '@/model/tags';
import LucideIcon from './LucideIcon.vue';

const props = defineProps<{
  entry: Entry;
  index: number;
  rowId: string;
  selected: boolean;
  focused: boolean;
  /** Whether this card's pane is the active one. */
  active: boolean;
  dropTarget?: boolean;
  width: number;
  height: number;
}>();

const isFolder = computed(() => props.entry.kind === 'directory');
const tag = computed(() => tagFill(props.entry.tagColor));
/** What the thumbnail square shows when there's no picture: the item's type icon. */
const icon = computed(() => entryIcon(props.entry));

const thumbnail = ref<string | null>(null);
let asked = 0;

// Images get a picture once their card is on screen; the grid only renders those.
watch(
  () => props.entry.path,
  (path) => {
    thumbnail.value = null;
    const ask = ++asked;
    if (!inDesktopApp() || previewKind(props.entry) !== 'image') {
      return;
    }
    void mediaUrl(path)
      .then((url) => {
        if (ask === asked) {
          thumbnail.value = url;
        }
      })
      .catch(() => {});
  },
  { immediate: true },
);
onBeforeUnmount(() => {
  asked += 1;
});
</script>

<template>
  <div
    :id="rowId"
    role="option"
    :aria-selected="selected"
    :data-index="index"
    :data-path="entry.path"
    :data-folder="isFolder ? '' : undefined"
    class="flex flex-col items-center gap-1 rounded-md p-2 text-center select-none"
    :class="[
      selected ? (active ? 'bg-selection text-fg' : 'bg-bg-subtle text-fg') : 'text-fg',
      focused && active ? 'outline-1 -outline-offset-1 outline-accent' : '',
      entry.isHidden ? 'opacity-60' : '',
      dropTarget ? 'bg-elevated outline-2 -outline-offset-2 outline-accent' : '',
    ]"
    :style="{ width: `${width}px`, height: `${height}px` }"
    :title="entry.error ?? formatName(entry.name)"
  >
    <div class="relative grid size-20 shrink-0 place-items-center overflow-hidden rounded-sm bg-bg-subtle">
      <img
        v-if="thumbnail"
        :src="thumbnail"
        alt=""
        decoding="async"
        class="max-h-full max-w-full object-contain"
        @error="thumbnail = null"
      >
      <LucideIcon
        v-else
        :icon="ICONS[icon]"
        size="lg"
        :class="isFolder ? 'text-info' : 'text-fg-muted'"
        :data-icon="icon"
      />
      <span
        v-if="tag"
        class="absolute top-1 right-1 size-2.5 rounded-full ring-1 ring-bg"
        :class="tag"
        aria-hidden="true"
      />
      <span
        v-if="entry.error"
        class="absolute bottom-1 left-1 rounded-sm bg-danger px-1 text-xs text-on-accent"
        aria-hidden="true"
      >!</span>
    </div>
    <span class="line-clamp-2 w-full text-sm break-words">{{ formatName(entry.name) }}</span>
    <span
      v-if="tag"
      class="sr-only"
    >, tagged {{ tagLabel(entry.tagColor) }}</span>
    <span
      v-if="entry.error"
      class="sr-only"
    >, can’t be read: {{ entry.error }}</span>
  </div>
</template>
