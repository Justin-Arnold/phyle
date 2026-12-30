<script setup vapor lang="ts">
import { computed } from 'vue';
import { DialogContent, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui/vapor';
import { formatName } from '@/model/format';
import { previewKind } from '@/model/previewKind';
import { useQuickLook } from '@/stores/quickLook';
import MediaPreview from './preview/MediaPreview.vue';

const quickLook = useQuickLook();
const entry = computed(() => quickLook.entry);
/** ↑ and ↓ scroll a text or PDF rather than step, since those scroll. */
const scrolls = computed(() => {
  const kind = entry.value ? previewKind(entry.value) : 'other';
  return kind === 'text' || kind === 'pdf';
});

function onKeydown(event: KeyboardEvent): void {
  const target = event.target as HTMLElement | null;
  if (target?.closest('input, textarea, select')) {
    return;
  }
  const steps: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1 };
  if (!scrolls.value) {
    steps.ArrowUp = -1;
    steps.ArrowDown = 1;
  }
  // A text or PDF scrolls with ↑, ↓ and the page keys, even before it has focus.
  const scrolling: Record<string, number> = { ArrowUp: -40, ArrowDown: 40, PageUp: -0.9, PageDown: 0.9 };
  const area = (event.currentTarget as HTMLElement).querySelector<HTMLElement>('[data-quick-look-body] [tabindex="0"], [data-quick-look-body] pre');
  const scrollBy = scrolling[event.key];
  if (scrolls.value && scrollBy !== undefined && area && !area.contains(target)) {
    event.preventDefault();
    area.focus({ preventScroll: true });
    area.scrollBy({ top: Math.abs(scrollBy) < 1 ? scrollBy * area.clientHeight : scrollBy });
    return;
  }
  const delta = steps[event.key];
  if (delta !== undefined && !event.altKey && !event.ctrlKey) {
    event.preventDefault();
    quickLook.step(delta);
  } else if (event.key === ' ' && !target?.closest('video, audio')) {
    event.preventDefault();
    quickLook.close();
  }
}

const button =
  'h-6 rounded-sm border border-line px-2 text-xs text-fg outline-none hover:bg-elevated focus-visible:border-accent disabled:text-fg-faint';
</script>

<template>
  <DialogRoot
    :open="quickLook.open && entry !== null"
    @update:open="(open: boolean) => !open && quickLook.close()"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/80" />
      <DialogContent
        v-if="entry"
        class="fixed inset-6 z-(--layer-dialog) flex flex-col overflow-hidden rounded-lg border border-line bg-surface shadow-overlay outline-none"
        aria-describedby=""
        @keydown="onKeydown"
        @close-auto-focus="(event: Event) => event.preventDefault()"
      >
        <header class="flex h-9 shrink-0 items-center gap-2 border-b border-line px-3">
          <DialogTitle class="min-w-0 flex-1 truncate text-sm text-fg">
            {{ formatName(entry.name) }}
          </DialogTitle>
          <span class="shrink-0 text-xs text-fg-muted tabular-nums">
            {{ (quickLook.position.index + 1).toLocaleString() }} of {{ quickLook.position.count.toLocaleString() }}
          </span>
          <button
            type="button"
            :class="button"
            aria-label="Previous item"
            :disabled="quickLook.position.index <= 0"
            @click="quickLook.step(-1)"
          >
            ‹
          </button>
          <button
            type="button"
            :class="button"
            aria-label="Next item"
            :disabled="quickLook.position.index >= quickLook.position.count - 1"
            @click="quickLook.step(1)"
          >
            ›
          </button>
          <button
            type="button"
            :class="button"
            aria-label="Close Quick Look"
            @click="quickLook.close()"
          >
            Close
          </button>
        </header>
        <MediaPreview
          class="min-h-0 flex-1 bg-bg"
          data-quick-look-body
          :entry="entry"
          size="full"
        />
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
