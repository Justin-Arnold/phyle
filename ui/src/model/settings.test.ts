import { describe, expect, it } from 'vitest';
import { COLUMN_LIMITS, defaultSettings, parseExtensions, readSettings } from './settings';

describe('readSettings', () => {
  it('gives the defaults for nothing saved', () => {
    expect(readSettings(null)).toEqual(defaultSettings);
    expect(readSettings('nonsense')).toEqual(defaultSettings);
    expect(readSettings([])).toEqual(defaultSettings);
  });

  it('defaults to revealing files with a label and remembers the two preferences independently', () => {
    expect(readSettings({})).toMatchObject({ favoriteFileAction: 'show', showFavoriteFileLabel: true });
    expect(readSettings({ favoriteFileAction: 'bad', showFavoriteFileLabel: false }))
      .toMatchObject({ favoriteFileAction: 'show', showFavoriteFileLabel: false });
    const saved = { favoriteFileAction: 'open', showFavoriteFileLabel: true };
    expect(readSettings(saved)).toMatchObject(saved);
  });

  it('keeps valid values and replaces invalid ones with defaults', () => {
    const settings = readSettings({
      deleteMode: 'permanent',
      dateFormat: 'iso',
      showHidden: true,
      windowButtons: 'some',
      windowControls: 'sideways',
      accent: 'not a colour',
      defaultView: 'grid',
    });
    expect(settings.deleteMode).toBe('permanent');
    expect(settings.dateFormat).toBe('iso');
    expect(settings.showHidden).toBe(true);
    expect(settings.windowButtons).toBe('desktop');
    expect(settings.windowControls).toBe('left');
    expect(settings.accent).toBe('');
    expect(settings.defaultView).toBe('grid');
  });

  it('preserves the macOS look on upgrade and validates saved button styles independently of layout', () => {
    const layout = { windowButtons: 'close', windowControls: 'right' };
    expect(readSettings(layout)).toMatchObject({ ...layout, windowButtonStyle: 'macos' });
    expect(readSettings({ windowButtonStyle: 'unknown' }).windowButtonStyle).toBe('macos');
    for (const windowButtonStyle of ['macos', 'gnome', 'windows']) {
      const saved = { ...layout, windowButtonStyle };
      expect(readSettings(saved)).toMatchObject(saved);
    }
  });

  it('keeps workspaces off and Network on until changed', () => {
    expect(defaultSettings.features).toEqual({ workspaces: false, network: true });
    expect(readSettings({}).features).toEqual({ workspaces: false, network: true });
    expect(readSettings({ features: { workspaces: true } }).features.workspaces).toBe(true);
    expect(readSettings({ features: { workspaces: 'yes' } }).features.workspaces).toBe(false);
    // A saved choice stays, off included.
    expect(readSettings({ features: { network: false } }).features).toEqual({ workspaces: false, network: false });
    expect(readSettings({ features: { network: 1 } }).features.network).toBe(true);
    expect(readSettings({ features: [] }).features).toEqual({ workspaces: false, network: true });
  });

  it('keeps column widths inside their limits', () => {
    const settings = readSettings({ columnWidths: { name: 5, size: 10_000, modified: 'wide' } });
    expect(settings.columnWidths).toEqual({
      name: COLUMN_LIMITS.name.min,
      size: COLUMN_LIMITS.size.max,
      modified: COLUMN_LIMITS.modified.initial,
    });
  });

  it('cleans custom tools and gives repeated ids their own', () => {
    const settings = readSettings({
      customTools: [
        { id: 'resize', name: ' Resize ', command: 'magick {paths}', extensions: '.JPG, png' },
        { id: 'resize', name: 'Again', command: 'x', enabled: false, appliesTo: 'folders' },
        'not a tool',
      ],
    });
    expect(settings.customTools).toEqual([
      { id: 'resize', name: 'Resize', command: 'magick {paths}', enabled: true, appliesTo: 'both', extensions: ['jpg', 'png'] },
      { id: 'resize-2', name: 'Again', command: 'x', enabled: false, appliesTo: 'folders', extensions: [] },
    ]);
  });
});

describe('parseExtensions', () => {
  it('reads lists and text, without dots or repeats', () => {
    expect(parseExtensions(['.JPG', 'jpg', ' png '])).toEqual(['jpg', 'png']);
    expect(parseExtensions('tar.gz, .md  rs')).toEqual(['tar.gz', 'md', 'rs']);
    expect(parseExtensions(42)).toEqual([]);
  });
});
