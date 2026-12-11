<script setup vapor lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui/vapor';
import {
  bitOf,
  CLASSES,
  formatOctal,
  losesOwnerExecute,
  readOctal,
  RIGHTS,
  specialBitOf,
  SPECIALS,
  symbolicOf,
  withBit,
  type PermissionClass,
  type PermissionRight,
  type SpecialBit,
} from '@/model/permissions';
import { usePermissions } from '@/stores/permissions';

const permissions = usePermissions();
/** The mode being edited. The checkboxes, the octal field and the symbolic form all follow it. */
const mode = ref(0);
/** What the octal field holds, which may be half typed. */
const octal = ref('');
const octalProblem = ref<string | null>(null);
const recursive = ref(false);

const ready = computed(() => (permissions.view.kind === 'ready' ? permissions.view : null));
const name = computed(() => permissions.entry?.name ?? '');

watch(
  ready,
  (view) => {
    mode.value = view?.mode ?? 0;
    octal.value = view ? formatOctal(view.mode) : '';
    octalProblem.value = null;
    recursive.value = false;
    if (view) {
      // The Close button shown while reading had focus, and is gone now; the
      // octal field takes it, ready for a mode to be typed over.
      void nextTick(() => {
        const field = document.getElementById('permissions-octal') as HTMLInputElement | null;
        field?.focus();
        field?.select();
      });
    }
  },
  { immediate: true },
);

const CLASS_LABELS: Record<PermissionClass, string> = { owner: 'Owner', group: 'Group', others: 'Others' };
const RIGHT_LABELS: Record<PermissionRight, string> = { read: 'Read', write: 'Write', execute: 'Execute' };
const RIGHT_VERBS: Record<PermissionRight, string> = { read: 'read', write: 'write', execute: 'execute' };
const SPECIAL_LABELS: Record<SpecialBit, string> = { setuid: 'Set user ID', setgid: 'Set group ID', sticky: 'Sticky' };

/** What a special bit does to this kind of item. */
function specialHint(special: SpecialBit, isFolder: boolean): string {
  switch (special) {
    case 'setuid':
      return isFolder ? 'Has no effect on folders.' : 'Runs with its owner’s rights.';
    case 'setgid':
      return isFolder ? 'New items inside take this folder’s group.' : 'Runs with its group’s rights.';
    case 'sticky':
      return isFolder ? 'Only an item’s owner can rename or delete it inside.' : 'Has no effect on files.';
  }
}

/** A user or group by name and number, as far as either is known. */
function who(nameText: string | null, id: number | null): string {
  if (nameText && id !== null) {
    return `${nameText} (${id})`;
  }
  return nameText ?? (id === null ? 'Unknown' : String(id));
}

const isOn = (bit: number) => (mode.value & bit) !== 0;

function setBit(bit: number, on: boolean): void {
  mode.value = withBit(mode.value, bit, on);
  octal.value = formatOctal(mode.value);
  octalProblem.value = null;
}

/** A valid octal value sets the mode as it's typed; a half-typed one waits. */
function onOctalInput(text: string): void {
  octal.value = text;
  const reading = readOctal(text);
  if (reading.ok) {
    mode.value = reading.mode;
    octalProblem.value = null;
  }
}

function onOctalBlur(): void {
  const reading = readOctal(octal.value);
  if (reading.ok) {
    octal.value = formatOctal(reading.mode);
  } else {
    octalProblem.value = reading.reason;
  }
}

const symbolic = computed(() => symbolicOf(mode.value));
const losesOpen = computed(() => (ready.value ? losesOwnerExecute(ready.value.isFolder, ready.value.mode, mode.value) : false));
/** Nothing to apply: the field reads as the mode the item has, and nothing inside is to change. */
const unchanged = computed(() => {
  const reading = readOctal(octal.value);
  return ready.value !== null && reading.ok && reading.mode === ready.value.mode && !recursive.value;
});

function apply(): void {
  const reading = readOctal(octal.value);
  if (!reading.ok) {
    octalProblem.value = reading.reason;
    void nextTick(() => document.getElementById('permissions-octal')?.focus());
    return;
  }
  void permissions.apply(reading.mode, recursive.value);
}

function onOpenChange(open: boolean): void {
  if (!open) {
    permissions.close();
  }
}

const checkbox = 'size-4 accent-accent';
const button = 'h-7 rounded-md border border-line px-3 text-sm text-fg outline-none focus-visible:border-accent';
const primary =
  'h-7 rounded-md bg-accent px-3 text-sm text-on-accent outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-fg disabled:opacity-50';
</script>

<template>
  <DialogRoot
    :open="permissions.isOpen"
    @update:open="onOpenChange"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/70" />
      <DialogContent
        class="fixed top-1/2 left-1/2 z-(--layer-dialog) w-112 -translate-x-1/2 -translate-y-1/2 rounded-lg border border-line bg-overlay p-4 shadow-overlay outline-none"
      >
        <form @submit.prevent="apply">
          <DialogTitle class="truncate text-md font-semibold text-fg">
            Permissions of “{{ name }}”
          </DialogTitle>
          <DialogDescription
            class="mt-1 truncate text-sm text-fg-muted"
            :title="permissions.entry?.path"
          >
            {{ permissions.entry?.path }}
          </DialogDescription>

          <p
            v-if="permissions.view.kind === 'loading'"
            class="mt-4 text-sm text-fg-muted"
            role="status"
          >
            Reading the permissions…
          </p>
          <p
            v-else-if="permissions.view.kind === 'unsupported'"
            class="mt-4 text-sm text-fg"
          >
            {{ permissions.view.reason }}
          </p>
          <p
            v-else-if="permissions.view.kind === 'failed'"
            class="mt-4 text-sm text-danger"
            role="alert"
          >
            Phyle couldn’t read the permissions: {{ permissions.view.reason }}
          </p>

          <template v-if="ready">
            <dl class="mt-3 grid grid-cols-2 gap-x-3 text-sm">
              <div class="flex min-w-0 gap-2">
                <dt class="text-fg-muted">
                  Owner
                </dt>
                <dd
                  class="truncate text-fg"
                  data-owner
                >
                  {{ who(ready.perms.ownerName, ready.perms.uid) }}
                </dd>
              </div>
              <div class="flex min-w-0 gap-2">
                <dt class="text-fg-muted">
                  Group
                </dt>
                <dd
                  class="truncate text-fg"
                  data-group
                >
                  {{ who(ready.perms.groupName, ready.perms.gid) }}
                </dd>
              </div>
            </dl>

            <table class="mt-3 w-full text-sm">
              <thead>
                <tr class="text-fg-muted">
                  <th
                    scope="col"
                    class="py-1 text-left font-normal"
                  >
                    <span class="sr-only">Who</span>
                  </th>
                  <th
                    v-for="right in RIGHTS"
                    :key="right"
                    scope="col"
                    class="w-20 py-1 font-normal"
                  >
                    {{ RIGHT_LABELS[right] }}
                  </th>
                </tr>
              </thead>
              <tbody>
                <tr
                  v-for="whom in CLASSES"
                  :key="whom"
                  class="border-t border-line"
                >
                  <th
                    scope="row"
                    class="py-1 text-left font-normal text-fg"
                  >
                    {{ CLASS_LABELS[whom] }}
                  </th>
                  <td
                    v-for="right in RIGHTS"
                    :key="right"
                    class="py-1 text-center"
                  >
                    <input
                      type="checkbox"
                      :class="checkbox"
                      :aria-label="`${CLASS_LABELS[whom]} can ${RIGHT_VERBS[right]}`"
                      :checked="isOn(bitOf(whom, right))"
                      @change="setBit(bitOf(whom, right), ($event.target as HTMLInputElement).checked)"
                    >
                  </td>
                </tr>
              </tbody>
            </table>

            <fieldset class="mt-3">
              <legend class="text-sm text-fg-muted">
                Special
              </legend>
              <label
                v-for="special in SPECIALS"
                :key="special"
                class="mt-1 flex items-center gap-2 text-sm text-fg"
                :title="specialHint(special, ready.isFolder)"
              >
                <input
                  type="checkbox"
                  :class="checkbox"
                  :checked="isOn(specialBitOf(special))"
                  @change="setBit(specialBitOf(special), ($event.target as HTMLInputElement).checked)"
                >
                {{ SPECIAL_LABELS[special] }}
                <span class="text-xs text-fg-faint">{{ specialHint(special, ready.isFolder) }}</span>
              </label>
            </fieldset>

            <div class="mt-3 flex items-start gap-6">
              <div>
                <label
                  for="permissions-octal"
                  class="mb-1 block text-sm text-fg-muted"
                >
                  Octal
                </label>
                <input
                  id="permissions-octal"
                  type="text"
                  inputmode="numeric"
                  maxlength="4"
                  autocomplete="off"
                  spellcheck="false"
                  class="h-8 w-20 rounded-sm border bg-bg px-2 font-mono text-base text-fg outline-none focus:border-accent"
                  :class="octalProblem ? 'border-danger' : 'border-line'"
                  :value="octal"
                  :aria-invalid="octalProblem ? 'true' : undefined"
                  :aria-describedby="octalProblem ? 'permissions-octal-problem' : undefined"
                  @input="onOctalInput(($event.target as HTMLInputElement).value)"
                  @blur="onOctalBlur"
                >
              </div>
              <div>
                <span
                  id="permissions-symbolic-label"
                  class="mb-1 block text-sm text-fg-muted"
                >Symbolic</span>
                <output
                  class="flex h-8 items-center font-mono text-base text-fg"
                  aria-labelledby="permissions-symbolic-label"
                  data-symbolic
                >{{ symbolic }}</output>
              </div>
            </div>
            <p
              v-if="octalProblem"
              id="permissions-octal-problem"
              class="mt-1 text-xs text-danger"
            >
              {{ octalProblem }}
            </p>

            <template v-if="ready.canRecurse">
              <label class="mt-3 flex items-center gap-2 text-sm text-fg">
                <input
                  v-model="recursive"
                  type="checkbox"
                  :class="checkbox"
                >
                Change everything inside too
              </label>
              <p
                v-if="recursive"
                class="mt-1 text-xs text-fg-muted"
              >
                Files inside keep execute only if they already had some, and never get setuid, setgid or sticky. Folders inside get execute wherever they get read, so they still open.
              </p>
            </template>

            <p
              v-if="losesOpen"
              class="mt-3 text-sm text-warning"
              role="status"
            >
              Without execute for its owner, “{{ name }}” can’t be opened, and nothing inside it can be reached.
            </p>
            <p
              v-if="permissions.failure"
              class="mt-3 rounded-sm border border-danger px-2 py-1 text-sm text-danger"
              role="alert"
            >
              {{ permissions.failure }}
            </p>
          </template>

          <div class="mt-4 flex justify-end gap-2">
            <template v-if="ready">
              <button
                type="button"
                :class="button"
                @click="permissions.close()"
              >
                Cancel
              </button>
              <button
                type="submit"
                :class="primary"
                :disabled="permissions.applying || unchanged"
              >
                {{ permissions.applying ? 'Applying…' : 'Apply' }}
              </button>
            </template>
            <button
              v-else
              type="button"
              :class="button"
              @click="permissions.close()"
            >
              Close
            </button>
          </div>
        </form>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
