<script setup vapor lang="ts">
import { computed, ref, watch } from 'vue';
import { DialogDescription, DialogTitle } from 'reka-ui/vapor';
import { commands } from '@/api/bindings';
import { call } from '@/api/call';
import { formatModified, formatSize } from '@/model/format';
import type { ConflictAnswer } from '@/model/transfer';
import type { ConflictItem, ConflictReply, ConflictRequest } from '@/stores/dialogs';
import { useSettings } from '@/stores/settings';

const props = defineProps<{ request: ConflictRequest }>();
const emit = defineEmits<{ answer: [reply: ConflictReply] }>();

const settings = useSettings();
const applyToAll = ref(false);
/** Where comparing the checksums has got. */
const comparison = ref<'idle' | 'comparing' | 'same' | 'different' | 'failed'>('idle');

watch(
  () => props.request,
  () => {
    applyToAll.value = false;
    comparison.value = 'idle';
  },
);

const LABELS: Record<ConflictAnswer, string> = {
  skip: 'Skip',
  'keep-both': 'Keep Both',
  replace: 'Replace',
  'if-newer': 'Replace If Newer',
  'if-older': 'Replace If Older',
  cancel: 'Cancel',
};

/** The buttons after Cancel, with Keep Both last as the default. */
const answers = computed(() => {
  const order: ConflictAnswer[] = ['skip', 'if-older', 'if-newer', 'replace', 'keep-both'];
  return order.filter((answer) => props.request.choices.includes(answer));
});
const defaultAnswer = computed(() => (props.request.choices.includes('keep-both') ? 'keep-both' : 'skip'));

function describe(item: ConflictItem): string {
  const parts = [item.type === 'folder' ? 'Folder' : 'File'];
  if (item.type === 'file' && item.size !== null) {
    parts.push(formatSize(item.size));
  }
  const date = formatModified(item.modifiedAt, settings.settings.dateFormat);
  if (date) {
    parts.push(`changed ${date}`);
  }
  return parts.join(', ');
}

/** Which side was changed later, when both times are known and differ. */
const newer = computed<'incoming' | 'existing' | 'same' | null>(() => {
  const incoming = props.request.incoming.modifiedAt;
  const existing = props.request.existing.modifiedAt;
  if (incoming === null || existing === null) {
    return null;
  }
  if (incoming === existing) {
    return 'same';
  }
  return incoming > existing ? 'incoming' : 'existing';
});

const comparisonText = computed(() => {
  switch (comparison.value) {
    case 'comparing':
      return 'Comparing SHA-256 checksums…';
    case 'same':
      return 'Both files have the same content (SHA-256).';
    case 'different':
      return 'The files’ contents differ (SHA-256).';
    case 'failed':
      return 'The checksums couldn’t be compared.';
    default:
      return '';
  }
});

async function compare(): Promise<void> {
  comparison.value = 'comparing';
  const asked = props.request;
  try {
    const pair = await call(commands.checksumCompare(asked.incoming.path, asked.existing.path));
    if (props.request === asked) {
      comparison.value = pair.equal ? 'same' : 'different';
    }
  } catch {
    if (props.request === asked) {
      comparison.value = 'failed';
    }
  }
}

function reply(answer: ConflictAnswer): void {
  emit('answer', { answer, applyToAll: applyToAll.value && answer !== 'cancel' });
}

const button = 'h-7 rounded-md border border-line px-3 text-sm text-fg outline-none focus-visible:border-accent';
const primary =
  'h-7 rounded-md px-3 text-sm text-on-accent outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-fg';
</script>

<template>
  <div>
    <DialogTitle class="text-md font-semibold text-fg">
      “{{ request.name }}” already exists
    </DialogTitle>
    <DialogDescription class="mt-1 truncate text-sm text-fg-muted">
      in {{ request.destination }}
    </DialogDescription>
    <dl class="mt-3 flex flex-col gap-1 text-sm">
      <div class="flex gap-3">
        <dt class="w-16 shrink-0 text-fg-muted">
          Existing
        </dt>
        <dd class="text-fg">
          {{ describe(request.existing) }}
          <span
            v-if="newer === 'existing'"
            class="text-fg-muted"
          >(newer)</span>
        </dd>
      </div>
      <div class="flex gap-3">
        <dt class="w-16 shrink-0 text-fg-muted">
          Incoming
        </dt>
        <dd class="text-fg">
          {{ describe(request.incoming) }}
          <span
            v-if="newer === 'incoming'"
            class="text-fg-muted"
          >(newer)</span>
          <span
            v-else-if="newer === 'same'"
            class="text-fg-muted"
          >(same time)</span>
        </dd>
      </div>
    </dl>
    <p
      v-if="request.choices.includes('keep-both')"
      class="mt-3 text-sm text-fg-muted"
    >
      Keep Both saves the incoming one as “{{ request.keepBothName }}”.
    </p>
    <div
      v-if="request.canCompare"
      class="mt-3 flex items-center gap-3 text-sm"
    >
      <button
        type="button"
        :class="button"
        :disabled="comparison === 'comparing'"
        @click="compare"
      >
        Compare Checksums
      </button>
      <span
        class="text-fg-muted"
        role="status"
      >{{ comparisonText }}</span>
    </div>
    <label
      v-if="request.others > 0"
      class="mt-3 flex items-center gap-2 text-sm text-fg"
    >
      <input
        v-model="applyToAll"
        type="checkbox"
        class="accent-accent"
      >
      Do the same for the {{ request.others === 1 ? 'other clash' : `other ${request.others} clashes` }} like this
    </label>
    <div class="mt-4 flex flex-wrap justify-end gap-2">
      <button
        type="button"
        :class="[button, 'mr-auto']"
        @click="reply('cancel')"
      >
        Cancel
      </button>
      <button
        v-for="answer in answers"
        :key="answer"
        type="button"
        :data-default-answer="answer === defaultAnswer ? '' : undefined"
        :class="answer === defaultAnswer ? [primary, 'bg-accent'] : answer === 'replace' ? [primary, 'bg-danger'] : button"
        @click="reply(answer)"
      >
        {{ LABELS[answer] }}
      </button>
    </div>
  </div>
</template>
