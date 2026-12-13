<script setup vapor lang="ts">
import { computed, ref } from 'vue';
import { RadioGroupItem, RadioGroupRoot } from 'reka-ui/vapor';
import { useSettings } from '@/stores/settings';
import { paletteOf } from '@/theme/appearance';

// The accent colour: the palette's own, one of its presets, or a colour of
// one's own from the colour field.
const settings = useSettings();
const palette = computed(() => paletteOf(settings.settings.palette));

/** Which swatch the accent is: 'own', a preset's colour, or 'custom'. */
const choice = computed(() => {
  const accent = settings.settings.accent;
  if (accent === '') {
    return 'own';
  }
  return palette.value.accents.some((preset) => preset.color === accent) ? accent : 'custom';
});

/** The colour of one's own, kept while another is chosen so choosing Custom brings it back. */
const custom = ref(choice.value === 'custom' ? settings.settings.accent : palette.value.accent);

const chosenName = computed(() => {
  if (choice.value === 'own') {
    return `${palette.value.name}’s own`;
  }
  if (choice.value === 'custom') {
    return `Custom, ${settings.settings.accent}`;
  }
  return palette.value.accents.find((preset) => preset.color === choice.value)?.name ?? '';
});

function choose(value: string): void {
  settings.update({ accent: value === 'own' ? '' : value === 'custom' ? custom.value : value });
}

function pick(event: Event): void {
  custom.value = (event.target as HTMLInputElement).value.toLowerCase();
  settings.update({ accent: custom.value });
}

// The chosen swatch has a ring; the focused one an outline around that.
const ring =
  'outline-none focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent aria-checked:ring-2 aria-checked:ring-fg aria-checked:ring-offset-2 aria-checked:ring-offset-overlay';
const swatch = `size-6 rounded-full border border-line ${ring}`;
// Custom is a pill with its colour and its name, beside the colour field that sets it.
const customPill = `flex h-6 items-center gap-1.5 rounded-full border border-line pr-2.5 pl-1 text-sm text-fg-muted aria-checked:text-fg ${ring}`;
</script>

<template>
  <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
    <RadioGroupRoot
      id="settings-accent"
      :model-value="choice"
      aria-labelledby="settings-accent-label"
      aria-describedby="settings-accent-hint"
      class="flex items-center gap-3"
      @update:model-value="(value: unknown) => choose(String(value))"
    >
      <RadioGroupItem
        value="own"
        :aria-label="`${palette.name}’s own`"
        :title="`${palette.name}’s own`"
        :class="swatch"
        :style="{ background: palette.accent }"
      />
      <RadioGroupItem
        v-for="preset in palette.accents"
        :key="preset.color"
        :value="preset.color"
        :aria-label="preset.name"
        :title="preset.name"
        :class="swatch"
        :style="{ background: preset.color }"
      />
      <RadioGroupItem
        value="custom"
        :class="customPill"
      >
        <span
          class="size-4 rounded-full border border-line"
          :style="{ background: custom }"
        />
        Custom
      </RadioGroupItem>
    </RadioGroupRoot>
    <input
      type="color"
      :value="custom"
      aria-label="Custom colour"
      title="Pick the custom colour"
      class="h-6 w-10 rounded-sm border border-line bg-bg outline-none focus-visible:border-accent"
      @input="pick"
    >
    <span
      class="text-sm text-fg-muted"
      aria-live="polite"
    >{{ chosenName }}</span>
  </div>
</template>
