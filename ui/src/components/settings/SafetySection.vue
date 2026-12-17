<script setup vapor lang="ts">
import { computed } from 'vue';
import { useSettings } from '@/stores/settings';
import BackupSettings from './BackupSettings.vue';
import ChoiceGroup from './ChoiceGroup.vue';
import SettingRow from './SettingRow.vue';
import ToggleSwitch from './ToggleSwitch.vue';

const settings = useSettings();
const current = computed(() => settings.settings);

const MODES = [
  { value: 'trash', label: 'Move to Trash' },
  { value: 'permanent', label: 'Delete permanently' },
];
const deleteHint = computed(() =>
  current.value.deleteMode === 'trash'
    ? 'Local items go to the Trash and can be restored from there. Remote items have no Trash and are deleted for good.'
    : 'Deleted items are gone for good and can’t be restored.',
);
</script>

<template>
  <div class="flex flex-col divide-y divide-line">
    <SettingRow
      id="settings-delete-mode"
      label="Deleting"
      :hint="deleteHint"
    >
      <ChoiceGroup
        id="settings-delete-mode"
        :model-value="current.deleteMode"
        :options="MODES"
        labelledby="settings-delete-mode-label"
        describedby="settings-delete-mode-hint"
        @update:model-value="(value: string) => settings.update({ deleteMode: value === 'permanent' ? 'permanent' : 'trash' })"
      />
    </SettingRow>
    <SettingRow
      id="settings-confirm-delete"
      label="Ask before deleting"
      hint="Remote items have no Trash, so deleting them always asks."
    >
      <ToggleSwitch
        id="settings-confirm-delete"
        :model-value="current.confirmDelete"
        aria-labelledby="settings-confirm-delete-label"
        aria-describedby="settings-confirm-delete-hint"
        @update:model-value="(value: boolean) => settings.update({ confirmDelete: value })"
      />
    </SettingRow>
    <SettingRow
      id="settings-parallel-transfers"
      label="Copy several files at once"
      hint="How many depends on the drive: a spinning disk always gets one. When off, copies and moves take one file at a time."
    >
      <ToggleSwitch
        id="settings-parallel-transfers"
        :model-value="current.parallelTransfers === 'auto'"
        aria-labelledby="settings-parallel-transfers-label"
        aria-describedby="settings-parallel-transfers-hint"
        @update:model-value="(value: boolean) => settings.update({ parallelTransfers: value ? 'auto' : 'off' })"
      />
    </SettingRow>
    <BackupSettings />
  </div>
</template>
