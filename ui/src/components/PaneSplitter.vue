<script setup vapor lang="ts">
import { LAYOUT_LIMITS } from '@/model/session';
import { useLayout } from '@/stores/layout';

const layout = useLayout();
/** Keyboard steps, in percent of the panes' width. */
const STEP = 2;
const BIG_STEP = 6;

let drag: { pointerId: number; left: number; width: number } | null = null;

function onPointerDown(event: PointerEvent): void {
  const row = (event.currentTarget as HTMLElement).parentElement?.getBoundingClientRect();
  if (event.button !== 0 || !row) {
    return;
  }
  drag = { pointerId: event.pointerId, left: row.left, width: row.width };
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}

function onPointerMove(event: PointerEvent): void {
  if (drag && event.pointerId === drag.pointerId && drag.width > 0) {
    layout.setSplit(((event.clientX - drag.left) / drag.width) * 100);
  }
}

function onPointerUp(event: PointerEvent): void {
  if (drag && event.pointerId === drag.pointerId) {
    drag = null;
  }
}

// ← and → move the split in steps, Shift for bigger ones; Home and End go to the limits; Enter resets.
function onKeydown(event: KeyboardEvent): void {
  const step = event.shiftKey ? BIG_STEP : STEP;
  const { min, max } = LAYOUT_LIMITS.split;
  const keys: Record<string, () => void> = {
    ArrowLeft: () => layout.setSplit(layout.split - step),
    ArrowRight: () => layout.setSplit(layout.split + step),
    Home: () => layout.setSplit(min),
    End: () => layout.setSplit(max),
    Enter: () => layout.resetSplit(),
  };
  const action = keys[event.key];
  if (action) {
    event.preventDefault();
    action();
  }
}
</script>

<template>
  <div
    role="separator"
    aria-orientation="vertical"
    aria-label="Split between the panes"
    :aria-valuenow="Math.round(layout.split)"
    :aria-valuemin="LAYOUT_LIMITS.split.min"
    :aria-valuemax="LAYOUT_LIMITS.split.max"
    tabindex="0"
    title="Drag to resize; double-click to reset"
    class="relative z-(--layer-raised) -mx-0.5 w-1 shrink-0 cursor-col-resize outline-none hover:bg-accent focus-visible:bg-accent"
    @pointerdown="onPointerDown"
    @pointermove="onPointerMove"
    @pointerup="onPointerUp"
    @pointercancel="onPointerUp"
    @dblclick="layout.resetSplit()"
    @keydown="onKeydown"
  />
</template>
