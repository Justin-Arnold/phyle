import { describe, expect, it } from 'vitest';
import { EDITOR_PRESETS, PATH_PLACEHOLDER, presetFor } from './editorPresets';
import { readSettings } from './settings';

describe('editor presets', () => {
  it('passes the file to every editor through %path%', () => {
    for (const preset of EDITOR_PRESETS) {
      expect(preset.command, preset.name).toContain(PATH_PLACEHOLDER);
    }
  });

  it('has one of each, by id, name and command', () => {
    const unique = (values: string[]) => new Set(values).size;
    expect(unique(EDITOR_PRESETS.map((preset) => preset.id))).toBe(EDITOR_PRESETS.length);
    expect(unique(EDITOR_PRESETS.map((preset) => preset.name))).toBe(EDITOR_PRESETS.length);
    expect(unique(EDITOR_PRESETS.map((preset) => preset.command))).toBe(EDITOR_PRESETS.length);
  });

  it('keeps every command as the settings store it', () => {
    for (const preset of EDITOR_PRESETS) {
      expect(readSettings({ editorCommand: preset.command }).editorCommand).toBe(preset.command);
    }
  });

  it('names the preset a command is, ignoring space around it', () => {
    expect(presetFor('code %path%')?.name).toBe('VS Code');
    expect(presetFor('  kate %path% ')?.id).toBe('kate');
    expect(presetFor('code --wait %path%')).toBeNull();
    expect(presetFor('')).toBeNull();
  });
});
