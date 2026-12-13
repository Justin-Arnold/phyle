import { shallowRef } from 'vue';
import type { PaneId } from '@/stores/pane';

/** Where a tab being dragged would land: a pane's strip, before the tab at `index`. */
export interface TabDrop {
  readonly pane: PaneId;
  readonly index: number;
}

/** Shared by both panes' tab strips, so a tab can be dragged from one to the other. */
export const tabDrop = shallowRef<TabDrop | null>(null);

/** The strip and position under a point, from the tabs' midpoints. */
export function tabDropAt(x: number, y: number): TabDrop | null {
  const strip = document.elementFromPoint(x, y)?.closest<HTMLElement>('[data-tab-strip]');
  const pane = strip?.dataset.tabStrip;
  if (!strip || (pane !== 'left' && pane !== 'right')) {
    return null;
  }
  const tabs = [...strip.querySelectorAll<HTMLElement>('[data-tab-index]')];
  const index = tabs.findIndex((tab) => {
    const box = tab.getBoundingClientRect();
    return x < box.left + box.width / 2;
  });
  return { pane, index: index === -1 ? tabs.length : index };
}
