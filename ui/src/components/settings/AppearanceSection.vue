<script setup vapor lang="ts">
import { computed } from 'vue';
import { RadioGroupItem, RadioGroupRoot } from 'reka-ui/vapor';
import type { Settings } from '@/model/settings';
import { useSettings } from '@/stores/settings';
import { PALETTES, paletteOf } from '@/theme/appearance';
import WindowButtonFace from '../WindowButtonFace.vue';
import AccentPicker from './AccentPicker.vue';
import ChoiceGroup from './ChoiceGroup.vue';
import ChoiceSelect from './ChoiceSelect.vue';
import SettingRow from './SettingRow.vue';

const settings = useSettings();
const current = computed(() => settings.settings);
const palette = computed(() => paletteOf(current.value.palette));

const THEMES = [
  { value: 'system', label: 'Auto' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
];
const BUTTON_STYLES = [
  { value: 'macos', label: 'macOS' },
  { value: 'gnome', label: 'GNOME' },
  { value: 'windows', label: 'Windows' },
] as const;
const PREVIEW_BUTTONS = ['minimize', 'maximize', 'close'] as const;
const BUTTONS = [
  { value: 'desktop', label: 'Follow the desktop' },
  { value: 'close', label: 'Close only' },
  { value: 'all', label: 'Close, minimize and maximize' },
  { value: 'none', label: 'None' },
];
const SIDES = [
  { value: 'left', label: 'Left' },
  { value: 'right', label: 'Right' },
];
// The side is the desktop's own when the buttons follow it.
const choosesSide = computed(() => current.value.windowButtons === 'close' || current.value.windowButtons === 'all');
const paletteChoices = PALETTES.map((each) => ({ value: each.id, label: each.name }));

// Until a palette has light colours, Light shows its dark ones.
const themeHint = computed(() =>
  palette.value.themes.includes('light')
    ? 'Auto follows the system’s setting.'
    : `Auto follows the system’s setting. ${palette.value.name} has no light palette yet, so Light shows dark until it has one.`,
);
</script>

<template>
  <div class="flex flex-col divide-y divide-line">
    <SettingRow
      id="settings-theme"
      label="Theme"
      :hint="themeHint"
    >
      <ChoiceGroup
        id="settings-theme"
        :model-value="current.appearance"
        :options="THEMES"
        labelledby="settings-theme-label"
        describedby="settings-theme-hint"
        @update:model-value="(value: string) => settings.update({ appearance: value as Settings['appearance'] })"
      />
    </SettingRow>
    <SettingRow
      id="settings-palette"
      label="Colour scheme"
      hint="Only Gneiss for now; more colour schemes come later."
    >
      <ChoiceSelect
        id="settings-palette"
        :model-value="palette.id"
        :options="paletteChoices"
        labelledby="settings-palette-label"
        describedby="settings-palette-hint"
        @update:model-value="(value: string) => settings.update({ palette: value })"
      />
    </SettingRow>
    <SettingRow
      id="settings-accent"
      label="Accent colour"
      hint="Focus outlines, main buttons and markers take this colour."
      stacked
    >
      <AccentPicker />
    </SettingRow>
    <SettingRow
      id="settings-window-button-style"
      label="Window button style"
      stacked
    >
      <RadioGroupRoot
        id="settings-window-button-style"
        :model-value="current.windowButtonStyle"
        aria-labelledby="settings-window-button-style-label"
        orientation="horizontal"
        class="grid grid-cols-3 gap-3"
        @update:model-value="(value: unknown) => settings.update({ windowButtonStyle: value as Settings['windowButtonStyle'] })"
      >
        <RadioGroupItem
          v-for="option in BUTTON_STYLES"
          :key="option.value"
          :value="option.value"
          class="flex flex-col items-center rounded-md border border-line bg-bg pb-2 text-sm text-fg-muted outline-none hover:border-line-strong hover:text-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-fg aria-checked:border-accent aria-checked:bg-elevated aria-checked:text-fg"
        >
          <span
            class="flex h-11 items-center"
            :class="{ 'gap-2.5': option.value === 'gnome' }"
          >
            <WindowButtonFace
              v-for="button in PREVIEW_BUTTONS"
              :key="button"
              :button="button"
              :variant="option.value"
            />
          </span>
          {{ option.label }}
        </RadioGroupItem>
      </RadioGroupRoot>
    </SettingRow>
    <SettingRow
      id="settings-window-buttons"
      label="Window buttons"
      hint="Following the desktop shows the same buttons as its other apps, on the same side."
    >
      <ChoiceSelect
        id="settings-window-buttons"
        :model-value="current.windowButtons"
        :options="BUTTONS"
        labelledby="settings-window-buttons-label"
        describedby="settings-window-buttons-hint"
        @update:model-value="(value: string) => settings.update({ windowButtons: value as Settings['windowButtons'] })"
      />
    </SettingRow>
    <SettingRow
      v-if="choosesSide"
      id="settings-window-controls"
      label="Window buttons’ side"
      hint="The side of the title bar the window buttons sit on."
    >
      <ChoiceGroup
        id="settings-window-controls"
        :model-value="current.windowControls"
        :options="SIDES"
        labelledby="settings-window-controls-label"
        describedby="settings-window-controls-hint"
        @update:model-value="(value: string) => settings.update({ windowControls: value as Settings['windowControls'] })"
      />
    </SettingRow>
  </div>
</template>
