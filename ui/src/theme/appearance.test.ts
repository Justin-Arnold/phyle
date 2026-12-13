import { describe, expect, it } from 'vitest';
import {
  DARK_TEXT,
  LIGHT_TEXT,
  PALETTES,
  applyAppearance,
  contrast,
  luminance,
  paletteOf,
  readableOn,
  resolveTheme,
} from './appearance';

/** Just enough of an element for applyAppearance: its data attributes and inline custom properties. */
function fakeRoot() {
  const properties = new Map<string, string>();
  const root = {
    dataset: {} as Record<string, string>,
    style: {
      setProperty: (name: string, value: string) => void properties.set(name, value),
      removeProperty: (name: string) => void properties.delete(name),
    },
  };
  return { root: root as unknown as HTMLElement, dataset: root.dataset, properties };
}

describe('contrast', () => {
  it('measures luminance from black to white', () => {
    expect(luminance('#000000')).toBe(0);
    expect(luminance('#ffffff')).toBeCloseTo(1);
  });

  it('gives 21 for black on white and 1 for a colour on itself', () => {
    expect(contrast('#000000', '#ffffff')).toBeCloseTo(21);
    expect(contrast('#ffffff', '#000000')).toBeCloseTo(21);
    expect(contrast('#88c0d0', '#88c0d0')).toBe(1);
  });

  it('picks dark text on light accents and white on dark ones', () => {
    expect(readableOn('#88c0d0')).toBe(DARK_TEXT);
    expect(readableOn('#ebcb8b')).toBe(DARK_TEXT);
    expect(readableOn('#6e6e6e')).toBe(LIGHT_TEXT);
    expect(readableOn('#1e3a8a')).toBe(LIGHT_TEXT);
  });

  it('keeps every preset accent readable', () => {
    for (const palette of PALETTES) {
      for (const preset of [{ name: 'own', color: palette.accent }, ...palette.accents]) {
        expect(contrast(preset.color, readableOn(preset.color)), preset.name).toBeGreaterThanOrEqual(4.5);
      }
    }
  });
});

describe('themes and palettes', () => {
  it('follows the system for Auto, and the choice otherwise', () => {
    expect(resolveTheme('system', true)).toBe('dark');
    expect(resolveTheme('system', false)).toBe('light');
    expect(resolveTheme('light', true)).toBe('light');
    expect(resolveTheme('dark', false)).toBe('dark');
  });

  it('falls back to Gneiss for a palette that has no stylesheet', () => {
    expect(paletteOf('gneiss').name).toBe('Gneiss');
    expect(paletteOf('nord').id).toBe('gneiss');
  });

  it('offers no red or orange accent', () => {
    const colors = PALETTES.flatMap((palette) => palette.accents.map((preset) => preset.color));
    expect(colors).not.toContain('#bf616a');
    expect(colors).not.toContain('#d08770');
  });
});

describe('applyAppearance', () => {
  it('sets the palette, the theme and an accent with readable text', () => {
    const { root, dataset, properties } = fakeRoot();
    applyAppearance({ appearance: 'light', palette: 'gneiss', accent: '#6e6e6e' }, root);
    expect(dataset).toEqual({ palette: 'gneiss', theme: 'light' });
    expect(properties.get('--palette-accent')).toBe('#6e6e6e');
    expect(properties.get('--palette-on-accent')).toBe(LIGHT_TEXT);
  });

  it('gives the palette its own accent back when the accent is cleared', () => {
    const { root, dataset, properties } = fakeRoot();
    applyAppearance({ appearance: 'dark', palette: 'nord', accent: '#a3be8c' }, root);
    applyAppearance({ appearance: 'dark', palette: 'nord', accent: '' }, root);
    expect(dataset).toEqual({ palette: 'gneiss', theme: 'dark' });
    expect(properties.size).toBe(0);
  });

  it('shows dark for Auto where the system theme is unknown', () => {
    const { root, dataset } = fakeRoot();
    applyAppearance({ appearance: 'system', palette: 'gneiss', accent: '' }, root);
    expect(dataset.theme).toBe('dark');
  });
});
