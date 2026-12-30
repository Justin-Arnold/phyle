import { defineStore } from 'pinia';
import { computed, ref, shallowRef, watch } from 'vue';
import { useSurface } from './surface';
import { defaultLayout, LAYOUT_LIMITS, type LayoutSession } from '@/model/session';

const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));

/** How the window is laid out: the sidebar, the panes and the preview; saved with the session. */
export const useLayout = defineStore('layout', () => {
  const layout = shallowRef<LayoutSession>(defaultLayout);
  /** The preview panel's tab: the item's info, the jobs at work, or the log. */
  type Tab = 'info' | 'work' | 'log';
  const surface = useSurface();
  const filesTab = ref<Tab>('info');
  const diskTab = ref<Tab>('info');
  const previewTab = computed({
    get: () => surface.files ? filesTab.value : diskTab.value,
    set: (value: Tab) => { (surface.files ? filesTab : diskTab).value = value; },
  });
  // Reserve room for the tree and ranking. Disk panel overrides expire
  // when Files returns, so automatic collapse never changes the saved layout.
  const windowWidth = ref(0);
  const diskWidth = ref<number>();
  const diskVisible = ref<boolean>();
  const previewWidth = computed(() => surface.files ? layout.value.previewWidth : diskWidth.value ?? layout.value.previewWidth);
  const tight = computed(() => {
    const sidebar = layout.value.sidebarVisible ? layout.value.sidebarWidth : 0;
    return windowWidth.value > 0 && windowWidth.value - sidebar - previewWidth.value < 800;
  });
  const previewVisible = computed(() => surface.files ? layout.value.previewVisible
    : diskVisible.value ?? (layout.value.previewVisible && !tight.value));
  const overlay = computed(() => !surface.files && tight.value && previewVisible.value);
  watch(() => surface.files, (files) => {
    if (files) {
      diskWidth.value = undefined;
      diskVisible.value = undefined;
      diskTab.value = 'info';
    }
  }, { flush: 'sync' });
  /** A file whose checksum the Info tab computes, ready to verify, once it shows that file. */
  const checksumWanted = ref<string | null>(null);

  function set(next: Partial<LayoutSession>): void {
    layout.value = { ...layout.value, ...next };
  }

  return {
    layout,
    sidebarVisible: computed(() => layout.value.sidebarVisible),
    sidebarWidth: computed(() => layout.value.sidebarWidth),
    set,
    toggleSidebar: () => set({ sidebarVisible: !layout.value.sidebarVisible }),
    setSidebarWidth: (width: number) =>
      set({ sidebarWidth: Math.round(clamp(width, LAYOUT_LIMITS.sidebarWidth.min, LAYOUT_LIMITS.sidebarWidth.max)) }),
    resetSidebarWidth: () => set({ sidebarWidth: LAYOUT_LIMITS.sidebarWidth.initial }),
    previewTab,
    windowWidth,
    overlay,
    previewVisible,
    previewWidth,
    togglePreview: () => {
      if (surface.files) set({ previewVisible: !layout.value.previewVisible });
      else diskVisible.value = !previewVisible.value;
    },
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
    setPreviewWidth: (width: number) => {
      const value = Math.round(clamp(width, LAYOUT_LIMITS.previewWidth.min, LAYOUT_LIMITS.previewWidth.max));
      if (surface.files) set({ previewWidth: value });
      else {
        const available = windowWidth.value - (layout.value.sidebarVisible ? layout.value.sidebarWidth : 0) - 800;
        diskWidth.value = available >= LAYOUT_LIMITS.previewWidth.min ? Math.min(value, available) : value;
      }
    },
    split: computed(() => layout.value.split),
    setSplit: (percent: number) => set({ split: clamp(percent, LAYOUT_LIMITS.split.min, LAYOUT_LIMITS.split.max) }),
    resetSplit: () => set({ split: LAYOUT_LIMITS.split.initial }),
  };
});
