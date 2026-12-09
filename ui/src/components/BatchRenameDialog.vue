<script setup vapor lang="ts">
import { computed, ref, useTemplateRef, watch } from 'vue';
import {
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
  RadioGroupItem,
  RadioGroupRoot,
  SwitchRoot,
  SwitchThumb,
} from 'reka-ui/vapor';
import { itemCount } from '@/model/batch';
import type { CaseStyle } from '@/model/batchRename';
import { listWindow } from '@/model/virtualWindow';
import { useBatchRename } from '@/stores/batchRename';

const batch = useBatchRename();
const rules = computed(() => batch.rules);
const preview = computed(() => batch.preview);
const findField = useTemplateRef<HTMLInputElement>('find');

const CASE_STYLES: readonly { readonly value: CaseStyle; readonly label: string }[] = [
  { value: 'keep', label: 'Keep' },
  { value: 'lower', label: 'lower' },
  { value: 'upper', label: 'UPPER' },
  { value: 'title', label: 'Title Case' },
  { value: 'sentence', label: 'Sentence case' },
];

// The preview renders only the rows in view, so thousands of items stay quick.
const ROW_HEIGHT = 24;
const LIST_HEIGHT = 288;
const MIN_ROWS = 4;
const scrollTop = ref(0);
const rows = computed(() => preview.value?.rows ?? []);
const shown = computed(() =>
  listWindow({ scrollTop: scrollTop.value, viewportHeight: LIST_HEIGHT, rowHeight: ROW_HEIGHT, count: rows.value.length, overscan: 8 }),
);
const shownRows = computed(() => rows.value.slice(shown.value.start, shown.value.end));
/** The list grows with its rows up to `LIST_HEIGHT`, and is never shorter than a few rows. */
const listHeight = computed(() => Math.min(LIST_HEIGHT, Math.max(MIN_ROWS, rows.value.length) * ROW_HEIGHT) + 2);

watch(
  () => batch.request,
  () => {
    scrollTop.value = 0;
  },
);

const summary = computed(() => {
  const current = preview.value;
  if (!current) {
    return '';
  }
  const total = current.rows.length;
  if (current.changed === 0) {
    return total === 1 ? 'The name doesn’t change' : 'No name changes';
  }
  if (total === 1) {
    return 'The name changes';
  }
  if (current.changed === total) {
    return `All ${total.toLocaleString()} names change`;
  }
  const verb = current.changed === 1 ? 'changes' : 'change';
  return `${current.changed.toLocaleString()} of ${total.toLocaleString()} names ${verb}`;
});

const problemText = computed(() => {
  const count = preview.value?.problems ?? 0;
  return count === 0 ? '' : count === 1 ? '1 name can’t be used' : `${count.toLocaleString()} names can’t be used`;
});

function onOpenChange(open: boolean): void {
  if (!open) {
    batch.close();
  }
}

// The first field takes focus, rather than the first checkbox.
function onOpenAutoFocus(event: Event): void {
  event.preventDefault();
  findField.value?.focus();
}

function onScroll(event: Event): void {
  scrollTop.value = (event.target as HTMLElement).scrollTop;
}

const label = 'flex w-24 shrink-0 items-center gap-2 text-sm text-fg';
const option = 'flex shrink-0 items-center gap-1.5 text-sm text-fg-muted';
const field =
  'h-7 min-w-0 rounded-sm border border-line bg-bg px-2 text-base text-fg outline-none placeholder:text-fg-faint focus:border-accent';
const button = 'h-7 rounded-md border border-line px-3 text-sm text-fg outline-none focus-visible:border-accent';
const primary =
  'h-7 rounded-md bg-accent px-3 text-sm text-on-accent outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-fg disabled:opacity-50';
</script>

<template>
  <DialogRoot
    :open="batch.isOpen"
    @update:open="onOpenChange"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/70" />
      <DialogContent
        v-if="batch.request && preview"
        class="fixed top-1/2 left-1/2 z-(--layer-dialog) w-160 -translate-x-1/2 -translate-y-1/2 rounded-lg border border-line bg-overlay p-4 shadow-overlay outline-none"
        @open-auto-focus="onOpenAutoFocus"
      >
        <form @submit.prevent="batch.rename()">
          <DialogTitle class="text-md font-semibold text-fg">
            Rename {{ itemCount(batch.request.items.length) }}
          </DialogTitle>
          <DialogDescription class="mt-1 truncate text-sm text-fg-muted">
            in {{ batch.request.folder }}
          </DialogDescription>

          <div class="mt-4 flex flex-col gap-2">
            <div class="flex items-center gap-2">
              <label :class="label">
                <input
                  v-model="rules.replace.on"
                  type="checkbox"
                  class="accent-accent"
                >
                Replace
              </label>
              <input
                ref="find"
                v-model="rules.replace.find"
                :class="[field, 'flex-1']"
                aria-label="Find"
                placeholder="Find"
                spellcheck="false"
                :aria-invalid="preview.ruleProblem ? true : undefined"
                :aria-describedby="preview.ruleProblem ? 'batch-rename-rule-problem' : undefined"
                @input="rules.replace.on = true"
              >
              <input
                v-model="rules.replace.replacement"
                :class="[field, 'flex-1']"
                aria-label="Replace with"
                placeholder="Replace with"
                spellcheck="false"
                @input="rules.replace.on = true"
              >
              <label :class="option">
                <input
                  v-model="rules.replace.regex"
                  type="checkbox"
                  class="accent-accent"
                  aria-label="Regular expression"
                >
                Regex
              </label>
              <label :class="option">
                <input
                  v-model="rules.replace.matchCase"
                  type="checkbox"
                  class="accent-accent"
                >
                Match case
              </label>
            </div>
            <p
              v-if="preview.ruleProblem"
              id="batch-rename-rule-problem"
              class="ml-26 truncate text-sm text-danger"
              role="alert"
            >
              {{ preview.ruleProblem }}
            </p>

            <div class="flex items-center gap-2">
              <label :class="label">
                <input
                  v-model="rules.add.on"
                  type="checkbox"
                  class="accent-accent"
                >
                Add text
              </label>
              <input
                v-model="rules.add.prefix"
                :class="[field, 'flex-1']"
                aria-label="Prefix"
                placeholder="Prefix"
                spellcheck="false"
                @input="rules.add.on = true"
              >
              <input
                v-model="rules.add.suffix"
                :class="[field, 'flex-1']"
                aria-label="Suffix"
                placeholder="Suffix"
                spellcheck="false"
                @input="rules.add.on = true"
              >
            </div>

            <div class="flex items-center gap-2">
              <label :class="label">
                <input
                  v-model="rules.number.on"
                  type="checkbox"
                  class="accent-accent"
                >
                Number
              </label>
              <input
                v-model="rules.number.template"
                :class="[field, 'flex-1']"
                aria-label="Number template"
                title="{name} is the name so far, {n} the number"
                placeholder="{name} {n}"
                spellcheck="false"
                @input="rules.number.on = true"
              >
              <label :class="option">
                Start
                <input
                  v-model.number="rules.number.start"
                  type="number"
                  step="1"
                  :class="[field, 'w-16']"
                  @input="rules.number.on = true"
                >
              </label>
              <label :class="option">
                Step
                <input
                  v-model.number="rules.number.step"
                  type="number"
                  step="1"
                  :class="[field, 'w-14']"
                  @input="rules.number.on = true"
                >
              </label>
              <label :class="option">
                Digits
                <input
                  v-model.number="rules.number.digits"
                  type="number"
                  min="1"
                  max="8"
                  step="1"
                  :class="[field, 'w-12']"
                  @input="rules.number.on = true"
                >
              </label>
            </div>

            <div class="flex items-center gap-2">
              <label :class="label">
                <input
                  v-model="rules.letterCase.on"
                  type="checkbox"
                  class="accent-accent"
                >
                Case
              </label>
              <RadioGroupRoot
                v-model="rules.letterCase.style"
                orientation="horizontal"
                aria-label="Case"
                class="flex h-7 overflow-hidden rounded-sm border border-line"
                @update:model-value="rules.letterCase.on = true"
              >
                <RadioGroupItem
                  v-for="style in CASE_STYLES"
                  :key="style.value"
                  :value="style.value"
                  class="border-r border-line px-2.5 text-sm whitespace-nowrap text-fg-muted outline-none last:border-r-0 focus-visible:bg-elevated aria-checked:bg-selection aria-checked:text-fg"
                >
                  {{ style.label }}
                </RadioGroupItem>
              </RadioGroupRoot>
            </div>

            <label class="ml-26 flex w-fit items-center gap-2 text-sm text-fg-muted">
              <SwitchRoot
                v-model="rules.includeExtension"
                class="group flex h-4 w-7 shrink-0 items-center rounded-full bg-elevated outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent aria-checked:bg-accent"
              >
                <SwitchThumb class="size-3 translate-x-0.5 rounded-full bg-fg-muted transition-transform group-aria-checked:translate-x-3.5 group-aria-checked:bg-on-accent" />
              </SwitchRoot>
              Include the extension
            </label>
          </div>

          <div class="mt-4 flex items-center gap-3 text-sm">
            <span
              class="text-fg-muted"
              aria-live="polite"
            >{{ summary }}</span>
            <span
              v-if="problemText"
              class="text-danger"
              aria-live="polite"
            >{{ problemText }}</span>
          </div>
          <div class="mt-1 grid grid-cols-2 gap-3 px-2 text-xs text-fg-faint">
            <span>Old name</span>
            <span>New name</span>
          </div>
          <div
            class="mt-1 overflow-y-auto rounded-sm border border-line bg-bg"
            :style="{ height: `${listHeight}px` }"
            @scroll="onScroll"
          >
            <div
              class="relative"
              :style="{ height: `${shown.totalHeight}px` }"
            >
              <ul
                class="absolute inset-x-0 top-0"
                aria-label="Preview"
                :style="{ transform: `translateY(${shown.offsetTop}px)` }"
              >
                <li
                  v-for="row in shownRows"
                  :key="row.path"
                  class="grid h-6 grid-cols-2 items-center gap-3 px-2 text-sm"
                  data-preview-row
                  :data-problem="row.problem ? '' : undefined"
                >
                  <span
                    class="truncate text-fg-muted"
                    :title="row.oldName"
                  >{{ row.oldName }}</span>
                  <span class="flex min-w-0 items-center gap-2">
                    <span
                      class="truncate"
                      :class="row.problem ? 'text-danger' : row.changed ? 'text-fg' : 'text-fg-faint'"
                      :title="row.newName"
                      data-new-name
                    >{{ row.newName }}</span>
                    <span
                      v-if="row.problem"
                      class="min-w-0 truncate text-xs text-danger"
                      :title="row.problem"
                    >{{ row.problem }}</span>
                    <span
                      v-else-if="!row.changed"
                      class="shrink-0 text-xs text-fg-faint"
                    >unchanged</span>
                  </span>
                </li>
              </ul>
            </div>
          </div>

          <div class="mt-4 flex justify-end gap-2">
            <button
              type="button"
              :class="button"
              @click="batch.close()"
            >
              Cancel
            </button>
            <button
              type="submit"
              :class="primary"
              :disabled="!preview.ready"
            >
              Rename
            </button>
          </div>
        </form>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
