import type { Settings } from './settings';

/** A button the frameless window draws for itself. */
export type WindowButton = 'close' | 'minimize' | 'maximize';

/** The window buttons on each side of the title bar, in the order drawn. */
export interface WindowButtons {
  readonly left: readonly WindowButton[];
  readonly right: readonly WindowButton[];
}

const NAMES: readonly string[] = ['close', 'minimize', 'maximize'] satisfies WindowButton[];

/** Close alone on the right: GNOME's own layout, for a desktop that gives none. */
export const DESKTOP_FALLBACK = 'appmenu:close';

/**
 * The buttons a desktop's layout names, as GTK reads it: the left side's
 * items, a colon, then the right side's, each a comma-separated list such as
 * `close,minimize,maximize:` or `appmenu:close`. Without a colon, every item
 * is on the left. Items other than the three buttons (`appmenu`, `icon`,
 * `spacer`) are skipped, and a button named twice is kept where it first
 * appears.
 */
export function parseButtonLayout(layout: string): WindowButtons {
  const colon = layout.indexOf(':');
  const sides = colon === -1 ? [layout, ''] : [layout.slice(0, colon), layout.slice(colon + 1)];
  const seen = new Set<string>();
  const [left, right] = sides.map((side) =>
    side
      .split(',')
      .map((item) => item.trim())
      .filter((item): item is WindowButton => {
        if (!NAMES.includes(item) || seen.has(item)) {
          return false;
        }
        seen.add(item);
        return true;
      }),
  );
  return { left: left ?? [], right: right ?? [] };
}

/**
 * The buttons to draw: the desktop's layout when the setting follows it
 * (GNOME's own when the desktop gives none), else the buttons chosen, on the
 * side chosen. All three sit in macOS's order on the left, and with close
 * outermost on the right.
 */
export function windowButtons(
  settings: Pick<Settings, 'windowButtons' | 'windowControls'>,
  desktopLayout: string | null,
): WindowButtons {
  let buttons: WindowButton[];
  switch (settings.windowButtons) {
    case 'desktop':
      return parseButtonLayout(desktopLayout ?? DESKTOP_FALLBACK);
    case 'none':
      return { left: [], right: [] };
    case 'close':
      buttons = ['close'];
      break;
    case 'all':
      buttons = settings.windowControls === 'left' ? ['close', 'minimize', 'maximize'] : ['minimize', 'maximize', 'close'];
      break;
  }
  return settings.windowControls === 'left' ? { left: buttons, right: [] } : { left: [], right: buttons };
}
