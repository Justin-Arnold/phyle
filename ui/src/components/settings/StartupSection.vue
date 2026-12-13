<script setup vapor lang="ts">
import { useSettings } from '@/stores/settings';
import SettingRow from './SettingRow.vue';
import ToggleSwitch from './ToggleSwitch.vue';

const settings = useSettings();
</script>

<template>
  <div class="flex flex-col divide-y divide-line">
    <SettingRow
      id="settings-restore-session"
      label="Reopen last session’s tabs"
      hint="When off, both panes open at the home folder."
    >
      <ToggleSwitch
        id="settings-restore-session"
        :model-value="settings.settings.restoreSession"
        aria-labelledby="settings-restore-session-label"
        aria-describedby="settings-restore-session-hint"
        @update:model-value="(value: boolean) => settings.update({ restoreSession: value })"
      />
    </SettingRow>
  </div>
</template>
