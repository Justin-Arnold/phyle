<script setup vapor lang="ts">
import { RadioGroupIndicator, RadioGroupItem, RadioGroupRoot } from 'reka-ui/vapor';

// Radio buttons, as a row of segments or as a list with a detail on the
// right of each. The arrow keys move between them and choose.
defineProps<{
  modelValue: string;
  options: readonly { readonly value: string; readonly label: string; readonly detail?: string }[];
  layout?: 'segments' | 'list';
  labelledby: string;
  describedby?: string;
}>();
const emit = defineEmits<{ 'update:modelValue': [value: string] }>();

const segment =
  'h-7 rounded-sm px-3 text-sm text-fg-muted outline-none hover:text-fg focus-visible:outline-1 focus-visible:outline-accent aria-checked:bg-elevated aria-checked:text-fg';
const row =
  'flex h-8 items-center gap-3 rounded-sm px-2 text-left text-sm text-fg outline-none hover:bg-bg-subtle focus-visible:outline-1 focus-visible:outline-accent aria-checked:bg-elevated';
</script>

<template>
  <RadioGroupRoot
    :model-value="modelValue"
    :aria-labelledby="labelledby"
    :aria-describedby="describedby"
    :class="layout === 'list' ? 'flex flex-col gap-0.5' : 'inline-flex shrink-0 gap-0.5 rounded-md border border-line bg-bg p-0.5'"
    @update:model-value="(value: unknown) => emit('update:modelValue', String(value))"
  >
    <RadioGroupItem
      v-for="option in options"
      :key="option.value"
      :value="option.value"
      :class="layout === 'list' ? row : segment"
    >
      <template v-if="layout === 'list'">
        <span class="flex size-4 shrink-0 items-center justify-center rounded-full border border-line-strong">
          <RadioGroupIndicator class="size-2 rounded-full bg-accent" />
        </span>
        <span class="flex-1">{{ option.label }}</span>
        <span
          v-if="option.detail"
          class="text-fg-muted"
        >{{ option.detail }}</span>
      </template>
      <template v-else>
        {{ option.label }}
      </template>
    </RadioGroupItem>
  </RadioGroupRoot>
</template>
