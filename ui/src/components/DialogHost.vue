<script setup vapor lang="ts">
import { computed, ref, useTemplateRef, watch } from 'vue';
import {
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
} from 'reka-ui/vapor';
import { useDialogs, type ConflictReply, type OpenWithReply } from '@/stores/dialogs';
import ConflictView from './ConflictView.vue';
import OpenWithView from './OpenWithView.vue';

const dialogs = useDialogs();
const text = ref('');
const field = useTemplateRef<HTMLInputElement>('field');

const request = computed(() => dialogs.current);
const open = computed(() => request.value !== null);

// A prompt starts with its value, and that's what's typed over. A password
// field always starts empty, and what was typed goes once it's answered.
watch(request, (next) => {
  text.value = next?.kind === 'prompt' ? next.value : '';
});

function onOpenChange(next: boolean): void {
  if (!next) {
    dialogs.cancel();
  }
}

// A prompt focuses its field with the asked-for part selected; other dialogs
// focus their first button, which is never the destructive one.
function onOpenAutoFocus(event: Event): void {
  const current = request.value;
  if (current?.kind === 'conflict') {
    // A clash focuses its default answer, Keep Both or Skip.
    event.preventDefault();
    document.querySelector<HTMLElement>('[data-default-answer]')?.focus();
    return;
  }
  if (current?.kind === 'open-with') {
    // The list of apps takes focus, on the app picked at first.
    event.preventDefault();
    const list = document.querySelector<HTMLElement>('[data-open-with-list]');
    (list?.querySelector<HTMLElement>('[aria-selected=true]') ?? list)?.focus();
    return;
  }
  if (current?.kind !== 'prompt' && current?.kind !== 'password') {
    return;
  }
  event.preventDefault();
  const input = field.value;
  if (input) {
    input.focus();
    if (current.kind === 'prompt') {
      const [start, end] = current.selection ?? [0, current.value.length];
      input.setSelectionRange(start, end);
    }
  }
}

function submit(): void {
  const current = request.value;
  if (current?.kind === 'prompt') {
    dialogs.answer(text.value.trim() === '' ? null : text.value);
  } else if (current?.kind === 'password') {
    const typed = text.value;
    text.value = '';
    if (typed !== '') {
      dialogs.answer(typed);
    }
  } else if (current?.kind === 'confirm') {
    dialogs.answer(true);
  }
}

function onConflictAnswer(reply: ConflictReply): void {
  dialogs.answer(reply.answer === 'cancel' ? null : reply);
}

function onOpenWithAnswer(reply: OpenWithReply | null): void {
  dialogs.answer(reply);
}

const button =
  'h-7 rounded-md border border-line px-3 text-sm text-fg outline-none focus-visible:border-accent';
const primary =
  'h-7 rounded-md px-3 text-sm text-on-accent outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-fg';
</script>

<template>
  <DialogRoot
    :open="open"
    @update:open="onOpenChange"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/70" />
      <DialogContent
        v-if="request"
        class="fixed top-1/2 left-1/2 z-(--layer-dialog) -translate-x-1/2 -translate-y-1/2 rounded-lg border border-line bg-overlay p-4 shadow-overlay outline-none"
        :class="request.kind === 'conflict' ? 'w-136' : request.kind === 'open-with' ? 'w-112' : 'w-96'"
        @open-auto-focus="onOpenAutoFocus"
      >
        <ConflictView
          v-if="request.kind === 'conflict'"
          :request="request"
          @answer="onConflictAnswer"
        />
        <OpenWithView
          v-else-if="request.kind === 'open-with'"
          :request="request"
          @answer="onOpenWithAnswer"
        />
        <form
          v-else
          @submit.prevent="submit"
        >
          <DialogTitle class="text-md font-semibold text-fg">
            {{ request.title }}
          </DialogTitle>
          <DialogDescription
            v-if="request.description"
            class="mt-2 text-sm text-fg-muted"
          >
            {{ request.description }}
          </DialogDescription>
          <input
            v-if="request.kind === 'prompt'"
            ref="field"
            v-model="text"
            class="mt-3 h-8 w-full rounded-sm border border-line bg-bg px-2 text-base text-fg outline-none focus:border-accent"
            :aria-label="request.title"
          >
          <template v-else-if="request.kind === 'password'">
            <input
              ref="field"
              v-model="text"
              type="password"
              autocomplete="off"
              spellcheck="false"
              class="mt-3 h-8 w-full rounded-sm border border-line bg-bg px-2 text-base text-fg outline-none focus:border-accent"
              :aria-label="request.title"
              :aria-describedby="request.problem ? 'dialog-problem' : undefined"
            >
            <p
              v-if="request.problem"
              id="dialog-problem"
              class="mt-2 text-sm text-danger"
            >
              {{ request.problem }}
            </p>
          </template>
          <div class="mt-4 flex justify-end gap-2">
            <template v-if="request.kind === 'choice'">
              <button
                type="button"
                :class="button"
                @click="dialogs.cancel()"
              >
                Cancel
              </button>
              <button
                v-for="choice in request.choices"
                :key="choice.id"
                type="button"
                :class="[primary, choice.danger ? 'bg-danger' : 'bg-accent']"
                @click="dialogs.answer(choice.id)"
              >
                {{ choice.label }}
              </button>
            </template>
            <template v-else>
              <button
                type="button"
                :class="button"
                @click="dialogs.cancel()"
              >
                Cancel
              </button>
              <button
                type="submit"
                :class="[primary, request.kind === 'confirm' && request.danger ? 'bg-danger' : 'bg-accent']"
              >
                {{ request.confirmLabel }}
              </button>
            </template>
          </div>
        </form>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
