import { describe, expect, it } from 'vitest';
import { COLUMN_LIMITS, defaultSettings, fitColumns, parseExtensions, readSettings } from './settings';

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

  it('migrates shared widths to each side, keeping limits and unrelated preferences', () => {
    const settings = readSettings({ columnWidths: { name: 5, size: 10_000, modified: 'wide' } });
    const bounded = { size: COLUMN_LIMITS.size.max, modified: COLUMN_LIMITS.modified.initial };
    expect(settings.columnWidths).toEqual({ left: bounded, right: bounded });
    const old = { size: 106, modified: 211 };
    const upgraded = readSettings({ columnWidths: old, showHidden: true });
    expect(upgraded.columnWidths).toEqual({ left: old, right: old });
    const right = { size: 80, modified: 123 };
    const next = { ...upgraded, columnWidths: { ...upgraded.columnWidths, right } };
    expect(readSettings(JSON.parse(JSON.stringify(next)))).toEqual(next);
    expect(readSettings({ columnWidths: { left: null, right: { size: -1, modified: 155 } } }).columnWidths)
      .toEqual({ left: defaultSettings.columnWidths.left, right: { size: 72, modified: 155 } });
  });

  it('fits the date and size before hiding either and never changes the preferred widths', () => {
    const saved = { size: 120, modified: 240 };
    expect(fitColumns(600, saved)).toEqual(saved);
    expect(fitColumns(500, saved)).toEqual({ size: 94, modified: 166 });
    expect(fitColumns(416, saved)).toEqual({ size: 72, modified: 104 });
    expect(fitColumns(325, saved)).toEqual({ size: 93, modified: 0 });
    expect(fitColumns(302, saved)).toEqual({ size: 0, modified: 0 });
    expect(fitColumns(700, saved)).toEqual({ size: 120, modified: 240 });
  });

  it('only enables capped temporary storage with an explicit opt-in', () => {
    expect(readSettings({ outputSpill: 'true' })).toMatchObject({ outputSpill: false, outputDisk: 200 });
    expect(readSettings({ outputSpill: true, outputDisk: 800 })).toMatchObject({ outputSpill: true, outputDisk: 512 });
  });

  it('bounds capture memory and restores defaults for invalid numbers', () => {
    expect(readSettings({ outputPerRun: -5, outputSession: 2000 })).toMatchObject({ outputPerRun: 1, outputSession: 1024 });
    expect(readSettings({ outputPerRun: NaN, outputSession: '1' })).toMatchObject({ outputPerRun: 10, outputSession: 50 });
  });

  it('keeps trailing spaces in a standalone tool working directory',()=>{
    const settings=readSettings({customTools:[{name:'List',command:'ls',input:'none',workingDirectory:'/data/folder '}]});
    expect(settings.customTools[0]?.workingDirectory).toBe('/data/folder ');
  });

  it('cleans custom tools and gives repeated ids their own', () => {
    const settings = readSettings({
      customTools: [
        { id: 'resize', name: ' Resize ', command: 'magick {paths}', extensions: '.JPG, png' },
        { id: 'resize', name: 'Again', command: 'x', enabled: false, appliesTo: 'folders' },
        'not a tool',
      ],
    });
    expect(settings.customTools.every(t => t.mode === 'direct' && t.hold === 'onFailure')).toBe(true);
    expect(settings.customTools.map(({ input, workingDirectory }) => [input, workingDirectory])).toEqual([
      ['selection', ''], ['selection', ''],
    ]);
    expect(settings.customTools).toMatchObject([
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
