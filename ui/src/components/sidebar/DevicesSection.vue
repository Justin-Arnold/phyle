<script setup vapor lang="ts">
import { computed } from 'vue';
import type { Drive_Serialize } from '@/api/bindings';
import { deviceIcon } from '@/model/icons';
import { useDrives } from '@/stores/drives';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import SidebarRow from './SidebarRow.vue';
import SidebarSection from './SidebarSection.vue';

const drives = useDrives();
const workspace = useWorkspace();
const here = computed(() => usePane(workspace.activePane).location);

const WORK: Record<string, string> = { mounting: 'Mounting…', unlocking: 'Unlocking…', ejecting: 'Ejecting…' };

function detailOf(drive: Drive_Serialize): string {
  const work = drives.workOf(drive);
  if (work) {
    return WORK[work] ?? '';
  }
  if (drive.needsUnlock) {
    return 'Locked';
  }
  return drive.isMounted ? '' : 'Not mounted';
}

const idOf = (drive: Drive_Serialize) => drive.devicePath ?? drive.path;
</script>

<template>
  <SidebarSection
    v-if="drives.devices.length > 0"
    section-id="devices"
    title="Devices"
  >
    <SidebarRow
      v-for="drive in drives.devices"
      :key="idOf(drive)"
      kind="device"
      :item-id="idOf(drive)"
      :label="drive.name"
      :icon="deviceIcon(drive)"
      :tone="drive.isMounted ? 'text-fg-muted' : 'text-fg-faint'"
      :detail="detailOf(drive)"
      :current="drive.isMounted && drive.path !== '' && here === drive.path"
      :hint="drive.detail ?? drive.path"
      :drop-folder="drive.isMounted && drive.path !== '' ? drive.path : undefined"
      @activate="(inNewTab: boolean) => drives.open(drive, inNewTab)"
    >
      <template #end>
        <button
          v-if="drive.isRemovable && drive.isMounted && !drives.workOf(drive)"
          type="button"
          class="mr-1 h-5 shrink-0 rounded-sm px-1 text-xs text-fg-muted opacity-0 outline-none group-hover:opacity-100 hover:bg-bg hover:text-fg focus-visible:opacity-100 focus-visible:outline-1 focus-visible:outline-accent"
          :aria-label="`Eject ${drive.name}`"
          title="Eject"
          @click="drives.eject(drive)"
        >
          Eject
        </button>
      </template>
    </SidebarRow>
  </SidebarSection>
</template>
