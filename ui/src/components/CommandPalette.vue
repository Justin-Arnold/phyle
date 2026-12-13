<script setup vapor lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue';
import {
  DialogContent,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
  ListboxContent,
  ListboxFilter,
  ListboxItem,
  ListboxRoot,
} from 'reka-ui/vapor';
import { appCommands, commandAvailable } from '@/commands/app';
import { paneCommandSection, paneCommands, paneKeymap, unlistedPaneCommands } from '@/commands/pane';
import { appKeymap } from '@/commands/app';
import { appCommandContext } from '@/commands/appContext';
import { formatChord, keysFor, parseChord } from '@/model/keymap';
import { listSource, type PaletteItem, type PaletteSource } from '@/model/palette';
import { usePalette } from '@/stores/palette';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';

const palette = usePalette();
const settings = useSettings();
const workspace = useWorkspace();
const query = ref('');
const results = shallowRef<readonly PaletteItem[]>([]);

const label = (key: string) => formatChord(parseChord(key));

function commandItems(): PaletteItem[] {
  const app: PaletteItem[] = appCommands
    .filter((command) => command.id !== 'palette.open')
    .filter((command) => commandAvailable(command, settings.settings.features))
    .map((command) => ({
      id: command.id,
      title: command.title,
      section: command.section,
      keys: keysFor(appKeymap, command.id).map(label),
      run: () => command.run(appCommandContext()),
    }));
  const pane: PaletteItem[] = paneCommands
    .filter((command) => !unlistedPaneCommands(command.id))
    .map((command) => ({
      id: command.id,
      title: command.title,
      section: paneCommandSection(command.id),
      keys: keysFor(paneKeymap, command.id).map(label),
      run: () => {
        const context = workspace.activeCommands();
        if (context) {
          command.run(context);
        }
      },
    }));
  return [...pane, ...app];
}

// The palette searches its sources as the query changes. Only commands for
// now; search results come as another source.
const sources: readonly PaletteSource[] = [listSource('commands', commandItems)];
let stopSearches: (() => void)[] = [];

function search(text: string): void {
  stopSearches.forEach((stop) => stop());
  const found = new Map<string, readonly PaletteItem[]>();
  stopSearches = sources.map((source) =>
    source.search(text, (items) => {
      found.set(source.name, items);
      results.value = sources.flatMap((each) => found.get(each.name) ?? []);
    }),
  );
}

watch([query, () => palette.open], ([text, open]) => {
  if (open) {
    search(text);
  }
});

watch(
  () => palette.open,
  (open) => {
    if (!open) {
      query.value = '';
    }
  },
);

const chosen = ref<string | undefined>(undefined);
const byId = computed(() => new Map(results.value.map((item) => [item.id, item])));

/** Closes the palette, gives the pane its focus back, then runs the command. */
function run(id: string): void {
  const item = byId.value.get(id);
  palette.hide();
  if (item) {
    workspace.focusPane(workspace.activePane);
    setTimeout(() => item.run(), 0);
  }
}

onBeforeUnmount(() => stopSearches.forEach((stop) => stop()));
</script>

<template>
  <DialogRoot
    :open="palette.open"
    @update:open="(open: boolean) => (open ? palette.show() : palette.hide())"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/50" />
      <DialogContent
        class="fixed top-24 left-1/2 z-(--layer-dialog) w-160 -translate-x-1/2 overflow-hidden rounded-lg border border-line bg-overlay shadow-overlay outline-none"
        aria-describedby=""
      >
        <DialogTitle class="sr-only">
          Command palette
        </DialogTitle>
        <ListboxRoot
          v-model="chosen"
          highlight-on-hover
          @update:model-value="(id: unknown) => typeof id === 'string' && run(id)"
        >
          <ListboxFilter
            v-model="query"
            auto-focus
            placeholder="Type a command"
            class="h-10 w-full border-b border-line bg-transparent px-3 text-md text-fg outline-none placeholder:text-fg-faint"
          />
          <ListboxContent class="max-h-96 overflow-y-auto p-1">
            <ListboxItem
              v-for="item in results"
              :key="item.id"
              :value="item.id"
              class="flex h-8 items-center gap-3 rounded-sm px-2 text-sm text-fg outline-none data-highlighted:bg-selection"
            >
              <span class="min-w-0 flex-1 truncate">{{ item.title }}</span>
              <span class="shrink-0 text-xs text-fg-faint">{{ item.section }}</span>
              <kbd
                v-if="item.keys[0]"
                class="shrink-0 rounded-sm border border-line px-1 font-mono text-xs text-fg-muted"
              >{{ item.keys[0] }}</kbd>
            </ListboxItem>
            <p
              v-if="results.length === 0"
              class="px-2 py-3 text-sm text-fg-faint"
            >
              No command matches.
            </p>
          </ListboxContent>
        </ListboxRoot>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
