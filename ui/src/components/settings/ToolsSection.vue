<script setup vapor lang="ts">
import { computed } from 'vue';
import { EDITOR_PRESETS, presetFor } from '@/model/editorPresets';
import { useSettings } from '@/stores/settings';
import ChoiceSelect from './ChoiceSelect.vue';
import CustomToolsList from './CustomToolsList.vue';
import { diskBuild } from '@/stores/surface';
import OutputSettings from './OutputSettings.vue';
import SettingRow from './SettingRow.vue';
import TextField from './TextField.vue';

const settings = useSettings();
const command = computed(() => settings.settings.editorCommand);

/** 'default' for no command, a preset's id, or '' for a command of one's own. */
const DEFAULT_APP = 'default';
const presetChoices = [
  { value: DEFAULT_APP, label: 'Default app' },
  ...EDITOR_PRESETS.map((preset) => ({ value: preset.id, label: preset.name })),
];
const chosen = computed(() => (command.value.trim() === '' ? DEFAULT_APP : (presetFor(command.value)?.id ?? '')));

function choose(id: string): void {
  const preset = EDITOR_PRESETS.find((each) => each.id === id);
  settings.update({ editorCommand: preset?.command ?? '' });
}

// The backend fills %path% in, and adds the path at the end when the command
// has no placeholder; with no command it uses the file's default app.
const commandHint = computed(() => {
  const about =
    '%path% is the file. Without it, the path goes at the end. Empty opens files in their default app, as Open does.';
  const note = presetFor(command.value)?.note;
  return note ? `${note} ${about}` : about;
});
</script>

<template>
  <div class="flex flex-col divide-y divide-line">
    <div class="flex flex-col pb-3">
      <SettingRow
        id="settings-editor-preset"
        label="Editor"
        hint="Edit (F4) opens files in it."
      >
        <ChoiceSelect
          id="settings-editor-preset"
          :model-value="chosen"
          :options="presetChoices"
          placeholder="A command of your own"
          labelledby="settings-editor-preset-label"
          describedby="settings-editor-preset-hint"
          @update:model-value="choose"
        />
      </SettingRow>
      <TextField
        id="settings-editor-command"
        label="Editor command"
        placeholder="Empty: the file’s default app"
        :model-value="command"
        :hint="commandHint"
        :maxlength="600"
        mono
        @update:model-value="(value: string) => settings.update({ editorCommand: value })"
      />
    </div>
    <div class="pt-4">
      <CustomToolsList />
    </div>
    <OutputSettings v-if="diskBuild" />
  </div>
</template>
