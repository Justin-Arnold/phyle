<script setup vapor lang="ts">
// One setting: its label and hint, with its control beside them or, when
// stacked, below. The label is `<id>-label` and the hint `<id>-hint`, for the
// control's aria-labelledby and aria-describedby.
defineProps<{ id: string; label: string; hint?: string; stacked?: boolean }>();
</script>

<template>
  <div
    class="py-3"
    :class="stacked ? 'flex flex-col gap-2' : 'flex items-center justify-between gap-6'"
  >
    <div class="min-w-0">
      <label
        :id="`${id}-label`"
        :for="id"
        class="block text-sm text-fg"
      >{{ label }}</label>
      <p
        v-if="hint"
        :id="`${id}-hint`"
        class="mt-0.5 text-xs text-fg-muted"
      >
        {{ hint }}
      </p>
    </div>
    <slot />
  </div>
</template>
