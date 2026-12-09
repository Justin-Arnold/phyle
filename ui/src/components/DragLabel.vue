<script setup vapor lang="ts">
import { computed } from 'vue';
import { activeDrag } from '@/interaction/drag';

const text = computed(() => {
  const drag = activeDrag.value;
  if (!drag) {
    return '';
  }
  const items = drag.paths.length === 1 ? '1 item' : `${drag.paths.length} items`;
  if (drag.group) {
    return `Add ${items} to “${drag.group.name}”`;
  }
  if (!drag.target) {
    return items;
  }
  const verb = drag.mode === 'copy' ? 'Copy' : 'Move';
  return `${verb} ${items} to ${drag.target.label}`;
});
</script>

<template>
  <div
    v-if="activeDrag && activeDrag.source !== 'outside'"
    class="pointer-events-none fixed top-0 left-0 z-(--layer-popover) rounded-md border border-line bg-overlay px-2 py-1 text-sm text-fg shadow-overlay"
    :style="{ transform: `translate(${activeDrag.x + 14}px, ${activeDrag.y + 14}px)` }"
  >
    {{ text }}
  </div>
</template>
