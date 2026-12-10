<script setup vapor lang="ts">
import { computed, nextTick, reactive, ref, shallowRef, watch } from 'vue';
import {
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
  TabsContent,
  TabsList,
  TabsRoot,
  TabsTrigger,
} from 'reka-ui/vapor';
import { commands, type Identities_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import {
  defaultName,
  emptyValues,
  formProblems,
  keyType,
  PROVIDERS,
  readAddress,
  shortFingerprint,
  shownFields,
  splitServer,
  type FieldKey,
  type FieldSpec,
  type Problems,
  type ProviderId,
  type ProviderSpec,
} from '@/model/remoteForm';
import { useRemoteDialog } from '@/stores/remoteDialog';
import { useWorkspace } from '@/stores/workspace';

const dialog = useRemoteDialog();
const provider = ref<ProviderId>('address');
const values = reactive(emptyValues());
const name = ref('');
const problems = ref<Problems>({});
/** Whether Connect has been pressed; from then on, problems follow the fields as they change. */
const checked = ref(false);
/** The fields whose secret a remote being edited has saved: blank, they keep it. */
const saved = shallowRef<ReadonlySet<FieldKey>>(new Set());

/** What a field with a saved secret shows while blank. */
const SAVED = 'Saved, leave blank to keep';

/** The providers offered: a remote being edited keeps its own. */
const providers = computed(() => {
  const edited = dialog.editing;
  return edited === null ? PROVIDERS : PROVIDERS.filter((spec) => spec.id === edited.provider);
});

/** Starts the form afresh, with the address and name the dialog was opened with, or the settings of the remote being edited. */
function reset(): void {
  const edited = dialog.editing;
  Object.assign(values, emptyValues(), edited === null ? { address: dialog.address } : edited.values);
  provider.value = edited === null ? 'address' : edited.provider;
  saved.value = edited === null ? new Set() : edited.saved;
  name.value = dialog.name;
  problems.value = {};
  checked.value = false;
}

watch(() => dialog.openings, reset, { immediate: true });

// What was typed, passwords included, goes as soon as the dialog closes.
watch(
  () => dialog.isOpen,
  (open) => {
    if (!open) {
      Object.assign(values, emptyValues());
      name.value = '';
    }
  },
);

watch(
  [provider, values],
  () => {
    if (checked.value) {
      problems.value = formProblems(provider.value, values, saved.value);
    }
  },
  { deep: true },
);

const suggestedName = computed(() => defaultName(provider.value, values));

/** The SSH keys on this computer, for SFTP's key file and agent key; null until read. */
const sshKeys = shallowRef<Identities_Serialize | null>(null);
const readingKeys = ref(false);
const home = computed(() => useWorkspace().home);
let keysRequest = 0;
let keysTimer: ReturnType<typeof setTimeout> | null = null;

/** Reads the keys for the server typed: its SSH settings can name the agent. */
async function readKeys(): Promise<void> {
  const request = ++keysRequest;
  readingKeys.value = true;
  try {
    const host = splitServer(values.host)?.host ?? '';
    const keys = await call(commands.sshIdentities(host));
    if (request === keysRequest) {
      sshKeys.value = keys;
    }
  } catch (failure) {
    if (request === keysRequest) {
      sshKeys.value = { agent: [], agentError: failure instanceof Error ? failure.message : String(failure), files: [] };
    }
  } finally {
    if (request === keysRequest) {
      readingKeys.value = false;
    }
  }
}

// The keys are read when a key file or agent key is to be chosen, and again
// a moment after the server changes.
watch(
  () => [dialog.isOpen, provider.value, values.signIn] as const,
  ([open, chosen, signIn]) => {
    if (open && chosen === 'sftp' && (signIn === 'key' || signIn === 'agent') && sshKeys.value === null) {
      void readKeys();
    }
  },
);
watch(
  () => values.host,
  () => {
    if (keysTimer !== null) {
      clearTimeout(keysTimer);
    }
    keysTimer = setTimeout(() => {
      keysTimer = null;
      if (dialog.isOpen && provider.value === 'sftp' && (values.signIn === 'key' || values.signIn === 'agent')) {
        void readKeys();
      }
    }, 400);
  },
);
watch(
  () => dialog.openings,
  () => {
    sshKeys.value = null;
  },
);

/** The fields to show for a provider, as what's chosen so far allows. */
const fieldsOf = (spec: ProviderSpec) => shownFields(spec, values, sshKeys.value, home.value, saved.value);

/** A key file found, as the key file field suggests it. */
function keyFileLabel(file: Identities_Serialize['files'][number]): string {
  const kind = file.algorithm ? keyType(file.algorithm) : 'Key';
  const notes = [file.comment, file.publicOnly ? 'signs through the agent' : '', file.encrypted ? 'needs its passphrase' : ''].filter(Boolean);
  return notes.length > 0 ? `${kind} · ${notes.join(' · ')}` : kind;
}

/** What's said under the agent key field. */
const agentNote = computed(() => {
  if (readingKeys.value && sshKeys.value === null) {
    return 'Reading the SSH agent’s keys…';
  }
  const keys = sshKeys.value;
  if (keys?.agentError) {
    return keys.agentError;
  }
  return keys !== null && keys.agent.length === 0 ? 'The SSH agent holds no keys.' : 'Only this key is offered, so the server doesn’t run out of tries.';
});

/**
 * Picks a provider. Leaving Server Address for the provider its address
 * names fills that provider's fields from the address.
 */
function choose(next: unknown): void {
  if (typeof next !== 'string' || !PROVIDERS.some((spec) => spec.id === next)) {
    return;
  }
  const chosen = next as ProviderId;
  if (provider.value === 'address' && chosen !== 'address') {
    const reading = readAddress(values.address);
    if (reading.ok && reading.provider === chosen) {
      const typed = { username: values.username, password: values.password };
      Object.assign(values, reading.values);
      if (typed.username.trim() !== '') {
        values.username = typed.username;
      }
      if (typed.password.trim() !== '') {
        values.password = typed.password;
        values.signIn = 'password';
      }
    }
  }
  provider.value = chosen;
}

const idOf = (owner: ProviderId, key: FieldKey | 'name') => `remote-${owner}-${key}`;

/** Fields that take a whole row; the rest sit two to a row. */
const WIDE: ReadonlySet<FieldKey> = new Set(['address', 'host', 'url', 'endpoint', 'keyFile', 'agentKey', 'secure']);

/** What's said under a field when it has no problem. */
const hintOf = (spec: FieldSpec) => (spec.kind === 'agent-key' ? agentNote.value : spec.hint);

/** The id of the text under a field, its problem or else its hint, for aria-describedby. */
function describedBy(owner: ProviderId, spec: FieldSpec): string | undefined {
  if (problems.value[spec.key]) {
    return `${idOf(owner, spec.key)}-problem`;
  }
  return hintOf(spec) ? `${idOf(owner, spec.key)}-hint` : undefined;
}

function focusFirstProblem(): void {
  void nextTick(() => {
    document.querySelector<HTMLElement>('[data-remote-dialog] [aria-invalid=true]')?.focus();
  });
}

async function connect(): Promise<void> {
  if (dialog.connecting) {
    return;
  }
  checked.value = true;
  const found = formProblems(provider.value, values, saved.value);
  problems.value = found;
  if (Object.keys(found).length > 0) {
    focusFirstProblem();
    return;
  }
  const more = await dialog.connect(provider.value, { ...values }, name.value);
  if (Object.keys(more).length > 0) {
    problems.value = more;
    focusFirstProblem();
  }
}

function onOpenChange(open: boolean): void {
  if (!open) {
    dialog.close();
  }
}

// The first field of the provider takes focus, ready for typing an address.
function onOpenAutoFocus(event: Event): void {
  event.preventDefault();
  document.querySelector<HTMLElement>('[data-remote-dialog] [role=tabpanel] input')?.focus();
}

const title = computed(() => (dialog.editing === null ? 'Connect to Server' : `Edit “${dialog.editing.settings.name}”`));
const description = computed(() =>
  dialog.editing === null
    ? 'Phyle checks the connection, then keeps the server in the sidebar. Passwords and keys go to the system keyring.'
    : 'Phyle checks the new settings before saving them. A new name alone is saved at once.',
);
const submitLabel = computed(() => {
  if (dialog.editing === null) {
    return dialog.connecting ? 'Connecting…' : 'Connect';
  }
  return dialog.connecting ? 'Saving…' : 'Save';
});

const input =
  'h-8 w-full rounded-sm border bg-bg px-2 text-base text-fg outline-none placeholder:text-fg-faint focus:border-accent';
const tab =
  'flex w-full flex-col items-start rounded-sm px-2 py-1 text-left outline-none hover:bg-elevated focus-visible:outline-1 focus-visible:outline-accent aria-selected:bg-selection';
const button = 'h-7 rounded-md border border-line px-3 text-sm text-fg outline-none focus-visible:border-accent';
const primary =
  'h-7 rounded-md bg-accent px-3 text-sm text-on-accent outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-fg disabled:opacity-50';
</script>

<template>
  <DialogRoot
    :open="dialog.isOpen"
    @update:open="onOpenChange"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/70" />
      <DialogContent
        class="fixed top-1/2 left-1/2 z-(--layer-dialog) w-168 -translate-x-1/2 -translate-y-1/2 rounded-lg border border-line bg-overlay p-4 shadow-overlay outline-none"
        @open-auto-focus="onOpenAutoFocus"
      >
        <form
          data-remote-dialog
          novalidate
          @submit.prevent="connect"
        >
          <DialogTitle class="text-md font-semibold text-fg">
            {{ title }}
          </DialogTitle>
          <DialogDescription class="mt-1 text-sm text-fg-muted">
            {{ description }}
          </DialogDescription>
          <TabsRoot
            :model-value="provider"
            orientation="vertical"
            class="mt-3 flex gap-4"
            @update:model-value="choose"
          >
            <TabsList
              class="flex w-44 shrink-0 flex-col gap-1 border-r border-line pr-2"
              aria-label="Provider"
            >
              <TabsTrigger
                v-for="spec in providers"
                :key="spec.id"
                :value="spec.id"
                :class="tab"
              >
                <span class="text-sm text-fg">{{ spec.label }}</span>
                <span class="text-xs text-fg-faint">{{ spec.detail }}</span>
              </TabsTrigger>
            </TabsList>
            <div class="flex min-w-0 flex-1 flex-col">
              <TabsContent
                v-for="spec in providers"
                :key="spec.id"
                :value="spec.id"
                class="grid grid-cols-2 content-start gap-x-3 gap-y-2 outline-none"
              >
                <div
                  v-for="field in fieldsOf(spec)"
                  :key="field.key"
                  :class="WIDE.has(field.key) ? 'col-span-2' : ''"
                >
                  <label
                    v-if="field.kind === 'switch'"
                    class="flex h-8 items-center gap-2 text-sm text-fg"
                  >
                    <input
                      type="checkbox"
                      class="accent-accent"
                      :checked="values[field.key] === 'true'"
                      @change="values[field.key] = ($event.target as HTMLInputElement).checked ? 'true' : ''"
                    >
                    {{ field.label }}
                  </label>
                  <template v-else>
                    <label
                      :for="idOf(spec.id, field.key)"
                      class="mb-1 block text-sm text-fg-muted"
                    >
                      {{ field.label }}<span
                        v-if="!field.required && field.kind !== 'choice'"
                        class="text-fg-faint"
                      > (optional)</span>
                    </label>
                    <input
                      v-if="field.kind === 'secret'"
                      :id="idOf(spec.id, field.key)"
                      v-model="values[field.key]"
                      type="password"
                      autocomplete="off"
                      spellcheck="false"
                      :placeholder="saved.has(field.key) ? SAVED : undefined"
                      :class="[input, problems[field.key] ? 'border-danger' : 'border-line']"
                      :aria-invalid="problems[field.key] ? 'true' : undefined"
                      :aria-describedby="describedBy(spec.id, field)"
                    >
                    <select
                      v-else-if="field.kind === 'choice'"
                      :id="idOf(spec.id, field.key)"
                      v-model="values[field.key]"
                      :class="[input, 'border-line']"
                    >
                      <option
                        v-for="choice in field.choices"
                        :key="choice.value"
                        :value="choice.value"
                      >
                        {{ choice.label }}
                      </option>
                    </select>
                    <select
                      v-else-if="field.kind === 'agent-key'"
                      :id="idOf(spec.id, field.key)"
                      v-model="values[field.key]"
                      :class="[input, problems[field.key] ? 'border-danger' : 'border-line']"
                      :aria-invalid="problems[field.key] ? 'true' : undefined"
                      :aria-describedby="describedBy(spec.id, field)"
                    >
                      <option value="">
                        Choose a key
                      </option>
                      <option
                        v-for="key in sshKeys?.agent ?? []"
                        :key="key.fingerprint"
                        :value="key.fingerprint"
                      >
                        {{ key.comment || 'No comment' }} · {{ keyType(key.algorithm) }} · {{ shortFingerprint(key.fingerprint) }}
                      </option>
                    </select>
                    <template v-else-if="field.kind === 'key-file'">
                      <input
                        :id="idOf(spec.id, field.key)"
                        v-model="values[field.key]"
                        type="text"
                        autocomplete="off"
                        autocapitalize="off"
                        spellcheck="false"
                        :list="`${idOf(spec.id, field.key)}-found`"
                        :placeholder="saved.has(field.key) ? SAVED : field.placeholder"
                        :class="[input, problems[field.key] ? 'border-danger' : 'border-line']"
                        :aria-invalid="problems[field.key] ? 'true' : undefined"
                        :aria-describedby="describedBy(spec.id, field)"
                      >
                      <datalist :id="`${idOf(spec.id, field.key)}-found`">
                        <option
                          v-for="file in sshKeys?.files ?? []"
                          :key="file.path"
                          :value="file.path"
                          :label="keyFileLabel(file)"
                        />
                      </datalist>
                    </template>
                    <input
                      v-else-if="field.kind === 'port'"
                      :id="idOf(spec.id, field.key)"
                      v-model="values[field.key]"
                      type="text"
                      inputmode="numeric"
                      autocomplete="off"
                      :placeholder="field.placeholder"
                      :class="[input, problems[field.key] ? 'border-danger' : 'border-line']"
                      :aria-invalid="problems[field.key] ? 'true' : undefined"
                      :aria-describedby="describedBy(spec.id, field)"
                    >
                    <input
                      v-else
                      :id="idOf(spec.id, field.key)"
                      v-model="values[field.key]"
                      type="text"
                      autocomplete="off"
                      autocapitalize="off"
                      spellcheck="false"
                      :placeholder="field.placeholder"
                      :class="[input, problems[field.key] ? 'border-danger' : 'border-line']"
                      :aria-invalid="problems[field.key] ? 'true' : undefined"
                      :aria-describedby="describedBy(spec.id, field)"
                    >
                    <p
                      v-if="problems[field.key]"
                      :id="`${idOf(spec.id, field.key)}-problem`"
                      class="mt-1 text-xs text-danger"
                    >
                      {{ problems[field.key] }}
                    </p>
                    <p
                      v-else-if="hintOf(field)"
                      :id="`${idOf(spec.id, field.key)}-hint`"
                      class="mt-1 text-xs text-fg-faint"
                    >
                      {{ hintOf(field) }}
                    </p>
                  </template>
                </div>
              </TabsContent>
              <div class="mt-3 border-t border-line pt-3">
                <label
                  for="remote-name"
                  class="mb-1 block text-sm text-fg-muted"
                >
                  Name in the sidebar
                </label>
                <input
                  id="remote-name"
                  v-model="name"
                  type="text"
                  autocomplete="off"
                  spellcheck="false"
                  :placeholder="suggestedName || 'Named after the server'"
                  :class="[input, problems.name ? 'border-danger' : 'border-line']"
                  :aria-invalid="problems.name ? 'true' : undefined"
                  :aria-describedby="problems.name ? 'remote-name-problem' : undefined"
                >
                <p
                  v-if="problems.name"
                  id="remote-name-problem"
                  class="mt-1 text-xs text-danger"
                >
                  {{ problems.name }}
                </p>
              </div>
            </div>
          </TabsRoot>
          <p
            v-if="dialog.failure"
            role="alert"
            class="mt-3 rounded-sm border border-danger px-2 py-1 text-sm text-danger"
          >
            {{ dialog.failure }}
          </p>
          <div class="mt-4 flex justify-end gap-2">
            <button
              type="button"
              :class="button"
              @click="dialog.close()"
            >
              Cancel
            </button>
            <button
              type="submit"
              :class="primary"
              :disabled="dialog.connecting"
            >
              {{ submitLabel }}
            </button>
          </div>
        </form>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
