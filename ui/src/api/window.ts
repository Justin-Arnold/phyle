import { getCurrentWindow } from '@tauri-apps/api/window';

/** True inside Phyle's window; false when the page is open in a browser. */
export function inDesktopApp(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/**
 * Shows the window. It starts hidden so it never shows an empty frame, and
 * the page shows it once the first render is in.
 */
export async function showWindow(): Promise<void> {
  if (!inDesktopApp()) {
    return;
  }

  try {
    await getCurrentWindow().show();
  } catch {
    // Rust shows the window itself if the page never does.
  }
}

/** The edges and corners a window can be resized from. */
export type WindowEdge = 'North' | 'NorthEast' | 'East' | 'SouthEast' | 'South' | 'SouthWest' | 'West' | 'NorthWest';

/** The window actions the frameless window draws itself, each a no-op in a browser. */
export const windowActions = {
  minimize: () => (inDesktopApp() ? getCurrentWindow().minimize() : Promise.resolve()),
  toggleMaximize: () => (inDesktopApp() ? getCurrentWindow().toggleMaximize() : Promise.resolve()),
  /** Hands the window to the compositor to move, while the pointer's button is held. */
  startDragging: () => (inDesktopApp() ? getCurrentWindow().startDragging() : Promise.resolve()),
  /** Closes the window; Rust saves its size first. */
  close: () => (inDesktopApp() ? getCurrentWindow().close() : Promise.resolve()),
  startResizing: (edge: WindowEdge) =>
    inDesktopApp() ? getCurrentWindow().startResizeDragging(edge) : Promise.resolve(),
  isMaximized: () => (inDesktopApp() ? getCurrentWindow().isMaximized() : Promise.resolve(false)),
  /** Calls `listener` whenever the window is resized; returns a function that stops it. */
  onResized(listener: () => void): () => void {
    if (!inDesktopApp()) {
      return () => {};
    }
    let stop: (() => void) | null = null;
    let stopped = false;
    void getCurrentWindow()
      .onResized(listener)
      .then((unlisten) => {
        if (stopped) {
          unlisten();
        } else {
          stop = unlisten;
        }
      });
    return () => {
      stopped = true;
      stop?.();
    };
  },
};
