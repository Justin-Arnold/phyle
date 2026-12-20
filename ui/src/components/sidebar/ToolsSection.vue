<script setup vapor lang="ts">
import { ChevronDown, ChevronRight, Copy, FolderTree, HardDrive, Images, Layers, PanelsTopLeft, Trash2 } from 'lucide';
import { useDisk } from '@/stores/disk';
import { useSurface } from '@/stores/surface';
import LucideIcon from '../LucideIcon.vue';
import SidebarSection from './SidebarSection.vue';

const surface = useSurface();
const disk = useDisk();
const emit = defineEmits<{ chosen: [] }>();
const icons = {
  'Disk Explorer': FolderTree,
  'Duplicate Finder': Copy,
  'Junk Finder': Trash2,
  Nix: Layers,
  Applications: PanelsTopLeft,
  'Similar Media': Images,
};
const row = 'flex h-7 min-w-0 items-center gap-2 rounded-sm px-2 text-left text-base hover:bg-elevated focus-visible:outline-1 focus-visible:outline-accent aria-current:bg-selection aria-current:font-medium aria-current:text-accent';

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
        :class="[row, 'flex-1']"
        :aria-current="surface.disk && !surface.cleanup && !surface.diskExpanded ? 'page' : undefined"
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
        :class="row"
        :aria-current="surface.disk && !surface.cleanup && disk.tool === tool ? 'page' : undefined"
        @click="open(tool)"
      >
        <LucideIcon :icon="icons[tool]" />{{ tool }}
      </button>
    </div>
  </SidebarSection>
</template>
