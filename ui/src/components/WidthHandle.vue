<script setup vapor lang="ts">
/**
 * The edge between a side panel and the panes, dragged to resize the panel.
 * ← and → resize in steps, Shift for bigger ones; Home and End go to the
 * limits; Enter or a double click resets.
 */
const props = defineProps<{
  width: number;
  limits: { readonly min: number; readonly max: number; readonly initial: number };
  /** Which side of the panes the panel is on: dragging away from them widens it. */
  side: 'left' | 'right';
  label: string;
}>();
const emit = defineEmits<{ resize: [width: number] }>();

const STEP = 12;
const BIG_STEP = 36;
let drag: { pointerId: number; startX: number; startWidth: number } | null = null;
/** +1 when dragging right widens the panel, -1 when dragging left does. */
const sign = () => (props.side === 'left' ? 1 : -1);

function onPointerDown(event: PointerEvent): void {
  if (event.button !== 0) {
    return;
  }
  drag = { pointerId: event.pointerId, startX: event.clientX, startWidth: props.width };
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}

function onPointerMove(event: PointerEvent): void {
  if (drag && event.pointerId === drag.pointerId) {
    emit('resize', drag.startWidth + sign() * (event.clientX - drag.startX));
  }
}

function onPointerUp(event: PointerEvent): void {
  if (drag && event.pointerId === drag.pointerId) {
    drag = null;
  }
}

function onKeydown(event: KeyboardEvent): void {
  const step = (event.shiftKey ? BIG_STEP : STEP) * sign();
  const keys: Record<string, () => void> = {
    ArrowLeft: () => emit('resize', props.width - step),
    ArrowRight: () => emit('resize', props.width + step),
    Home: () => emit('resize', props.limits.min),
    End: () => emit('resize', props.limits.max),
    Enter: () => emit('resize', props.limits.initial),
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
    :aria-label="label"
    :aria-valuenow="width"
    :aria-valuemin="limits.min"
    :aria-valuemax="limits.max"
    tabindex="0"
    title="Drag to resize; double-click to reset"
    class="relative z-(--layer-raised) -mx-0.5 w-1 shrink-0 cursor-col-resize outline-none hover:bg-accent focus-visible:bg-accent"
    @pointerdown="onPointerDown"
    @pointermove="onPointerMove"
    @pointerup="onPointerUp"
    @pointercancel="onPointerUp"
    @dblclick="emit('resize', limits.initial)"
    @keydown="onKeydown"
  />
</template>
