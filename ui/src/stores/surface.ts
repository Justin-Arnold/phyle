import { defineStore } from 'pinia';
import { computed, ref } from 'vue';

export const diskBuild = typeof window !== 'undefined' && '__PHYLE_DISK__' in window;

// The cleanup list can be opened from either view. Leaving a view never
// clears its selection, scans or collected items.
export const useSurface = defineStore('surface', () => {
  const disk = ref(diskBuild);
  const diskExpanded = ref(true);
  const toolsExpanded = ref(true);
  const cleanup = ref(false);
  const files = computed(() => !disk.value && !cleanup.value);
  function showFiles(): void {
    cleanup.value = false;
    disk.value = false;
  }
  function showDisk(): void {
    cleanup.value = false;
    disk.value = true;
  }
  return { disk, diskExpanded, toolsExpanded, cleanup, files, showFiles, showDisk };
});
