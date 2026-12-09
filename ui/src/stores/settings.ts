import { defineStore } from 'pinia';
import { ref, shallowRef } from 'vue';
import { commands, type Value } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { defaultSettings, readSettings, settingsFromCurrentUi, type Settings } from '@/model/settings';

const KEY = 'ui:settings';
const SAVE_AFTER_MS = 300;

/** The new interface's settings, loaded from and saved to the backend. */
export const useSettings = defineStore('settings', () => {
  const settings = shallowRef<Settings>(defaultSettings);
  const loaded = ref(false);
  let pendingSave: ReturnType<typeof setTimeout> | null = null;

  async function save(): Promise<void> {
    if (inDesktopApp()) {
      await call(commands.prefsSave(KEY, settings.value as unknown as Value));
    }
  }

  /**
   * Loads the settings. The first time there are none, the current
   * interface's settings are carried over once and saved as the new ones.
   */
  async function load(): Promise<void> {
    if (inDesktopApp()) {
      try {
        const saved = await call(commands.prefsLoad(KEY));
        if (saved !== null) {
          settings.value = readSettings(saved);
        } else {
          const current = await call(commands.settingsLoad()).catch(() => null);
          settings.value = settingsFromCurrentUi(current);
          await save();
        }
      } catch {
        // Unreadable settings leave the defaults in place.
      }
    }
    loaded.value = true;
  }

  /** Changes some settings and saves them shortly after. */
  function update(change: Partial<Settings>): void {
    settings.value = readSettings({ ...settings.value, ...change });
    if (pendingSave !== null) {
      clearTimeout(pendingSave);
    }
    pendingSave = setTimeout(() => {
      pendingSave = null;
      void save().catch(() => {});
    }, SAVE_AFTER_MS);
  }

  return { settings, loaded, load, update };
});
