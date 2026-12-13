<script setup vapor lang="ts">
import { ICONS, type IconName } from '@/model/icons';
import IconButton from '../IconButton.vue';

defineProps<{
  title: string;
  /** A small icon button beside the title, such as + or ×, shown while the section is pointed at or focused. */
  actionIcon?: IconName;
  /** What the action does, for its tooltip and its name. */
  actionLabel?: string;
}>();
const emit = defineEmits<{ action: [] }>();
</script>

<template>
  <section
    class="group/section flex flex-col gap-px"
    :aria-label="title"
  >
    <header class="flex h-7 items-center pl-2 text-xs font-medium text-fg-faint">
      <h2 class="min-w-0 flex-1 truncate">
        {{ title }}
      </h2>
      <span
        v-if="actionIcon && actionLabel"
        class="opacity-0 group-focus-within/section:opacity-100 group-hover/section:opacity-100"
      >
        <IconButton
          :icon="ICONS[actionIcon]"
          :label="actionLabel"
          small
          @press="emit('action')"
        />
      </span>
    </header>
    <slot />
  </section>
</template>
