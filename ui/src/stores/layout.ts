import { defineStore } from 'pinia';
import { computed, ref, shallowRef } from 'vue';
import { defaultLayout, LAYOUT_LIMITS, type LayoutSession } from '@/model/session';

const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));

/** How the window is laid out: the sidebar, the panes and the preview; saved with the session. */
export const useLayout = defineStore('layout', () => {
  const layout = shallowRef<LayoutSession>(defaultLayout);
  /** The preview panel's tab: the item's info, the jobs at work, or the log. */
  const previewTab = ref<'info' | 'work' | 'log'>('info');
  /** A file whose checksum the Info tab computes, ready to verify, once it shows that file. */
  const checksumWanted = ref<string | null>(null);

  function set(next: Partial<LayoutSession>): void {
    layout.value = { ...layout.value, ...next };
  }

  return {
    layout,
    sidebarVisible: computed(() => layout.value.sidebarVisible),
    sidebarWidth: computed(() => layout.value.sidebarWidth),
    // Reserve 400px for the panes and 280px for Info when both panels are
    // open. The saved widths take effect again as the window grows.
    sidebarSize: computed(() => {
      const width = layout.value.sidebarWidth + 'px';
      return layout.value.previewVisible ? 'min(' + width + ', max(280px, 100vw - 680px))' : width;
    }),
    set,
    toggleSidebar: () => set({ sidebarVisible: !layout.value.sidebarVisible }),
    setSidebarWidth: (width: number) =>
      set({ sidebarWidth: Math.round(clamp(width, LAYOUT_LIMITS.sidebarWidth.min, LAYOUT_LIMITS.sidebarWidth.max)) }),
    resetSidebarWidth: () => set({ sidebarWidth: LAYOUT_LIMITS.sidebarWidth.initial }),
    previewTab,
    previewVisible: computed(() => layout.value.previewVisible),
    previewWidth: computed(() => layout.value.previewWidth),
    togglePreview: () => set({ previewVisible: !layout.value.previewVisible }),
    /** Shows the preview panel on its Info tab. */
    showPreview: () => {
      previewTab.value = 'info';
      set({ previewVisible: true });
    },
    checksumWanted,
    /** Shows the preview panel's Info tab and computes the checksum of the file at `path` there. */
    showChecksum: (path: string) => {
      previewTab.value = 'info';
      set({ previewVisible: true });
      checksumWanted.value = path;
    },
    setPreviewWidth: (width: number) =>
      set({ previewWidth: Math.round(clamp(width, LAYOUT_LIMITS.previewWidth.min, LAYOUT_LIMITS.previewWidth.max)) }),
    split: computed(() => layout.value.split),
    setSplit: (percent: number) => set({ split: clamp(percent, LAYOUT_LIMITS.split.min, LAYOUT_LIMITS.split.max) }),
    resetSplit: () => set({ split: LAYOUT_LIMITS.split.initial }),
  };
});
