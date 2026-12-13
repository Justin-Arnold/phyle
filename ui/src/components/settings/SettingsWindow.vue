<script setup vapor lang="ts">
import {
  DialogClose,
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
import { useSettingsWindow, type SettingsSection } from '@/stores/settingsWindow';
import AboutSection from './AboutSection.vue';
import AppearanceSection from './AppearanceSection.vue';
import FeaturesSection from './FeaturesSection.vue';
import FilesSection from './FilesSection.vue';
import SafetySection from './SafetySection.vue';
import StartupSection from './StartupSection.vue';
import TerminalSection from './TerminalSection.vue';
import ToolsSection from './ToolsSection.vue';

// The settings window: the sections listed on the left, the one chosen on
// the right. Every change applies and is saved at once, so there's nothing
// to confirm; Escape or the close button closes it.
const settingsWindow = useSettingsWindow();

const SECTIONS: { id: SettingsSection; label: string }[] = [
  { id: 'appearance', label: 'Appearance' },
  { id: 'files', label: 'Files' },
  { id: 'startup', label: 'Startup' },
  { id: 'safety', label: 'Safety' },
  { id: 'tools', label: 'Tools' },
  { id: 'terminal', label: 'Terminal' },
  { id: 'features', label: 'Features' },
  { id: 'about', label: 'About' },
];

function onOpenChange(next: boolean): void {
  if (!next) {
    settingsWindow.close();
  }
}

// The window opens with focus on the section shown, so the arrow keys move
// between sections and Tab goes into it.
function onOpenAutoFocus(event: Event): void {
  event.preventDefault();
  document.querySelector<HTMLElement>('[data-settings-sections] [role=tab][aria-selected=true]')?.focus();
}

const tab =
  'flex h-8 items-center rounded-sm px-2 text-left text-sm text-fg-muted outline-none hover:bg-bg-subtle hover:text-fg focus-visible:outline-1 focus-visible:outline-accent aria-selected:bg-elevated aria-selected:text-fg';
</script>

<template>
  <DialogRoot
    :open="settingsWindow.shown"
    @update:open="onOpenChange"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/70" />
      <DialogContent
        class="fixed top-1/2 left-1/2 z-(--layer-dialog) flex h-140 w-200 -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-lg border border-line bg-overlay shadow-overlay outline-none"
        @open-auto-focus="onOpenAutoFocus"
      >
        <TabsRoot
          :model-value="settingsWindow.section"
          orientation="vertical"
          class="flex min-h-0 min-w-0 flex-1"
          @update:model-value="(value: unknown) => (settingsWindow.section = value as SettingsSection)"
        >
          <div class="flex w-48 shrink-0 flex-col border-r border-line bg-surface p-2">
            <DialogTitle class="px-2 pt-1 pb-3 text-md font-semibold text-fg">
              Settings
            </DialogTitle>
            <DialogDescription class="sr-only">
              Changes take effect at once and are saved on their own.
            </DialogDescription>
            <TabsList
              aria-label="Settings sections"
              data-settings-sections
              class="flex flex-col gap-0.5"
            >
              <TabsTrigger
                v-for="section in SECTIONS"
                :key="section.id"
                :value="section.id"
                :class="tab"
              >
                {{ section.label }}
              </TabsTrigger>
            </TabsList>
          </div>
          <TabsContent
            v-for="section in SECTIONS"
            :key="section.id"
            :value="section.id"
            class="min-h-0 min-w-0 flex-1 overflow-y-auto px-6 pt-4 pb-6 outline-none focus-visible:outline-1 focus-visible:-outline-offset-1 focus-visible:outline-accent"
          >
            <h3 class="pr-8 text-lg font-semibold text-fg">
              {{ section.label }}
            </h3>
            <AppearanceSection v-if="section.id === 'appearance'" />
            <FilesSection v-else-if="section.id === 'files'" />
            <StartupSection v-else-if="section.id === 'startup'" />
            <SafetySection v-else-if="section.id === 'safety'" />
            <ToolsSection v-else-if="section.id === 'tools'" />
            <TerminalSection v-else-if="section.id === 'terminal'" />
            <FeaturesSection v-else-if="section.id === 'features'" />
            <AboutSection v-else />
          </TabsContent>
        </TabsRoot>
        <DialogClose
          aria-label="Close settings"
          title="Close (Esc)"
          class="absolute top-3 right-3 flex size-7 items-center justify-center rounded-md text-fg-muted outline-none hover:bg-elevated hover:text-fg focus-visible:outline-1 focus-visible:outline-accent"
        >
          <span aria-hidden="true">✕</span>
        </DialogClose>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
