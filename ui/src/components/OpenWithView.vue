<script setup vapor lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { DialogDescription, DialogTitle, ListboxContent, ListboxItem, ListboxRoot } from 'reka-ui/vapor';
import type { OpenWithReply, OpenWithRequest } from '@/stores/dialogs';

const props = defineProps<{ request: OpenWithRequest }>();
const emit = defineEmits<{ answer: [reply: OpenWithReply | null] }>();

const chosen = ref<string | undefined>(undefined);
const remember = ref(false);

/** The app picked at first: the one remembered for this type, else the system's default, else the first. */
function firstChoice(): string | undefined {
  const { apps, rememberedAppId, systemDefaultAppId } = props.request.choices;
  return rememberedAppId ?? systemDefaultAppId ?? apps[0]?.id;
}

watch(
  () => props.request,
  () => {
    chosen.value = firstChoice();
    // With no app for the type yet, the one picked is likely the one wanted next time too.
    remember.value = props.request.noDefault ?? false;
  },
  { immediate: true },
);

const apps = computed(() => props.request.choices.apps);
const fileType = computed(() => {
  const type = props.request.choices.fileType;
  return type.extension ? `.${type.extension} files` : type.label || type.mimeType;
});

function open(): void {
  if (chosen.value) {
    emit('answer', { kind: 'app', appId: chosen.value, remember: remember.value });
  }
}

// Enter picks the highlighted app and opens with it at once.
function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Enter' && !event.isComposing) {
    void nextTick(open);
  }
}

const button = 'h-7 rounded-md border border-line px-3 text-sm text-fg outline-none focus-visible:border-accent';
const primary =
  'h-7 rounded-md bg-accent px-3 text-sm text-on-accent outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-fg disabled:opacity-50';
</script>

<template>
  <div>
    <DialogTitle class="text-md font-semibold text-fg">
      Open “{{ request.name }}” with
    </DialogTitle>
    <DialogDescription class="mt-1 text-sm text-fg-muted">
      <template v-if="request.noDefault">
        No app is set to open {{ fileType }}. Pick one.
      </template>
      <template v-else>
        {{ request.choices.fileType.label || request.choices.fileType.mimeType }}
      </template>
    </DialogDescription>
    <!-- Replace, not toggle: Enter or a click on the app already picked keeps it picked. -->
    <ListboxRoot
      v-model="chosen"
      class="mt-3"
      selection-behavior="replace"
      highlight-on-hover
    >
      <ListboxContent
        class="max-h-72 overflow-y-auto rounded-sm border border-line bg-bg p-1"
        aria-label="Apps"
        data-open-with-list
        @keydown="onKeydown"
      >
        <ListboxItem
          v-for="app in apps"
          :key="app.id"
          :value="app.id"
          class="flex min-h-8 items-center gap-2 rounded-sm px-2 py-1 text-sm text-fg outline-none data-highlighted:bg-elevated aria-selected:bg-selection"
          @dblclick="open"
        >
          <span class="min-w-0 flex-1">
            <span class="block truncate">{{ app.name }}</span>
            <span
              v-if="app.description"
              class="block truncate text-xs text-fg-faint"
            >{{ app.description }}</span>
          </span>
          <span
            v-if="app.isRememberedDefault"
            class="shrink-0 text-xs text-fg-muted"
          >Always used</span>
          <span
            v-else-if="app.isSystemDefault"
            class="shrink-0 text-xs text-fg-muted"
          >Default</span>
        </ListboxItem>
        <p
          v-if="apps.length === 0"
          class="px-2 py-3 text-sm text-fg-faint"
        >
          No installed app says it opens this kind of file.
        </p>
      </ListboxContent>
    </ListboxRoot>
    <label class="mt-3 flex items-center gap-2 text-sm text-fg">
      <input
        v-model="remember"
        type="checkbox"
        class="accent-accent"
      >
      Always use this app for {{ fileType }}
    </label>
    <div class="mt-4 flex justify-end gap-2">
      <button
        v-if="request.canReveal"
        type="button"
        :class="[button, 'mr-auto']"
        @click="emit('answer', { kind: 'reveal' })"
      >
        Show in File Manager
      </button>
      <button
        type="button"
        :class="button"
        @click="emit('answer', null)"
      >
        Cancel
      </button>
      <button
        type="button"
        :class="primary"
        :disabled="!chosen"
        @click="open"
      >
        Open
      </button>
    </div>
  </div>
</template>
