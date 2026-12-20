<script setup vapor lang="ts">
import { useSettings } from '@/stores/settings';
import { computed } from 'vue';
import ToggleSwitch from './ToggleSwitch.vue';
import SettingRow from './SettingRow.vue';

const settings = useSettings();
const limits = computed(() => [
  { field: 'outputPerRun', label: 'Memory per command', max: 256 },
  { field: 'outputSession', label: 'Memory for all commands', max: 1024 },
  ...settings.settings.outputSpill ? [{ field: 'outputDisk' as const, label: 'Temporary storage for all commands', max: 512 }] : [],
] as const);

function save(event: Event, field: typeof limits.value[number]['field']) {
  const input = event.target as HTMLInputElement;
  if (Number.isFinite(input.valueAsNumber)) settings.update({ [field]: input.valueAsNumber });
  input.value = String(settings.settings[field]);
}
</script>

<template>
  <section class="mt-4 pt-4">
    <h3 class="text-sm font-medium text-fg">
      Command output
    </h3>
    <p class="mt-1 text-xs text-fg-muted">
      When a limit is reached, Phyle keeps the newest output. Log summaries are saved separately.
    </p>
    <SettingRow
      id="outputSpill"
      label="Use temporary storage"
      hint="Keep older output in private temporary files until Phyle quits or the Log entry is removed."
    >
      <ToggleSwitch
        id="outputSpill"
        :model-value="settings.settings.outputSpill"
        aria-labelledby="outputSpill-label"
        aria-describedby="outputSpill-hint"
        @update:model-value="(value: boolean) => settings.update({ outputSpill: value })"
      />
    </SettingRow>
    <SettingRow
      v-for="limit in limits"
      :id="limit.field"
      :key="limit.field"
      :label="limit.label"
    >
      <div class="flex items-center gap-2 text-sm text-fg-muted">
        <input
          :id="limit.field"
          class="h-7 w-20 rounded-sm border border-line bg-bg-subtle px-2 text-right text-fg outline-none focus:border-accent"
          type="number"
          min="1"
          :max="limit.max"
          :value="settings.settings[limit.field]"
          @change="save($event, limit.field)"
        > MB
      </div>
    </SettingRow>
  </section>
</template>
