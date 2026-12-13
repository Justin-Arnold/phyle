<script setup vapor lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from 'vue';
import { mediaUrl } from '@/api/media';
import { readPreviewBytes, readPreviewText } from '@/api/previews';
import { inDesktopApp } from '@/api/window';
import { lineCount } from '@/model/details';
import type { Entry } from '@/model/entry';
import { entryIcon, ICONS } from '@/model/icons';
import { previewKind } from '@/model/previewKind';
import { useQuickLook } from '@/stores/quickLook';
import LucideIcon from '../LucideIcon.vue';
import PdfView from './PdfView.vue';
import type { Measured } from './measured';
import TextPreview from './TextPreview.vue';

const props = defineProps<{
  entry: Entry;
  /** In the preview panel, or filling Quick Look. */
  size: 'panel' | 'full';
}>();
const emit = defineEmits<{
  measured: [found: Measured];
  /** Space on the panel's video or recording: show it in Quick Look. */
  expand: [];
}>();

/** How much of a text is read and highlighted, for the panel and for Quick Look. */
const TEXT_BYTES = { panel: 96 * 1024, full: 256 * 1024 } as const;
const HIGHLIGHT_CHARS = { panel: 40_000, full: 150_000 } as const;
/** The largest PDF read for a preview. */
const PDF_BYTES = 64 * 1024 * 1024;

const kind = computed(() => previewKind(props.entry));
const url = ref<string | null>(null);
const text = shallowRef<{ text: string; truncated: boolean } | null>(null);
const pdf = shallowRef<ArrayBuffer | null>(null);
const problem = ref<string | null>(null);
const media = useTemplateRef<HTMLMediaElement>('media');
const quickLook = useQuickLook();
let asked = 0;

// The size and time are in there so an edited file is read again.
watch(
  () => [props.entry.path, props.size, `${props.entry.size}:${props.entry.modifiedAt}`] as const,
  async ([path, size, version]) => {
    const mine = ++asked;
    url.value = null;
    text.value = null;
    pdf.value = null;
    problem.value = null;
    if (!inDesktopApp()) {
      return;
    }
    try {
      switch (kind.value) {
        case 'image':
        case 'video':
        case 'audio': {
          const found = await mediaUrl(path);
          if (mine === asked) {
            url.value = found;
          }
          return;
        }
        case 'text': {
          const found = await readPreviewText(path, TEXT_BYTES[size], version);
          if (mine === asked) {
            text.value = { text: found.text, truncated: found.truncated };
            emit('measured', { lines: lineCount(found.text), truncated: found.truncated });
          }
          return;
        }
        case 'pdf': {
          const found = await readPreviewBytes(path, PDF_BYTES, version);
          if (mine === asked) {
            pdf.value = found;
          }
          return;
        }
        default:
          return;
      }
    } catch (failure) {
      if (mine === asked) {
        problem.value = failure instanceof Error ? failure.message : String(failure);
      }
    }
  },
  { immediate: true },
);

function onImageLoad(event: Event): void {
  const image = event.target as HTMLImageElement;
  emit('measured', { width: image.naturalWidth, height: image.naturalHeight });
}

function onMediaLoad(event: Event): void {
  const element = event.target as HTMLVideoElement | HTMLAudioElement;
  const found: Measured = { duration: element.duration };
  emit('measured', element instanceof HTMLVideoElement ? { ...found, width: element.videoWidth, height: element.videoHeight } : found);
  if (props.size !== 'full') {
    return;
  }
  // Quick Look carries on from where the preview panel was, and the panel takes back where it gets to.
  const from = quickLook.playbackOf(props.entry.path);
  quickLook.setPlayer(props.entry.path, element);
  if (from) {
    element.currentTime = from.time;
  }
  // Quick Look plays as it opens, unless the panel handed it over paused.
  if (!from || from.playing) {
    // A webview that won't play without a click leaves it paused.
    element.play().catch(() => undefined);
  }
}

const isSpace = (event: KeyboardEvent) => event.key === ' ' && !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;

/** Space on the panel's media shows it in Quick Look, as Space on its row does, rather than pausing it. */
function onMediaKeydown(event: KeyboardEvent): void {
  if (props.size === 'panel' && isSpace(event)) {
    event.preventDefault();
    emit('expand');
  }
}

// The big play button in the middle of a video goes away as it starts, and
// takes the focus with it, so nothing has focus. Space then still counts as
// on the media, as long as the media was the last thing pressed.
let pressedOn: HTMLMediaElement | null = null;

function onWindowPointerDown(event: PointerEvent): void {
  const element = media.value;
  pressedOn = element && event.target instanceof Node && element.contains(event.target) ? element : null;
}

function onWindowKeydown(event: KeyboardEvent): void {
  const active = document.activeElement;
  const nothingFocused = active === null || active === document.body;
  if (!event.defaultPrevented && isSpace(event) && nothingFocused && pressedOn !== null && pressedOn === media.value) {
    event.preventDefault();
    emit('expand');
  }
}

onMounted(() => {
  if (props.size === 'panel') {
    window.addEventListener('pointerdown', onWindowPointerDown, true);
    window.addEventListener('keydown', onWindowKeydown);
  }
});

onBeforeUnmount(() => {
  window.removeEventListener('pointerdown', onWindowPointerDown, true);
  window.removeEventListener('keydown', onWindowKeydown);
});

// The panel's media hands over to Quick Look as it opens on the same item,
// pausing so the two don't play at once, and takes back where Quick Look got
// to as it closes.
watch(
  () => quickLook.open,
  (open) => {
    const element = media.value;
    if (props.size !== 'panel' || !element) {
      return;
    }
    if (open) {
      if (quickLook.entry?.path === props.entry.path && (!element.paused || element.currentTime > 0)) {
        quickLook.keepPlayback({ path: props.entry.path, time: element.currentTime, playing: !element.paused });
        element.pause();
      }
      return;
    }
    const back = quickLook.playbackOf(props.entry.path);
    if (back) {
      element.currentTime = back.time;
    }
  },
);

/** What shows when there's nothing to preview, or while it loads: the item's type icon. */
const icon = computed(() => entryIcon(props.entry));
</script>

<template>
  <div
    class="flex min-h-0 flex-col items-stretch justify-center"
    :class="size === 'full' ? 'h-full' : ''"
  >
    <p
      v-if="problem"
      class="p-4 text-center text-sm text-fg-muted"
    >
      Couldn’t preview it: {{ problem }}
    </p>
    <img
      v-else-if="kind === 'image' && url"
      :src="url"
      :alt="entry.name"
      class="m-auto max-h-full max-w-full object-contain"
      @load="onImageLoad"
      @error="problem = 'the image couldn’t be read.'"
    >
    <video
      v-else-if="kind === 'video' && url"
      :key="url"
      ref="media"
      :src="url"
      controls
      preload="metadata"
      class="m-auto max-h-full max-w-full bg-bg"
      @loadedmetadata="onMediaLoad"
      @keydown="onMediaKeydown"
      @error="problem = 'this video can’t be played here.'"
    />
    <div
      v-else-if="kind === 'audio' && url"
      class="flex flex-col items-center gap-3 p-4"
    >
      <span class="text-md text-fg">{{ entry.name }}</span>
      <audio
        :key="url"
        ref="media"
        :src="url"
        controls
        preload="metadata"
        class="w-full"
        @loadedmetadata="onMediaLoad"
        @keydown="onMediaKeydown"
        @error="problem = 'this recording can’t be played here.'"
      />
    </div>
    <p
      v-else-if="kind === 'text' && text?.text === ''"
      class="m-auto p-4 text-sm text-fg-muted"
      data-empty-file
    >
      Empty file
    </p>
    <TextPreview
      v-else-if="kind === 'text' && text"
      class="min-h-0 flex-1"
      :text="text.text"
      :name="entry.name"
      :truncated="text.truncated"
      :highlight-limit="HIGHLIGHT_CHARS[size]"
    />
    <PdfView
      v-else-if="kind === 'pdf' && pdf"
      class="min-h-0 flex-1"
      :source="pdf"
      :mode="size === 'full' ? 'full' : 'first-page'"
    />
    <div
      v-else
      class="m-auto grid size-24 place-items-center rounded-md bg-bg-subtle"
      aria-hidden="true"
    >
      <LucideIcon
        :icon="ICONS[icon]"
        size="lg"
        :class="kind === 'folder' ? 'text-info' : 'text-fg-muted'"
        :data-icon="icon"
      />
    </div>
  </div>
</template>
