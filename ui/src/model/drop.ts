import { isSameOrInside, parentOf } from './paths';

export type DropMode = 'copy' | 'move';

export interface DropModifiers {
  readonly ctrl: boolean;
  readonly alt: boolean;
  readonly shift: boolean;
}

/**
 * Whether items dragged from `paths` may be dropped into `folder`. Not into
 * one of the dragged folders or anything inside them, and not into the folder
 * every dragged item already sits in.
 */
export function canDropInto(folder: string, paths: readonly string[]): boolean {
  if (paths.length === 0 || folder === '') {
    return false;
  }
  if (paths.some((path) => isSameOrInside(folder, path))) {
    return false;
  }
  return !paths.every((path) => parentOf(path) === folder);
}

/**
 * Copy or move: Ctrl or Alt copies and Shift moves. Otherwise items move
 * within one device and copy between devices, as other file managers do.
 */
export function dropMode(modifiers: DropModifiers, sameDevice: boolean): DropMode {
  if (modifiers.ctrl || modifiers.alt) {
    return 'copy';
  }
  if (modifiers.shift) {
    return 'move';
  }
  return sameDevice ? 'move' : 'copy';
}

/** How far the pointer must travel, in pixels, before a press becomes a drag. */
export const DRAG_THRESHOLD = 5;

export function passedDragThreshold(fromX: number, fromY: number, toX: number, toY: number): boolean {
  return Math.hypot(toX - fromX, toY - fromY) >= DRAG_THRESHOLD;
}
