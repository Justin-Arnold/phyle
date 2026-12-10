<script setup vapor lang="ts">
import { computed } from 'vue';
import { useSettings } from '@/stores/settings';
import SettingRow from './SettingRow.vue';
import ToggleSwitch from './ToggleSwitch.vue';

// Parts of Phyle that can be turned on or off. A feature that's off leaves
// no menu, button or command behind; what it saved is kept for when it's
// turned on again.
const settings = useSettings();
const features = computed(() => settings.settings.features);
</script>

<template>
  <div class="flex flex-col divide-y divide-line">
    <SettingRow
      id="settings-feature-workspaces"
      label="Workspaces"
      hint="Save both panes’ tabs under a name, and switch between them from the sidebar’s footer. Turning this off hides them; saved workspaces are kept."
    >
      <ToggleSwitch
        id="settings-feature-workspaces"
        :model-value="features.workspaces"
        aria-labelledby="settings-feature-workspaces-label"
        aria-describedby="settings-feature-workspaces-hint"
        @update:model-value="(value: boolean) => settings.update({ features: { ...features, workspaces: value } })"
      />
    </SettingRow>
    <SettingRow
      id="settings-feature-network"
      label="Network"
      hint="Show the servers on your network in the sidebar, found by mDNS (Bonjour). While it’s on, Phyle asks the network for SMB and SSH servers."
    >
      <ToggleSwitch
        id="settings-feature-network"
        :model-value="features.network"
        aria-labelledby="settings-feature-network-label"
        aria-describedby="settings-feature-network-hint"
        @update:model-value="(value: boolean) => settings.update({ features: { ...features, network: value } })"
      />
    </SettingRow>
  </div>
</template>
