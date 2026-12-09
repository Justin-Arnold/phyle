import { defineStore } from 'pinia';
import { ref } from 'vue';

/** The settings window's sections, in the order its list shows them. */
export const SETTINGS_SECTIONS = ['appearance', 'files', 'startup', 'safety', 'tools', 'terminal', 'features', 'about'] as const;

export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

/** The settings window: whether it shows, and the section it shows. */
export const useSettingsWindow = defineStore('settingsWindow', () => {
  const shown = ref(false);
  const section = ref<SettingsSection>('appearance');

  /** Shows the window, at `at` if given, else where it was last left. */
  function open(at?: SettingsSection): void {
    if (at) {
      section.value = at;
    }
    shown.value = true;
  }

  /** Closes the window; the dialog gives focus back to where it was. */
  function close(): void {
    shown.value = false;
  }

  return { shown, section, open, close };
});
