<script setup vapor lang="ts">
import { computed, nextTick, ref, useTemplateRef, watch } from 'vue';
import {
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
} from 'reka-ui/vapor';
import { formatPath } from '@/model/format';
import { keyType } from '@/model/remoteForm';
import { useDialogs, type ConflictReply, type HostKeyRequest, type OpenWithReply } from '@/stores/dialogs';
import ConflictView from './ConflictView.vue';
import OpenWithView from './OpenWithView.vue';

const dialogs = useDialogs();
const text = ref('');
const promptProblem = ref<string>();
let suggestion: AbortController | undefined;

function onEdit(): void {
  suggestion?.abort();
  promptProblem.value = undefined;
}
const field = useTemplateRef<HTMLInputElement>('field');
/** What's typed into each of a server's questions, in order. */
const replies = ref<string[]>([]);
const form = useTemplateRef<HTMLFormElement>('form');

const request = computed(() => dialogs.current);
const open = computed(() => request.value !== null);
const reviewSize = 50;
const reviewLimit = ref(reviewSize);
const paths = computed(() => request.value?.kind === 'confirm' ? request.value.paths : undefined);

/** A server as `ssh` names it: its port only when it isn't 22. */
function serverName(key: HostKeyRequest): string {
  const host = key.host.includes(':') ? `[${key.host}]` : key.host;
  return key.port === 22 ? key.host : `${host}:${key.port}`;
}

/** The title, description and confirm button of the dialogs drawn as a simple form. */
const words = computed(() => {
  const current = request.value;
  if (current === null || current.kind === 'conflict' || current.kind === 'open-with') {
    return null;
  }
  if (current.kind === 'host-key') {
    return {
      title: 'Trust this server?',
      description: `Phyle hasn’t connected to ${serverName(current)} before. Its ${keyType(current.algorithm)} key is:`,
      confirmLabel: 'Trust and connect',
    };
  }
  if (current.kind === 'sign-in') {
    const said = [current.name, current.instruction].map((each) => each.trim()).filter((each) => each !== '');
    return {
      title: `Sign in to ${current.remote}`,
      description: said.length > 0 ? said.join(' — ') : 'The server asks for more to sign in.',
      confirmLabel: 'Sign in',
    };
  }
  return {
    title: current.title,
    description: current.description,
    confirmLabel: current.kind === 'choice' ? '' : current.confirmLabel,
  };
});

// A prompt starts with its value, and that's what's typed over. A password
// field always starts empty, and what was typed goes once it's answered.
watch(request, (next, _previous, cleanup) => {
  reviewLimit.value = reviewSize;
  promptProblem.value = next?.kind === 'prompt' ? next.problem : undefined;
  text.value = next?.kind === 'prompt' ? next.value : '';
  replies.value = next?.kind === 'sign-in' ? next.prompts.map(() => '') : [];
  if (next?.kind === 'prompt' && next.suggest) {
    const check = new AbortController();
    suggestion = check;
    cleanup(() => check.abort());
    void next.suggest(check.signal).then(async (name) => {
      if (!name || check.signal.aborted || request.value !== next || text.value === name) {
        return;
      }
      text.value = name;
      await nextTick();
      if (!check.signal.aborted && request.value === next) {
        field.value?.select();
      }
    });
  }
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
  if (current?.kind === 'confirm' && current.paths?.length) {
    event.preventDefault();
    form.value?.querySelector<HTMLButtonElement>('[data-cancel]')?.focus();
    return;
  }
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
    const selected = list?.querySelector<HTMLElement>('[aria-selected=true]');
    (selected ?? document.querySelector<HTMLInputElement>('[data-open-with-search]'))?.focus();
    return;
  }
  if (current?.kind === 'sign-in') {
    // The first question takes focus.
    event.preventDefault();
    form.value?.querySelector<HTMLInputElement>('input')?.focus();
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
      const [start, end] = current.selection ?? [0, text.value.length];
      input.setSelectionRange(start, end);
    }
  }
}

function submit(): void {
  const current = request.value;
  if (current?.kind === 'prompt') {
    const problem = current.validate?.(text.value);
    if (problem) {
      promptProblem.value = problem;
      field.value?.focus();
      return;
    }
    dialogs.answer(text.value.trim() === '' ? null : text.value);
  } else if (current?.kind === 'password') {
    const typed = text.value;
    text.value = '';
    if (typed !== '') {
      dialogs.answer(typed);
    }
  } else if (current?.kind === 'sign-in') {
    // An empty answer is still an answer: some servers ask only for Enter.
    const typed = replies.value;
    replies.value = [];
    dialogs.answer(typed);
  } else if (current?.kind === 'confirm' || current?.kind === 'host-key') {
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
      <DialogOverlay class="fixed inset-0 z-(--layer-prompt) bg-bg/70" />
      <DialogContent
        v-if="request"
        class="fixed top-1/2 left-1/2 z-(--layer-prompt) -translate-x-1/2 -translate-y-1/2 rounded-lg border border-line bg-overlay p-4 shadow-overlay outline-none"
        :class="request.kind === 'conflict' ? 'w-136' : request.kind === 'open-with' ? 'max-h-screen w-112 max-w-full overflow-y-auto' : request.kind === 'host-key' ? 'w-112' : 'w-96'"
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
          v-else-if="words"
          ref="form"
          @submit.prevent="submit"
        >
          <DialogTitle class="text-md font-semibold wrap-anywhere text-fg">
            {{ words.title }}
          </DialogTitle>
          <div
            v-if="words.description"
            class="mt-2 max-h-72 overflow-y-auto text-sm wrap-anywhere text-fg-muted"
          >
            <DialogDescription>{{ words.description }}</DialogDescription>
            <ul
              v-if="paths?.length"
              class="mt-2 divide-y divide-line font-mono text-fg"
              aria-label="Selected paths"
              dir="ltr"
              tabindex="0"
            >
              <li
                v-for="path in paths.slice(0, reviewLimit)"
                :key="path"
                class="py-1"
              >
                {{ formatPath(path) }}
              </li>
            </ul>
            <button
              v-if="paths && paths.length > reviewLimit"
              type="button"
              :class="button"
              @click="reviewLimit += reviewSize"
            >
              Show more ({{ paths.length - reviewLimit }} remaining)
            </button>
          </div>
          <template v-if="request.kind === 'host-key'">
            <p
              class="mt-2 rounded-sm border border-line bg-bg px-2 py-1 font-mono text-sm break-all text-fg select-text"
              data-host-key-fingerprint
            >
              {{ request.fingerprint }}
            </p>
            <p class="mt-2 text-sm text-fg-muted">
              Trust it only if that’s the server’s key. Phyle adds it to ~/.ssh/known_hosts, where ssh trusts it too.
            </p>
          </template>
          <template v-if="request.kind === 'sign-in'">
            <label
              v-for="(question, index) in request.prompts"
              :key="index"
              class="mt-3 block text-sm text-fg"
              data-sign-in-question
            >
              {{ question.text.trim() || 'Answer' }}
              <input
                v-model="replies[index]"
                :type="question.echo ? 'text' : 'password'"
                autocomplete="off"
                spellcheck="false"
                class="mt-1 h-8 w-full rounded-sm border border-line bg-bg px-2 text-base text-fg outline-none focus:border-accent"
              >
            </label>
          </template>
          <input
            v-else-if="request.kind === 'prompt'"
            ref="field"
            v-model="text"
            class="mt-3 h-8 w-full rounded-sm border border-line bg-bg px-2 text-base text-fg outline-none focus:border-accent"
            :aria-label="request.title"
            :aria-invalid="promptProblem ? 'true' : undefined"
            :aria-describedby="promptProblem ? 'dialog-problem' : undefined"
            @input="onEdit"
            @compositionstart="onEdit"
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
          <p
            v-if="promptProblem"
            id="dialog-problem"
            class="mt-2 text-sm wrap-anywhere text-danger"
            role="alert"
          >
            {{ promptProblem }}
          </p>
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
                data-cancel
                type="button"
                :class="button"
                @click="dialogs.cancel()"
              >
                {{ request.kind === 'confirm' ? request.cancelLabel ?? 'Cancel' : 'Cancel' }}
              </button>
              <button
                type="submit"
                :class="[primary, request.kind === 'confirm' && request.danger ? 'bg-danger' : 'bg-accent']"
              >
                {{ words.confirmLabel }}
              </button>
            </template>
          </div>
        </form>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
