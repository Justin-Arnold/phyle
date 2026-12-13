import { windowActions } from '@/api/window';
import { passedDragThreshold } from '@/model/drop';

/** The attribute that makes an element inside the title bar move the window too, as the bar's own space does. */
export const WINDOW_DRAG_ATTRIBUTE = 'data-window-drag';

/**
 * Handlers that move the window by the title bar, and maximize or restore it
 * on a double click. A press moves the window only once it has travelled past
 * the drag threshold. Asking the compositor to move the window on the press
 * itself, as Tauri's drag regions do, makes a tiling compositor such as
 * Hyprland lift the window out of its tile for a moment on every click.
 *
 * Only presses on the bar's own space, or on an element marked with
 * {@link WINDOW_DRAG_ATTRIBUTE}, count: the bar's buttons and menus take
 * their own presses.
 */
export function windowDragHandlers() {
  let press: { readonly id: number; readonly x: number; readonly y: number } | null = null;

  function onDragSpace(event: Event): boolean {
    const target = event.target;
    return target === event.currentTarget || (target instanceof Element && target.hasAttribute(WINDOW_DRAG_ATTRIBUTE));
  }

  function onPointerdown(event: PointerEvent): void {
    if (event.button !== 0 || !onDragSpace(event)) {
      return;
    }
    press = { id: event.pointerId, x: event.clientX, y: event.clientY };
    // Moves keep coming here when the pointer leaves the bar before the threshold.
    try {
      (event.currentTarget as Element).setPointerCapture(event.pointerId);
    } catch {
      // A pointer the page can't capture still moves the window while it's over the bar.
    }
  }

  function onPointermove(event: PointerEvent): void {
    if (press === null || event.pointerId !== press.id) {
      return;
    }
    if (passedDragThreshold(press.x, press.y, event.clientX, event.clientY)) {
      const element = event.currentTarget as Element;
      if (element.hasPointerCapture(press.id)) {
        element.releasePointerCapture(press.id);
      }
      press = null;
      void windowActions.startDragging();
    }
  }

  function onPointerup(): void {
    press = null;
  }

  function onDblclick(event: MouseEvent): void {
    if (event.button === 0 && onDragSpace(event)) {
      void windowActions.toggleMaximize();
    }
  }

  return { onPointerdown, onPointermove, onPointerup, onPointercancel: onPointerup, onDblclick };
}
