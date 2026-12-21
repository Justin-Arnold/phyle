<script setup vapor lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { DialogDescription, DialogTitle, ListboxContent, ListboxItem, ListboxRoot } from 'reka-ui/vapor';
import AppIcon from './AppIcon.vue';
import type { OpenWithReply, OpenWithRequest } from '@/stores/dialogs';

const props = defineProps<{ request: OpenWithRequest }>();
const emit = defineEmits<{ answer: [reply: OpenWithReply | null] }>();

const chosen = ref<string | undefined>(undefined);
const remember = ref(false);
const expanded = ref(false);

/** The app picked at first: the one remembered for this type, else the system's default, else the first. */
function firstChoice(): string | undefined {
  return props.request.choices.apps[0]?.id;
}

watch(
  () => props.request,
  () => {
    expanded.value = false;
    chosen.value = firstChoice();
    const { fileType, rememberedAppId, systemDefaultAppId } = props.request.choices;
    remember.value = Boolean(fileType.key) && !rememberedAppId && !systemDefaultAppId;
  },
  { immediate: true },
);

const apps = computed(() => {
  const choices = props.request.choices;
  return expanded.value ? [...choices.apps, ...choices.otherApps] : choices.apps;
});

function toggleOthers(): void {
  expanded.value = !expanded.value;
  if (!apps.value.some((app) => app.id === chosen.value)) {
    chosen.value = firstChoice();
  }
}
const fileType = computed(() => props.request.choices.fileType.label);

function open(): void {
  if (chosen.value && apps.value.some((app) => app.id === chosen.value)) {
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
          <AppIcon :id="app.id" />
          <span class="min-w-0 flex-1">
            <span class="block truncate">{{ app.name }}</span>
          </span>
          <span
            v-if="app.isRememberedDefault"
            class="shrink-0 text-xs text-fg-muted"
          >Phyle default</span>
          <span
            v-else-if="app.isSystemDefault"
            class="shrink-0 text-xs text-fg-muted"
          >System default</span>
        </ListboxItem>
        <p
          v-if="apps.length === 0"
          class="px-2 py-3 text-sm text-fg-faint"
        >
          No recommended apps found.
        </p>
      </ListboxContent>
    </ListboxRoot>
    <button
      v-if="request.choices.otherApps.length"
      type="button"
      :aria-expanded="expanded"
      class="mt-2 rounded-sm px-1 py-0.5 text-sm text-accent hover:underline focus-visible:outline-accent"
      @click="toggleOthers"
    >
      {{ expanded ? 'Hide other apps' : 'Show other apps' }}
    </button>
    <label
      v-if="request.choices.fileType.key"
      class="mt-3 flex items-center gap-2 text-sm text-fg"
    >
      <input
        v-model="remember"
        type="checkbox"
        class="accent-accent"
      >
      Always use this app for {{ fileType }}
    </label>
    <button
      v-if="request.choices.hasSavedDefault"
      type="button"
      class="mt-2 rounded-sm px-1 py-0.5 text-sm text-accent hover:underline focus-visible:outline-accent"
      @click="emit('answer', { kind: 'reset' })"
    >
      Reset to system default
    </button>
    <div class="mt-4 flex flex-wrap justify-end gap-2">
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
