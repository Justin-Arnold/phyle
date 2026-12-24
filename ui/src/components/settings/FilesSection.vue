<script setup vapor lang="ts">
import { computed } from 'vue';
import { formatModified } from '@/model/format';
import type { Settings } from '@/model/settings';
import { useSettings } from '@/stores/settings';
import ChoiceGroup from './ChoiceGroup.vue';
import SettingRow from './SettingRow.vue';
import ToggleSwitch from './ToggleSwitch.vue';

const settings = useSettings();
const current = computed(() => settings.settings);

const VIEWS = [
  { value: 'list', label: 'List' },
  { value: 'grid', label: 'Grid' },
  { value: 'columns', label: 'Columns' },
];

// Each date style shown with the time now, as a file changed now would show.
const now = Math.floor(Date.now() / 1000);
const STYLES: { value: Settings['dateFormat']; label: string }[] = [
  { value: 'system', label: 'System' },
  { value: 'iso', label: 'ISO' },
  { value: 'european', label: 'European' },
  { value: 'us', label: 'US' },
  { value: 'long', label: 'Long' },
];
const dateStyles = STYLES.map((style) => ({ ...style, detail: formatModified(now, style.value) }));
</script>

<template>
  <div class="flex flex-col divide-y divide-line">
    <SettingRow
      id="settings-default-view"
      label="View for new tabs"
      hint="Each tab can still switch view on its own."
    >
      <ChoiceGroup
        id="settings-default-view"
        :model-value="current.defaultView"
        :options="VIEWS"
        labelledby="settings-default-view-label"
        describedby="settings-default-view-hint"
        @update:model-value="(value: string) => settings.update({ defaultView: value as Settings['defaultView'] })"
      />
    </SettingRow>
    <SettingRow
      id="settings-date-format"
      label="Date format"
      hint="How the times items were changed are written."
      stacked
    >
      <ChoiceGroup
        id="settings-date-format"
        layout="list"
        :model-value="current.dateFormat"
        :options="dateStyles"
        labelledby="settings-date-format-label"
        describedby="settings-date-format-hint"
        @update:model-value="(value: string) => settings.update({ dateFormat: value as Settings['dateFormat'] })"
      />
    </SettingRow>
    <SettingRow
      id="settings-show-hidden"
      label="Show hidden files"
      hint="Items whose names start with a dot."
    >
      <ToggleSwitch
        id="settings-show-hidden"
        :model-value="current.showHidden"
        aria-labelledby="settings-show-hidden-label"
        aria-describedby="settings-show-hidden-hint"
        @update:model-value="(value: boolean) => settings.update({ showHidden: value })"
      />
    </SettingRow>
    <SettingRow
      id="settings-favorite-action"
      label="When clicking a file favourite"
      hint="Both actions are available by right-clicking the favourite."
      stacked
    >
      <ChoiceGroup
        id="settings-favorite-action"
        layout="list"
        :model-value="current.favoriteFileAction"
        :options="[{ value: 'show', label: 'Show in containing folder' }, { value: 'open', label: 'Open in default application' }]"
        labelledby="settings-favorite-action-label"
        describedby="settings-favorite-action-hint"
        @update:model-value="(value: string) => settings.update({ favoriteFileAction: value as Settings['favoriteFileAction'] })"
      />
    </SettingRow>
    <SettingRow
      id="settings-favorite-label"
      label="Show “File” label on favourites"
      hint="Mark files in the sidebar and Places menu."
    >
      <ToggleSwitch
        id="settings-favorite-label"
        :model-value="current.showFavoriteFileLabel"
        aria-labelledby="settings-favorite-label-label"
        aria-describedby="settings-favorite-label-hint"
        @update:model-value="(value: boolean) => settings.update({ showFavoriteFileLabel: value })"
      />
    </SettingRow>
    <SettingRow
      id="settings-alternate-rows"
      label="Alternate row colours"
      hint="Shades every other row of the list, to follow a row across."
    >
      <ToggleSwitch
        id="settings-alternate-rows"
        :model-value="current.alternateRows"
        aria-labelledby="settings-alternate-rows-label"
        aria-describedby="settings-alternate-rows-hint"
        @update:model-value="(value: boolean) => settings.update({ alternateRows: value })"
      />
    </SettingRow>
  </div>
</template>
