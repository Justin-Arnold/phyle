<script setup vapor lang="ts">
import { computed } from 'vue';
import { placeIcon } from '@/model/icons';
import { useLibrary } from '@/stores/library';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import SidebarRow from './SidebarRow.vue';
import SidebarSection from './SidebarSection.vue';

const library = useLibrary();
const workspace = useWorkspace();
const here = computed(() => usePane(workspace.activePane).location);
</script>

<template>
  <SidebarSection
    v-if="library.shownRecents.length > 0"
    section-id="recent"
    title="Recent"
    action-icon="x"
    action-label="Clear the recent folders"
    @action="library.clearRecents()"
  >
    <SidebarRow
      v-for="recent in library.shownRecents"
      :key="recent.path"
      kind="recent"
      :item-id="recent.path"
      :label="recent.name || recent.path"
      :icon="placeIcon(recent.path, workspace.home)"
      :current="here === recent.path"
      :hint="recent.path"
      :drop-folder="recent.path"
      @activate="(inNewTab: boolean) => workspace.openHere(recent.path, inNewTab)"
    />
  </SidebarSection>
</template>
