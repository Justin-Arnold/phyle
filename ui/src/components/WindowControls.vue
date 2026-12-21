<script setup vapor lang="ts">
import { useSession } from '@/stores/session';
import { windowActions } from '@/api/window';
import type { Settings } from '@/model/settings';
import type { WindowButton } from '@/model/windowButtons';
import WindowButtonFace from './WindowButtonFace.vue';

const props = defineProps<{
  buttons: readonly WindowButton[];
  variant: Settings['windowButtonStyle'];
  maximized: boolean;
}>();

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
      void useSession().flush().then(() => windowActions.close());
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
  <div
    class="group/window flex shrink-0 items-center"
    :class="{ 'px-2': variant === 'macos', 'gap-2.5 px-1': variant === 'gnome' }"
    role="group"
    aria-label="Window"
  >
    <button
      v-for="button in buttons"
      :key="button"
      type="button"
      class="group/control outline-none focus-visible:outline-1 focus-visible:outline-accent"
      :class="variant === 'windows' ? 'focus-visible:-outline-offset-2' : 'rounded-full'"
      :aria-label="label(button)"
      :data-button="button"
      @click="press(button)"
    >
      <WindowButtonFace
        :button="button"
        :variant="variant"
        :maximized="maximized"
      />
    </button>
  </div>
</template>
