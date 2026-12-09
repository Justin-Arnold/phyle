<script setup vapor lang="ts">
import { computed, nextTick, reactive, ref, watch } from 'vue';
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
import {
  defaultName,
  emptyValues,
  formProblems,
  PROVIDERS,
  readAddress,
  type FieldKey,
  type FieldSpec,
  type Problems,
  type ProviderId,
} from '@/model/remoteForm';
import { useRemoteDialog } from '@/stores/remoteDialog';

const dialog = useRemoteDialog();
const provider = ref<ProviderId>('address');
const values = reactive(emptyValues());
const name = ref('');
const problems = ref<Problems>({});
/** Whether Connect has been pressed; from then on, problems follow the fields as they change. */
const checked = ref(false);

/** Starts the form afresh, with the address the dialog was opened with. */
function reset(): void {
  Object.assign(values, emptyValues(), { address: dialog.address });
  provider.value = 'address';
  name.value = '';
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
      problems.value = formProblems(provider.value, values);
    }
  },
  { deep: true },
);

const suggestedName = computed(() => defaultName(provider.value, values));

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
      }
    }
  }
  provider.value = chosen;
}

const idOf = (owner: ProviderId, key: FieldKey | 'name') => `remote-${owner}-${key}`;

/** Fields that take a whole row; the rest sit two to a row. */
const WIDE: ReadonlySet<FieldKey> = new Set(['address', 'host', 'url', 'endpoint', 'keyFile', 'secure']);

/** The id of the text under a field, its problem or else its hint, for aria-describedby. */
function describedBy(owner: ProviderId, spec: FieldSpec): string | undefined {
  if (problems.value[spec.key]) {
    return `${idOf(owner, spec.key)}-problem`;
  }
  return spec.hint ? `${idOf(owner, spec.key)}-hint` : undefined;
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
  const found = formProblems(provider.value, values);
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
            Connect to Server
          </DialogTitle>
          <DialogDescription class="mt-1 text-sm text-fg-muted">
            Phyle checks the connection, then keeps the server in the sidebar. Passwords and keys go to the system keyring.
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
                v-for="spec in PROVIDERS"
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
                v-for="spec in PROVIDERS"
                :key="spec.id"
                :value="spec.id"
                class="grid grid-cols-2 content-start gap-x-3 gap-y-2 outline-none"
              >
                <div
                  v-for="field in spec.fields"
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
                        v-if="!field.required"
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
                      :class="[input, problems[field.key] ? 'border-danger' : 'border-line']"
                      :aria-invalid="problems[field.key] ? 'true' : undefined"
                      :aria-describedby="describedBy(spec.id, field)"
                    >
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
                      v-else-if="field.hint"
                      :id="`${idOf(spec.id, field.key)}-hint`"
                      class="mt-1 text-xs text-fg-faint"
                    >
                      {{ field.hint }}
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
              {{ dialog.connecting ? 'Connecting…' : 'Connect' }}
            </button>
          </div>
        </form>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
