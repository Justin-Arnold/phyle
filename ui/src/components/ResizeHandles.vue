<script setup vapor lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
import { inDesktopApp, windowActions, type WindowEdge } from '@/api/window';

/**
 * Thin areas along the window's edges and corners that resize it, since the
 * window draws its own frame. Hidden while the window is maximized.
 */
const handles: readonly { edge: WindowEdge; place: string }[] = [
  { edge: 'North', place: 'top-0 inset-x-3 h-1 cursor-n-resize' },
  { edge: 'South', place: 'bottom-0 inset-x-3 h-1 cursor-s-resize' },
  { edge: 'West', place: 'left-0 inset-y-3 w-1 cursor-w-resize' },
  { edge: 'East', place: 'right-0 inset-y-3 w-1 cursor-e-resize' },
  { edge: 'NorthWest', place: 'top-0 left-0 size-3 cursor-nw-resize' },
  { edge: 'NorthEast', place: 'top-0 right-0 size-3 cursor-ne-resize' },
  { edge: 'SouthWest', place: 'bottom-0 left-0 size-3 cursor-sw-resize' },
  { edge: 'SouthEast', place: 'bottom-0 right-0 size-3 cursor-se-resize' },
];

const shown = ref(inDesktopApp());
let stopWatching: (() => void) | null = null;

onMounted(() => {
  if (!inDesktopApp()) {
    return;
  }
  const refresh = () => {
    void windowActions.isMaximized().then((maximized) => {
      shown.value = !maximized;
    });
  };
  refresh();
  stopWatching = windowActions.onResized(refresh);
});

onBeforeUnmount(() => stopWatching?.());

function startResizing(event: PointerEvent, edge: WindowEdge): void {
  if (event.button === 0) {
    event.preventDefault();
    void windowActions.startResizing(edge);
  }
}
</script>

<template>
  <template v-if="shown">
    <div
      v-for="handle in handles"
      :key="handle.edge"
      class="fixed z-(--layer-toast)"
      :class="handle.place"
      aria-hidden="true"
      @pointerdown="startResizing($event, handle.edge)"
    />
  </template>
</template>
