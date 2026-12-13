import { defineStore } from 'pinia';
import { computed, ref, shallowRef } from 'vue';
import { clearSelection, moveBy } from '@/model/selection';
import { usePane, type PaneId } from './pane';
import { useWorkspace } from './workspace';

/** Where a video or recording had got to, so it carries on between the preview panel and Quick Look. */
export interface Playback {
  readonly path: string;
  /** The time it was at, in seconds. */
  readonly time: number;
  readonly playing: boolean;
}

/** Quick Look: the focused item of a pane shown large, stepping through the pane's items. */
export const useQuickLook = defineStore('quickLook', () => {
  const paneId = ref<PaneId | null>(null);
  const pane = computed(() => (paneId.value === null ? null : usePane(paneId.value)));
  /** What the preview panel handed over as Quick Look opened. */
  const playback = shallowRef<Playback | null>(null);
  /** Quick Look's own video or recording, once it shows one; where it has got to is read from it. */
  let player: { readonly path: string; readonly element: HTMLMediaElement } | null = null;

  /** Shows the focused item of a pane, if it has one. */
  function show(id: PaneId): void {
    if (usePane(id).focused) {
      // Only what the preview panel hands over as it opens carries on; anything older starts again.
      playback.value = null;
      player = null;
      paneId.value = id;
    }
  }

  /** The preview panel's playback, handed over as Quick Look opens on the same item. */
  function keepPlayback(found: Playback): void {
    playback.value = found;
  }

  /** Quick Look's media for the item at `path`, so the panel can take back where it got to. */
  function setPlayer(path: string, element: HTMLMediaElement): void {
    player = { path, element };
  }

  /** Where the item at `path` has got to: in Quick Look, or else where the panel handed it over. */
  function playbackOf(path: string): Playback | null {
    if (player?.path === path) {
      return { path, time: player.element.currentTime, playing: !player.element.paused };
    }
    return playback.value?.path === path ? playback.value : null;
  }

  /** Closes Quick Look, giving the pane its focus back. */
  function close(): void {
    const id = paneId.value;
    paneId.value = null;
    if (id !== null) {
      requestAnimationFrame(() => useWorkspace().focusPane(id));
    }
  }

  /** Moves to the next or previous item; the pane's cursor follows. */
  function step(delta: number): void {
    pane.value?.select((sel, paths) => moveBy(clearSelection(sel), paths, delta));
  }

  return {
    paneId,
    open: computed(() => paneId.value !== null),
    entry: computed(() => pane.value?.focused ?? null),
    position: computed(() => ({ index: pane.value?.selection.cursor ?? -1, count: pane.value?.visible.length ?? 0 })),
    show,
    close,
    step,
    keepPlayback,
    setPlayer,
    playbackOf,
  };
});
