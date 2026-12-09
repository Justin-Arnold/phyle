import { defineStore } from 'pinia';
import { ref } from 'vue';

/** Whether the command palette is open. */
export const usePalette = defineStore('palette', () => {
  const open = ref(false);
  return {
    open,
    show: () => {
      open.value = true;
    },
    hide: () => {
      open.value = false;
    },
  };
});
