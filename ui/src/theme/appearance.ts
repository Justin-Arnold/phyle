// Applies the appearance settings to the page: which palette and theme the
// stylesheets select on, and the accent colour when it is set.

import type { Settings } from '@/model/settings';

export type Theme = 'light' | 'dark';

export interface AccentPreset {
  readonly name: string;
  readonly color: string;
}

export interface Palette {
  readonly id: string;
  readonly name: string;
  /** The themes the palette has colours for. */
  readonly themes: readonly Theme[];
  /** The palette's own accent, which an empty accent setting keeps. */
  readonly accent: string;
  /** Accents to pick from, taken from the palette's tag colours. */
  readonly accents: readonly AccentPreset[];
}

/**
 * The palettes a stylesheet exists for, with their colours as gneiss.css has
 * them. Red and orange aren't offered as accents: they mean errors and
 * destruction.
 */
export const PALETTES: readonly Palette[] = [
  {
    id: 'gneiss',
    name: 'Gneiss',
    themes: ['dark'],
    accent: '#88c0d0',
    accents: [
      { name: 'Blue', color: '#81a1c1' },
      { name: 'Green', color: '#a3be8c' },
      { name: 'Yellow', color: '#ebcb8b' },
      { name: 'Purple', color: '#b48ead' },
      { name: 'Gray', color: '#6e6e6e' },
    ],
  },
];

/** Text colours for on an accent: the palettes' dark background, and white. */
export const DARK_TEXT = '#1c1c1c';
export const LIGHT_TEXT = '#ffffff';

/** The palette called `id`, or the default one for an unknown id. */
export function paletteOf(id: string): Palette {
  return PALETTES.find((palette) => palette.id === id) ?? (PALETTES[0] as Palette);
}

/** The theme to show: the one chosen, or the system's for 'system'. */
export function resolveTheme(appearance: Settings['appearance'], systemPrefersDark: boolean): Theme {
  if (appearance === 'system') {
    return systemPrefersDark ? 'dark' : 'light';
  }
  return appearance;
}

/** The relative luminance of a #rrggbb colour, from 0 for black to 1 for white (WCAG 2). */
export function luminance(hex: string): number {
  const channels = [1, 3, 5].map((start) => Number.parseInt(hex.slice(start, start + 2), 16) / 255);
  const [red = 0, green = 0, blue = 0] = channels.map((value) =>
    value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4,
  );
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

/** The contrast ratio between two #rrggbb colours, from 1 to 21. */
export function contrast(first: string, second: string): number {
  const [light, dark] = [luminance(first), luminance(second)].sort((a, b) => b - a) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

/** Dark or white text, whichever reads better on `accent`. */
export function readableOn(accent: string): string {
  return contrast(accent, DARK_TEXT) >= contrast(accent, LIGHT_TEXT) ? DARK_TEXT : LIGHT_TEXT;
}

type Appearance = Pick<Settings, 'appearance' | 'palette' | 'accent'>;

const SYSTEM_DARK = '(prefers-color-scheme: dark)';

/** The settings last applied, which a change of the system's theme applies again. */
let applied: { settings: Appearance; root: HTMLElement } | null = null;
let followingSystem = false;

function systemQuery(): MediaQueryList | null {
  return typeof matchMedia === 'function' ? matchMedia(SYSTEM_DARK) : null;
}

/** Re-applies the last settings when the system switches between light and dark, for Auto. */
function followSystem(): void {
  if (followingSystem) {
    return;
  }
  const query = systemQuery();
  if (query) {
    followingSystem = true;
    query.addEventListener('change', () => {
      if (applied?.settings.appearance === 'system') {
        applyAppearance(applied.settings, applied.root);
      }
    });
  }
}

/**
 * Sets the page's appearance from the settings: `data-palette` and
 * `data-theme` on the root element, and the accent as `--palette-accent`
 * with a readable `--palette-on-accent`. An empty accent removes the
 * override, giving back the palette's own. With Auto, a later change of the
 * system's theme is applied too.
 */
export function applyAppearance(settings: Appearance, root: HTMLElement = document.documentElement): void {
  applied = { settings, root };
  followSystem();
  const theme = resolveTheme(settings.appearance, systemQuery()?.matches ?? true);
  root.dataset.palette = paletteOf(settings.palette).id;
  root.dataset.theme = theme;
  if (settings.accent) {
    root.style.setProperty('--palette-accent', settings.accent);
    root.style.setProperty('--palette-on-accent', readableOn(settings.accent));
  } else {
    root.style.removeProperty('--palette-accent');
    root.style.removeProperty('--palette-on-accent');
  }
}
