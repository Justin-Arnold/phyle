<script setup vapor lang="ts">
import type { Settings } from '@/model/settings';
import type { WindowButton } from '@/model/windowButtons';

// Only the real title bar supplies the window and control hover groups.
// In Appearance the same artwork is inert, even under the pointer.
defineProps<{
  button: WindowButton;
  variant: Settings['windowButtonStyle'];
  maximized?: boolean;
}>();

const lights = {
  close: 'bg-window-close',
  minimize: 'bg-window-minimize',
  maximize: 'bg-window-maximize',
};
</script>

<template>
  <span
    class="grid place-items-center"
    :class="{
      'size-5': variant === 'macos',
      'size-6 rounded-full bg-line text-fg group-hover/control:bg-line-strong': variant === 'gnome',
      'h-11 w-11.5 text-fg': variant === 'windows',
      'group-hover/control:bg-window-close': variant === 'windows' && button === 'close',
      'group-hover/control:bg-line': variant === 'windows' && button !== 'close',
    }"
    aria-hidden="true"
  >
    <span
      v-if="variant === 'macos'"
      class="grid size-3 place-items-center rounded-full text-window-symbol"
      :class="lights[button]"
    >
      <svg
        viewBox="0 0 12 12"
        class="size-3 opacity-0 transition-opacity group-hover/window:opacity-100 group-has-focus-visible/window:opacity-100"
        fill="none"
        stroke="currentColor"
        stroke-width="1.2"
        stroke-linecap="round"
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
    <svg
      v-else
      viewBox="0 0 12 12"
      class="size-3"
      fill="none"
      stroke="currentColor"
      :stroke-width="variant === 'gnome' ? 1.7 : 1"
      :stroke-linecap="variant === 'gnome' ? 'round' : 'butt'"
    >
      <path
        v-if="button === 'close'"
        :d="variant === 'gnome' ? 'M2 2l8 8M10 2l-8 8' : 'M1 1l10 10M11 1L1 11'"
      />
      <path
        v-else-if="button === 'minimize'"
        :d="variant === 'gnome' ? 'M2 9h8' : 'M1 6.5h10'"
      />
      <path
        v-else-if="maximized"
        d="M1.5 3.5h7v7h-7zM3.5 3.5v-2h7v7h-2"
      />
      <path
        v-else
        :d="variant === 'gnome' ? 'M2 2h8v8H2Z' : 'M1.5 1.5h9v9h-9Z'"
      />
    </svg>
  </span>
</template>
