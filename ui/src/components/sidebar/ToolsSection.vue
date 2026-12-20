<script setup vapor lang="ts">
import { computed } from 'vue';
import { toolTarget } from '@/model/customTools';
import { useLaunching } from '@/stores/launching';
import { usePane } from '@/stores/pane';
import { useSettings } from '@/stores/settings';
import { useSettingsWindow } from '@/stores/settingsWindow';
import { useWorkspace } from '@/stores/workspace';
import { Terminal, Settings2, ChevronDown, ChevronRight, Copy, FolderTree, HardDrive, Images, Layers, PanelsTopLeft, Trash2 } from 'lucide';
import { useDisk } from '@/stores/disk';
import { useSurface } from '@/stores/surface';
import LucideIcon from '../LucideIcon.vue';
import SidebarSection from './SidebarSection.vue';

const surface = useSurface();
const disk = useDisk();
const workspace = useWorkspace();
const settings = useSettings();
const editor = useSettingsWindow();
const launching = useLaunching();
const pane = computed(() => usePane(workspace.activePane));
const selected = computed(() => {
  const wanted = new Set(pane.value.selectedPaths);
  return pane.value.visible.filter(entry => wanted.has(entry.path));
});
const tools = computed(() => settings.settings.customTools.map(tool => ({
  tool,
  available: surface.files && toolTarget(tool, selected.value, pane.value.location) !== null,
})));
const emit = defineEmits<{ chosen: [] }>();
const icons = {
  'Disk Explorer': FolderTree,
  'Duplicate Finder': Copy,
  'Junk Finder': Trash2,
  Nix: Layers,
  Applications: PanelsTopLeft,
  'Similar Media': Images,
};
const row = 'flex h-7 min-w-0 items-center gap-2 rounded-sm px-2 text-left text-base hover:bg-elevated focus-visible:outline-1 focus-visible:outline-accent';

const current = computed(() => surface.disk && !surface.cleanup ? disk.tool : null);
const highlight = 'bg-selection font-medium text-accent';

function open(tool: typeof disk.tool) {
  disk.tool = tool;
  surface.showDisk();
  emit('chosen');
}
</script>

<template>
  <SidebarSection title="Tools">
    <div class="flex items-center">
      <button
        :class="[row, 'flex-1', current && !surface.diskExpanded ? highlight : '']"
        :aria-current="current && !surface.diskExpanded ? 'page' : undefined"
        @click="open(disk.tool)"
      >
        <LucideIcon :icon="HardDrive" /> Disk Management
      </button>
      <button
        :class="row"
        aria-label="Disk Management tools"
        :aria-expanded="surface.diskExpanded"
        @click="surface.diskExpanded=!surface.diskExpanded"
      >
        <LucideIcon :icon="surface.diskExpanded ? ChevronDown : ChevronRight" />
      </button>
    </div>
    <div
      v-if="surface.diskExpanded"
      class="ml-4 flex flex-col gap-px border-l border-line pl-1"
    >
      <button
        v-for="tool in disk.tools"
        :key="tool"
        :class="[row, current === tool ? highlight : '']"
        :aria-current="current === tool ? 'page' : undefined"
        @click="open(tool)"
      >
        <LucideIcon :icon="icons[tool]" />{{ tool }}
      </button>
    </div>
    <button
      :class="row"
      :aria-expanded="surface.toolsExpanded"
      @click="surface.toolsExpanded = !surface.toolsExpanded"
    >
      <LucideIcon :icon="Terminal" />
      <span class="flex-1">Custom Tools</span>
      <LucideIcon :icon="surface.toolsExpanded ? ChevronDown : ChevronRight" />
    </button>
    <div
      v-if="surface.toolsExpanded"
      class="ml-4 flex flex-col gap-px border-l border-line pl-1"
    >
      <button
        v-for="{tool, available} in tools"
        :key="tool.id"
        :class="[row, 'disabled:opacity-50 disabled:hover:bg-transparent']"
        :title="tool.name"
        :disabled="!available"
        @click="launching.runTool(tool, selected, pane.location); emit('chosen')"
      >
        <LucideIcon
          :icon="Terminal"
          class="text-fg-muted"
        />
        <span class="truncate">{{ tool.name || 'Unnamed tool' }}</span>
      </button>
      <button
        :class="[row, 'text-sm text-fg-muted']"
        @click="editor.open('tools'); emit('chosen')"
      >
        <LucideIcon :icon="Settings2" /> Manage tools…
      </button>
    </div>
  </SidebarSection>
</template>
