import { describe, expect, it } from 'vitest';
import { parseChord, resolve } from '@/model/keymap';
import { appCommandById, appCommands, appKeymap, commandAvailable } from './app';

describe('app commands', () => {
  it('leave out a feature’s commands while it’s off', () => {
    const save = appCommandById.get('workspace.save');
    const palette = appCommandById.get('palette.open');
    if (!save || !palette) {
      throw new Error('missing commands');
    }
    expect(save.feature).toBe('workspaces');
    expect(commandAvailable(save, { workspaces: false, network: false })).toBe(false);
    expect(commandAvailable(save, { workspaces: true, network: false })).toBe(true);
    expect(commandAvailable(palette, { workspaces: false, network: false })).toBe(true);
  });

  it('keeps pane focus in the palette without taking desktop shortcuts', () => {
    for (const [side, chord] of [['left', 'Alt+F1'], ['right', 'Alt+F2']] as const) {
      expect(appCommandById.get(`pane.${side}`)?.keys).toEqual([]);
      expect(resolve(appKeymap, parseChord(chord), new Set())).toBeNull();
    }
  });

  it('have unique ids', () => {
    expect(new Set(appCommands.map((command) => command.id)).size).toBe(appCommands.length);
  });

  it('compare the folders on F9, but not while typing', () => {
    expect(resolve(appKeymap, parseChord('F9'), new Set())).toBe('folders.compare');
    expect(resolve(appKeymap, parseChord('F9'), new Set(['input']))).toBeNull();
  });
});
