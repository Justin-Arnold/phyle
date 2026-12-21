<script setup vapor lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, useId, useTemplateRef } from 'vue';
import { Check, X } from 'lucide';
import { useLibrary } from '@/stores/library';
import { useNotices } from '@/stores/notices';
import IconButton from '../IconButton.vue';

const props = defineProps<{ itemId: string; name: string }>();
const emit = defineEmits<{ finish: [] }>();
const library = useLibrary();
const notices = useNotices();
const field = useTemplateRef<HTMLInputElement>('field');
const draft = ref(props.name);
const error = ref('');
const errorId = useId();
let finished = false;

onMounted(() => {
  field.value?.focus();
  field.value?.select();
});

// Removing the input can itself cause a focusout. Never submit twice or
// turn a cancelled edit into a save.
function finish(restoreFocus: boolean): void {
  finished = true;
  const row = field.value?.closest('[data-sidebar-item]');
  emit('finish');
  if (restoreFocus) {
    void nextTick(() => row?.querySelector('button')?.focus({ preventScroll: true }));
  }
}

onBeforeUnmount(() => {
  if (!finished) {
    finish(false);
  }
});

function save(leaving: boolean): void {
  if (finished || !field.value) {
    return;
  }
  const name = draft.value.trim();
  const problem = library.groupNameProblem(name, props.itemId);
  if (problem) {
    if (!leaving) {
      error.value = problem;
      field.value.focus();
      return;
    }
    notices.show(problem, 'error');
  } else if (name !== props.name) {
    void library.renameGroup(props.itemId, name);
  }
  finish(!leaving);
}

function onFocusOut(event: FocusEvent): void {
  // Switching windows leaves the same element focused in this document.
  if (document.activeElement === event.target
    || (event.relatedTarget instanceof Node && (event.currentTarget as HTMLElement).contains(event.relatedTarget))) {
    return;
  }
  save(true);
}

function onKeydown(event: KeyboardEvent): void {
  if (event.isComposing) {
    return;
  }
  if (event.key === 'Escape') {
    event.preventDefault();
    finish(true);
  } else if (event.key === 'Enter' && event.target === field.value) {
    event.preventDefault();
    save(false);
  }
}
</script>

<template>
  <div
    class="relative flex h-7 min-w-0 flex-1 items-center text-base font-normal text-fg"
    @pointerdown.stop
    @contextmenu.stop
    @keydown.stop="onKeydown"
    @focusout="onFocusOut"
  >
    <input
      ref="field"
      v-model="draft"
      type="text"
      spellcheck="false"
      autocomplete="off"
      aria-label="Rename group"
      :aria-invalid="error ? 'true' : undefined"
      :aria-describedby="error ? errorId : undefined"
      class="h-6 min-w-0 flex-1 rounded-sm border bg-bg px-1 outline-none select-text"
      :class="error ? 'border-danger' : 'border-accent'"
      @input="error = ''"
    >
    <span
      class="flex"
      @mousedown.prevent
    >
      <IconButton
        :icon="Check"
        label="Save name"
        small
        @press="save(false)"
      />
      <IconButton
        :icon="X"
        label="Cancel rename"
        small
        @press="finish(true)"
      />
    </span>
    <span
      v-if="error"
      :id="errorId"
      role="alert"
      class="pointer-events-none absolute top-full right-0 left-0 z-(--layer-popover) rounded-sm border border-line bg-overlay p-1 text-sm text-danger shadow-overlay"
    >{{ error }}</span>
  </div>
</template>
