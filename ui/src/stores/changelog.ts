import { getVersion } from '@tauri-apps/api/app';
import { defineStore } from 'pinia';
import { computed, ref, watch } from 'vue';
import { commands } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { progressFor, series, type Progress } from '@/model/changelog';
import { useSettingsWindow } from './settingsWindow';
import { useNotices } from './notices';
import { releases } from '../../../changelog';
import { compareVersions, isVersion } from '../../../changelog/model';

const KEY = 'ui:changelog';

export const useChangelog = defineStore('changelog', () => {
  const settings = useSettingsWindow();
  const notices = useNotices();
  const version = ref('');
  const pending = ref<string | null>(null);
  // Keep the range visible for the whole visit, even after acknowledging it.
  const readingSince = ref<string | null>(null);
  const about = computed(() => settings.shown && settings.section === 'about');
  const history = computed(() => releases.filter(r => !version.value || compareVersions(r.version, version.value) <= 0));
  const label = computed(() => pending.value ? 'What’s new in ' + series(version.value) : '');

  let writes = Promise.resolve();
  function save(value: Progress): void {
    // A quick dismissal must be written after the initial upgrade.
    writes = writes.then(async () => {
      try {
        await call(commands.prefsSave(KEY, value));
      } catch (error) {
        notices.failed('Couldn’t save changelog progress', error);
      }
    });
  }

  function dismiss(): void {
    if (!pending.value) return;
    pending.value = null;
    save({ highest: version.value, since: null });
  }

  watch([about, pending], ([open, since]) => {
    if (!open) {
      readingSince.value = null;
    } else if (since) {
      readingSince.value = since;
      dismiss();
    }
  });

  async function load(): Promise<void> {
    if (!inDesktopApp()) return;
    try {
      const installed = await getVersion();
      if (!isVersion(installed)) return;
      version.value = installed;
      const saved = await call(commands.prefsLoad(KEY));
      const progress = progressFor(installed, saved);
      if (progress.highest !== installed) return;
      if (!saved || typeof saved !== 'object' || !('highest' in saved) || saved.highest !== installed) {
        save(progress);
      }
      pending.value = progress.since;
    } catch {
      // Missing version or preferences: keep About usable without a spurious notice.
    }
  }

  void load();
  return { version, history, label, readingSince, dismiss };
});
