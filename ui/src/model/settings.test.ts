import { describe, expect, it } from 'vitest';
import { COLUMN_LIMITS, defaultSettings, parseExtensions, readSettings, settingsFromCurrentUi } from './settings';

describe('readSettings', () => {
  it('gives the defaults for nothing saved', () => {
    expect(readSettings(null)).toEqual(defaultSettings);
    expect(readSettings('nonsense')).toEqual(defaultSettings);
    expect(readSettings([])).toEqual(defaultSettings);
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

  it('keeps features off unless turned on', () => {
    expect(defaultSettings.features.workspaces).toBe(false);
    expect(readSettings({}).features.workspaces).toBe(false);
    expect(readSettings({ features: { workspaces: true } }).features.workspaces).toBe(true);
    expect(readSettings({ features: { workspaces: 'yes' } }).features.workspaces).toBe(false);
    expect(readSettings({ features: [] }).features.workspaces).toBe(false);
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

describe('settingsFromCurrentUi', () => {
  it('maps the current interface’s field names', () => {
    const settings = settingsFromCurrentUi({
      appearanceMode: 'dark',
      colorScheme: 'nord',
      accentColor: '#88C0D0',
      defaultViewMode: 'columns',
      dateFormat: 'long',
      showHiddenFiles: true,
      alternateRowColors: false,
      restoreSession: false,
      confirmDelete: false,
      deleteMode: 'permanent',
      windowControlsPosition: 'right',
      transferParallelism: 'off',
      editorCommand: 'zeditor %path%',
      terminalCommand: 'kitty --directory {dir}',
      customTools: [{ id: 't', name: 'T', command: 'c', extensions: 'md' }],
      listColumnWidths: { name: 300, size: 100, modifiedAt: 200 },
    });
    expect(settings).toEqual({
      appearance: 'dark',
      palette: 'nord',
      accent: '#88c0d0',
      defaultView: 'columns',
      dateFormat: 'long',
      showHidden: true,
      alternateRows: false,
      restoreSession: false,
      confirmDelete: false,
      deleteMode: 'permanent',
      windowButtons: 'desktop',
      windowControls: 'right',
      parallelTransfers: 'off',
      editorCommand: 'zeditor %path%',
      terminalCommand: 'kitty --directory {dir}',
      customTools: [{ id: 't', name: 'T', command: 'c', enabled: true, appliesTo: 'both', extensions: ['md'] }],
      // The old interface had no workspaces switch, so they start off.
      features: { workspaces: false },
      columnWidths: { name: 300, size: 100, modified: 200 },
    });
  });

  it('gives the defaults when the current interface saved nothing', () => {
    expect(settingsFromCurrentUi(undefined)).toEqual(defaultSettings);
  });
});

describe('parseExtensions', () => {
  it('reads lists and text, without dots or repeats', () => {
    expect(parseExtensions(['.JPG', 'jpg', ' png '])).toEqual(['jpg', 'png']);
    expect(parseExtensions('tar.gz, .md  rs')).toEqual(['tar.gz', 'md', 'rs']);
    expect(parseExtensions(42)).toEqual([]);
  });
});
