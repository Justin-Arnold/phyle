<script setup vapor lang="ts">
import { computed, ref } from 'vue';
import { DialogContent, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui/vapor';
import { appCommands, appKeymap } from '@/commands/app';
import { paneCommandSection, paneCommands, paneKeymap } from '@/commands/pane';
import { formatChord, keysFor, parseChord } from '@/model/keymap';
import { useHelp } from '@/stores/help';

const help = useHelp();
const query = ref('');

const label = (key: string) => formatChord(parseChord(key));

/** Every command with keys, from both command tables, by section. */
const sections = computed(() => {
  const rows = [
    ...appCommands.map((command) => ({ title: command.title, section: command.section, keys: keysFor(appKeymap, command.id) })),
    ...paneCommands.map((command) => ({
      title: command.title,
      section: paneCommandSection(command.id),
      keys: keysFor(paneKeymap, command.id),
    })),
  ].filter((row) => row.keys.length > 0);
  const wanted = query.value.trim().toLowerCase();
  const shown = wanted
    ? rows.filter((row) => `${row.title} ${row.keys.map(label).join(' ')}`.toLowerCase().includes(wanted))
    : rows;
  const bySection = new Map<string, typeof shown>();
  for (const row of shown) {
    bySection.set(row.section, [...(bySection.get(row.section) ?? []), row]);
  }
  return [...bySection.entries()];
});
</script>

<template>
  <DialogRoot
    :open="help.shortcutsOpen"
    @update:open="(open: boolean) => !open && help.hideShortcuts()"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/70" />
      <DialogContent
        class="fixed top-12 left-1/2 z-(--layer-dialog) flex max-h-160 w-176 -translate-x-1/2 flex-col rounded-lg border border-line bg-overlay shadow-overlay outline-none"
        aria-describedby=""
      >
        <div class="flex items-center gap-3 border-b border-line px-4 py-3">
          <DialogTitle class="text-md font-semibold text-fg">
            Keyboard shortcuts
          </DialogTitle>
          <input
            v-model="query"
            type="search"
            placeholder="Filter"
            aria-label="Filter the shortcuts"
            class="ml-auto h-7 w-56 rounded-sm border border-line bg-bg px-2 text-sm text-fg outline-none placeholder:text-fg-faint focus:border-accent"
          >
        </div>
        <div class="min-h-0 flex-1 columns-2 gap-6 overflow-y-auto px-4 py-3">
          <section
            v-for="[section, rows] in sections"
            :key="section"
            class="mb-4 break-inside-avoid"
            :aria-label="section"
          >
            <h3 class="mb-1 text-xs font-semibold text-fg-muted">
              {{ section }}
            </h3>
            <dl class="flex flex-col gap-0.5 text-sm">
              <div
                v-for="row in rows"
                :key="row.title"
                class="flex gap-3"
              >
                <dt class="min-w-0 flex-1 truncate text-fg">
                  {{ row.title }}
                </dt>
                <dd class="shrink-0 text-xs text-fg-muted">
                  <kbd
                    v-for="key in row.keys"
                    :key="key"
                    class="ml-1 rounded-sm border border-line px-1 font-sans"
                  >{{ label(key) }}</kbd>
                </dd>
              </div>
            </dl>
          </section>
        </div>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
