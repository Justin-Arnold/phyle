import { describe, expect, it } from 'vitest';
import { appCommandById, appCommands, commandAvailable } from './app';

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

  it('have unique ids', () => {
    expect(new Set(appCommands.map((command) => command.id)).size).toBe(appCommands.length);
  });
});
