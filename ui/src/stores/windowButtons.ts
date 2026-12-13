import { defineStore } from 'pinia';
import { computed, shallowRef } from 'vue';
import { commands, events } from '@/api/bindings';
import { inDesktopApp } from '@/api/window';
import { windowButtons } from '@/model/windowButtons';
import { useSettings } from './settings';

/**
 * The window buttons the title bar draws: the ones the settings choose, or
 * the desktop's own when they follow it.
 */
export const useWindowButtons = defineStore('windowButtons', () => {
  const settings = useSettings();
  /** The desktop's layout, such as `appmenu:close`; null until read, or when it has none. */
  const desktopLayout = shallowRef<string | null>(null);
  const buttons = computed(() => windowButtons(settings.settings, desktopLayout.value));
  let started = false;

  /** Reads the desktop's layout, and follows it when it changes. */
  function start(): void {
    if (started || !inDesktopApp()) {
      return;
    }
    started = true;
    void commands
      .buttonLayout()
      .then((layout) => {
        desktopLayout.value = layout;
      })
      .catch(() => {});
    void events.buttonLayoutChanged.listen(({ payload }) => {
      desktopLayout.value = payload.layout;
    });
  }

  return { desktopLayout, buttons, start };
});
