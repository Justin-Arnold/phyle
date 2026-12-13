<script setup vapor lang="ts">
import {
  SelectContent,
  SelectItem,
  SelectItemIndicator,
  SelectItemText,
  SelectPortal,
  SelectRoot,
  SelectTrigger,
  SelectValue,
  SelectViewport,
} from 'reka-ui/vapor';

// A drop-down list of choices. A value that matches none shows the placeholder.
defineProps<{
  id: string;
  modelValue: string;
  options: readonly { readonly value: string; readonly label: string }[];
  placeholder?: string;
  labelledby?: string;
  describedby?: string;
}>();
const emit = defineEmits<{ 'update:modelValue': [value: string] }>();
</script>

<!--
  The list opens on the toast layer, the one above dialogs. A style given to
  SelectContent would replace the pointer-events Reka sets on it inside a
  dialog, so the layer has to come from a class.
-->
<template>
  <SelectRoot
    :model-value="modelValue"
    @update:model-value="(value: unknown) => emit('update:modelValue', String(value))"
  >
    <SelectTrigger
      :id="id"
      :aria-labelledby="labelledby"
      :aria-describedby="describedby"
      class="flex h-7 w-56 shrink-0 items-center justify-between gap-2 rounded-sm border border-line bg-bg px-2 text-sm text-fg outline-none hover:border-line-strong focus-visible:border-accent data-placeholder:text-fg-muted"
    >
      <span class="truncate"><SelectValue :placeholder="placeholder" /></span>
      <span
        aria-hidden="true"
        class="text-fg-faint"
      >▾</span>
    </SelectTrigger>
    <SelectPortal>
      <SelectContent
        position="popper"
        :side-offset="4"
        class="z-(--layer-toast) max-h-(--reka-select-content-available-height) min-w-(--reka-select-trigger-width) overflow-hidden rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay"
      >
        <SelectViewport>
          <SelectItem
            v-for="option in options"
            :key="option.value"
            :value="option.value"
            class="flex h-7 cursor-default items-center gap-2 rounded-sm px-2 outline-none select-none data-highlighted:bg-selection"
          >
            <span class="w-3 text-accent"><SelectItemIndicator>•</SelectItemIndicator></span>
            <SelectItemText>{{ option.label }}</SelectItemText>
          </SelectItem>
        </SelectViewport>
      </SelectContent>
    </SelectPortal>
  </SelectRoot>
</template>
