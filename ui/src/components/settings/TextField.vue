<script setup vapor lang="ts">
import { computed } from 'vue';

// A labelled text field, with its problem and its hint under it.
const props = defineProps<{
  id: string;
  label: string;
  modelValue: string;
  hint?: string;
  /** What's wrong with the value, shown under the field, which it marks invalid. */
  error?: string;
  placeholder?: string;
  /** Shows the value in the monospace font, for commands. */
  mono?: boolean;
  maxlength?: number;
}>();
const emit = defineEmits<{ 'update:modelValue': [value: string]; blur: [] }>();

const describedBy = computed(
  () => [props.error ? `${props.id}-error` : '', props.hint ? `${props.id}-hint` : ''].filter(Boolean).join(' ') || undefined,
);

function onInput(event: Event): void {
  emit('update:modelValue', (event.target as HTMLInputElement).value);
}
</script>

<template>
  <div class="flex min-w-0 flex-col gap-1">
    <label
      :for="id"
      class="text-sm text-fg"
    >{{ label }}</label>
    <input
      :id="id"
      :value="modelValue"
      type="text"
      autocomplete="off"
      spellcheck="false"
      :placeholder="placeholder"
      :maxlength="maxlength"
      :aria-invalid="error ? true : undefined"
      :aria-describedby="describedBy"
      class="h-8 w-full rounded-sm border border-line bg-bg px-2 text-fg outline-none placeholder:text-fg-faint focus:border-accent aria-invalid:border-danger"
      :class="mono ? 'font-mono text-sm' : 'text-base'"
      @input="onInput"
      @blur="emit('blur')"
    >
    <p
      v-if="error"
      :id="`${id}-error`"
      class="text-xs text-danger"
    >
      {{ error }}
    </p>
    <p
      v-if="hint"
      :id="`${id}-hint`"
      class="text-xs text-fg-muted"
    >
      {{ hint }}
    </p>
  </div>
</template>
