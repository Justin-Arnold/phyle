<script setup vapor lang="ts">
import { SwitchRoot, SwitchThumb } from 'reka-ui/vapor';

// An on-off switch. Its id and aria attributes are passed on to the switch.
defineProps<{ modelValue: boolean }>();
const emit = defineEmits<{ 'update:modelValue': [value: boolean] }>();
</script>

<template>
  <SwitchRoot
    :model-value="modelValue"
    class="group inline-flex h-5 w-9 shrink-0 items-center rounded-full bg-line px-0.5 outline-none transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent aria-checked:bg-accent"
    @update:model-value="(value: boolean) => emit('update:modelValue', value)"
  >
    <SwitchThumb
      class="size-4 rounded-full bg-fg-muted transition-transform group-aria-checked:translate-x-4 group-aria-checked:bg-on-accent"
    />
  </SwitchRoot>
</template>
