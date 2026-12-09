import { defineStore } from 'pinia';
import { ref } from 'vue';

/** Whether the keyboard shortcuts list is showing. */
export const useHelp = defineStore('help', () => {
  const shortcutsOpen = ref(false);
  return {
    shortcutsOpen,
    showShortcuts: () => {
      shortcutsOpen.value = true;
    },
    hideShortcuts: () => {
      shortcutsOpen.value = false;
    },
  };
});
