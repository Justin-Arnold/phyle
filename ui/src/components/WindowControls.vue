<script setup vapor lang="ts">
import { windowActions } from '@/api/window';
import type { WindowButton } from '@/model/windowButtons';

const props = defineProps<{ buttons: readonly WindowButton[]; maximized: boolean }>();

// Each button's colour: close red, minimize yellow and maximize green, as on macOS.
const FILLS: Record<WindowButton, string> = {
  close: 'bg-window-close',
  minimize: 'bg-window-minimize',
  maximize: 'bg-window-maximize',
};

function label(button: WindowButton): string {
  switch (button) {
    case 'close':
      return 'Close';
    case 'minimize':
      return 'Minimize';
    case 'maximize':
      return props.maximized ? 'Restore' : 'Maximize';
  }
}

function press(button: WindowButton): void {
  switch (button) {
    case 'close':
      void windowActions.close();
      break;
    case 'minimize':
      void windowActions.minimize();
      break;
    case 'maximize':
      void windowActions.toggleMaximize();
      break;
  }
}
</script>

<template>
  <!-- Pointing at any button shows every button's symbol, as on macOS. -->
  <div
    class="group flex items-center px-2"
    role="group"
    aria-label="Window"
  >
    <button
      v-for="button in buttons"
      :key="button"
      type="button"
      class="grid size-5 place-items-center rounded-full outline-none focus-visible:outline-1 focus-visible:outline-accent"
      :aria-label="label(button)"
      :data-button="button"
      @click="press(button)"
    >
      <span
        class="grid size-3 place-items-center rounded-full text-window-symbol"
        :class="FILLS[button]"
      >
        <svg
          viewBox="0 0 12 12"
          class="size-3 opacity-0 transition-opacity group-hover:opacity-100 group-has-focus-visible:opacity-100"
          fill="none"
          stroke="currentColor"
          stroke-width="1.2"
          stroke-linecap="round"
          aria-hidden="true"
        >
          <path
            v-if="button === 'close'"
            d="M4 4l4 4M8 4l-4 4"
          />
          <path
            v-else-if="button === 'minimize'"
            d="M3.5 6h5"
          />
          <rect
            v-else
            x="3.75"
            y="3.75"
            width="4.5"
            height="4.5"
            rx="0.5"
          />
        </svg>
      </span>
    </button>
  </div>
</template>
