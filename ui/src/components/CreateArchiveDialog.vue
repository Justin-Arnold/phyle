<script setup vapor lang="ts">
import { computed, ref, watch } from 'vue';
import { DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui/vapor';
import type { PackFormat, PackLevel } from '@/api/bindings';
import { archiveName, formatTakesPassword, PACK_FORMATS } from '@/model/archives';
import { itemCount } from '@/model/batch';
import { nameOf } from '@/model/paths';
import { useArchives } from '@/stores/archives';

const archives = useArchives();
const request = computed(() => archives.request);

const stem = ref('');
const format = ref<PackFormat>('zip');
const level = ref<PackLevel>('balanced');
const password = ref('');
const includeTopFolder = ref(true);

watch(request, (next) => {
  if (next) {
    stem.value = next.stem;
    password.value = '';
    includeTopFolder.value = true;
  }
});

const LEVELS: { id: PackLevel; label: string }[] = [
  { id: 'fast', label: 'Fast' },
  { id: 'balanced', label: 'Balanced' },
  { id: 'best', label: 'Best' },
];

const problem = computed(() => {
  const name = stem.value.trim();
  if (name === '') {
    return 'The archive needs a name.';
  }
  return name.includes('/') || name === '.' || name === '..' ? 'A name can’t contain “/”, or be “.” or “..”.' : null;
});

function submit(): void {
  if (problem.value === null) {
    void archives.create({
      stem: stem.value,
      format: format.value,
      level: level.value,
      password: password.value,
      includeTopFolder: includeTopFolder.value,
    });
  }
}

const field = 'h-8 rounded-sm border border-line bg-bg px-2 text-base text-fg outline-none focus:border-accent';
const choice = 'h-7 rounded-sm px-2 text-sm outline-none focus-visible:outline-1 focus-visible:outline-accent';
const button = 'h-7 rounded-md border border-line px-3 text-sm text-fg outline-none focus-visible:border-accent';
const primary =
  'h-7 rounded-md bg-accent px-3 text-sm text-on-accent outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-fg disabled:opacity-50';
</script>

<template>
  <DialogRoot
    :open="request !== null"
    @update:open="(open: boolean) => !open && archives.cancelCreate()"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/70" />
      <DialogContent
        v-if="request"
        class="fixed top-1/2 left-1/2 z-(--layer-dialog) w-112 -translate-x-1/2 -translate-y-1/2 rounded-lg border border-line bg-overlay p-4 shadow-overlay outline-none"
      >
        <form
          class="flex flex-col gap-3"
          @submit.prevent="submit"
        >
          <DialogTitle class="text-md font-semibold text-fg">
            Create archive
          </DialogTitle>
          <DialogDescription class="text-sm text-fg-muted">
            Packs {{ itemCount(request.paths.length) }} into one file in “{{ nameOf(request.folder) || request.folder }}”.
          </DialogDescription>
          <label class="flex flex-col gap-1 text-sm text-fg-muted">
            Name
            <input
              v-model="stem"
              :class="field"
              spellcheck="false"
              aria-describedby="archive-name-result"
            >
            <span
              id="archive-name-result"
              class="text-xs text-fg-faint"
            >Saved as “{{ archiveName(stem.trim(), format) }}”</span>
          </label>
          <fieldset class="flex flex-col gap-1">
            <legend class="mb-1 text-sm text-fg-muted">
              Format
            </legend>
            <div
              class="flex flex-wrap gap-1"
              role="radiogroup"
              aria-label="Format"
            >
              <button
                v-for="each in PACK_FORMATS"
                :key="each.id"
                type="button"
                role="radio"
                :aria-checked="format === each.id"
                :class="[choice, format === each.id ? 'bg-elevated text-fg' : 'text-fg-muted hover:text-fg']"
                @click="format = each.id"
              >
                {{ each.label }}
              </button>
            </div>
          </fieldset>
          <fieldset class="flex flex-col gap-1">
            <legend class="mb-1 text-sm text-fg-muted">
              Compression
            </legend>
            <div
              class="flex gap-1"
              role="radiogroup"
              aria-label="Compression"
            >
              <button
                v-for="each in LEVELS"
                :key="each.id"
                type="button"
                role="radio"
                :aria-checked="level === each.id"
                :class="[choice, level === each.id ? 'bg-elevated text-fg' : 'text-fg-muted hover:text-fg']"
                @click="level = each.id"
              >
                {{ each.label }}
              </button>
            </div>
          </fieldset>
          <label
            v-if="formatTakesPassword(format)"
            class="flex flex-col gap-1 text-sm text-fg-muted"
          >
            Password (optional)
            <input
              v-model="password"
              type="password"
              autocomplete="off"
              :class="field"
            >
          </label>
          <label
            v-if="request.oneFolder"
            class="flex items-center gap-2 text-sm text-fg"
          >
            <input
              v-model="includeTopFolder"
              type="checkbox"
              class="accent-accent"
            >
            Keep the folder itself inside the archive
          </label>
          <p
            v-if="problem"
            class="text-sm text-danger"
            role="alert"
          >
            {{ problem }}
          </p>
          <div class="mt-1 flex justify-end gap-2">
            <button
              type="button"
              :class="button"
              @click="archives.cancelCreate()"
            >
              Cancel
            </button>
            <button
              type="submit"
              :class="primary"
              :disabled="problem !== null"
            >
              Create
            </button>
          </div>
        </form>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
