<script lang="ts">
import { call } from '@/api/call';
import { commands } from '@/api/bindings';

// Share in-flight lookups between the menu and chooser. Bound the number
// of retained images even if the installed application list is very large.
const images = new Map<string, Promise<string | null>>();

function iconFor(id: string): Promise<string | null> {
  const cached = images.get(id);
  if (cached) {
    return cached;
  }
  const image = call(commands.launchIcon(id)).catch(() => null);
  if (images.size >= 128) {
    images.delete(images.keys().next().value!);
  }
  images.set(id, image);
  return image;
}
</script>

<script setup vapor lang="ts">
import { ref, useTemplateRef, watch } from 'vue';
import { ICONS } from '@/model/icons';
import LucideIcon from './LucideIcon.vue';

const props = defineProps<{ id: string }>();
const holder = useTemplateRef<HTMLElement>('holder');
const source = ref<string | null>(null);

watch([holder, () => props.id], ([element, id], _, onCleanup) => {
  source.value = null;
  if (!element) {
    return;
  }
  let active = true;
  const observer = new IntersectionObserver(([entry]) => {
    if (entry?.isIntersecting) {
      observer.disconnect();
      void iconFor(id).then((image) => {
        if (active) {
          source.value = image;
        }
      });
    }
  });
  observer.observe(element);
  onCleanup(() => {
    active = false;
    observer.disconnect();
  });
}, { flush: 'post', immediate: true });
</script>

<template>
  <span
    ref="holder"
    aria-hidden="true"
    class="grid size-5 shrink-0 place-items-center text-fg-muted"
  >
    <img
      v-if="source"
      class="size-5 object-contain"
      :src="source"
      alt=""
      @error="source = null"
    >
    <LucideIcon
      v-else
      :icon="ICONS['layout-grid']"
    />
  </span>
</template>
