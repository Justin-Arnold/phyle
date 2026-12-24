<script setup vapor lang="ts">
import { ref, shallowRef, watch } from 'vue';
import {
  ContextMenuItem,
  ContextMenuPortal,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from 'reka-ui/vapor';
import { commands, type AppChoices_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import type { Entry } from '@/model/entry';
import type { OpenWithPick } from '@/stores/launching';
import AppIcon from './AppIcon.vue';

const props = defineProps<{ entries: readonly Entry[] }>();
const emit = defineEmits<{ pick: [pick: OpenWithPick] }>();
const open = ref(false);
const choices = shallowRef<AppChoices_Serialize>();
const issue = ref('');
const item = 'flex min-h-7 items-center gap-2 rounded-sm px-2 py-1 outline-none data-highlighted:bg-selection';

// Only query when the submenu opens. Discard late results after closing
// or changing the selection, including when keyboard focus moves quickly.
watch([open, () => props.entries], async ([visible, entries], _, onCleanup) => {
  choices.value = undefined;
  issue.value = '';
  if (!visible) {
    return;
  }
  if (entries.some((entry) => entry.kind === 'directory')) {
    issue.value = 'Select files only.';
    return;
  }
  let current = true;
  onCleanup(() => { current = false; });
  try {
    const result = await call(commands.launchChoices(entries.map((entry) => entry.path)));
    if (current) {
      choices.value = result;
    }
  } catch (error) {
    if (current) {
      issue.value = error instanceof Error ? error.message : 'Couldn’t list applications.';
    }
  }
});

function pick(appId?: string): void {
  if (choices.value) {
    emit('pick', { choices: choices.value, appId });
  }
}
</script>

<template>
  <ContextMenuSub v-model:open="open">
    <ContextMenuSubTrigger :class="[item, 'justify-between']">
      Open with <span aria-hidden="true">›</span>
    </ContextMenuSubTrigger>
    <ContextMenuPortal>
      <ContextMenuSubContent
        class="z-(--layer-popover) min-w-52 rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none"
      >
        <p
          v-if="!choices"
          class="max-w-64 px-2 py-1 text-fg-muted"
          role="status"
        >
          {{ issue || 'Finding apps…' }}
        </p>
        <template v-else>
          <ContextMenuItem
            v-for="app in choices.apps.slice(0, 5)"
            :key="app.id"
            :class="item"
            :title="app.name"
            @select="pick(app.id)"
          >
            <AppIcon :id="app.id" />
            <span class="max-w-56 flex-1 truncate">{{ app.name }}</span>
            <span
              v-if="app.isRememberedDefault || (app.isSystemDefault && !choices.rememberedAppId)"
              class="ml-2 text-xs text-fg-muted"
            >Default</span>
          </ContextMenuItem>
          <p
            v-if="choices.apps.length === 0"
            class="px-2 py-1 text-fg-muted"
          >
            No recommended apps
          </p>
          <ContextMenuSeparator class="my-1 h-px bg-line" />
          <ContextMenuItem
            :class="item"
            @select="pick()"
          >
            Choose application…
          </ContextMenuItem>
        </template>
      </ContextMenuSubContent>
    </ContextMenuPortal>
  </ContextMenuSub>
</template>
