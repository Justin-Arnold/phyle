<script setup vapor lang="ts">
import { computed } from 'vue';
import { addedAs, offered, useNetwork } from '@/stores/network';
import SidebarRow from './SidebarRow.vue';
import SidebarSection from './SidebarSection.vue';

const network = useNetwork();

/** What the section says while it lists nothing. */
const empty = computed(() => {
  switch (network.status) {
    case 'looking':
      return 'Looking…';
    case 'failed':
      return network.failure ?? 'Can’t look for servers';
    default:
      return 'No servers found';
  }
});
</script>

<template>
  <SidebarSection
    v-if="network.status !== 'off'"
    section-id="network"
    title="Network"
  >
    <p
      v-if="network.servers.length === 0"
      class="py-1 pr-2 pl-8 text-xs"
      :class="network.status === 'failed' ? 'text-danger' : 'text-fg-faint'"
    >
      {{ empty }}
    </p>
    <SidebarRow
      v-for="server in network.servers"
      :key="server.id"
      kind="network"
      :item-id="server.id"
      :label="server.name"
      icon="server"
      :detail="addedAs(server) === null ? offered(server) : 'Added'"
      :hint="[server.host, ...server.addresses].join(' · ')"
      :status="addedAs(server) === null ? offered(server) : 'Added'"
      @activate="(inNewTab: boolean) => network.connect(server.id, null, inNewTab)"
    />
  </SidebarSection>
</template>
