import { describe, expect, it } from 'vitest';
import { formatChord, parseChord, resolve } from '@/model/keymap';
import { appCommands, appKeymapConflicts } from './app';
import { paneCommands, paneKeymap, paneKeymapConflicts } from './pane';

describe('pane commands', () => {
  it('have no two commands on the same keys', () => {
    expect(paneKeymapConflicts).toEqual([]);
  });

  it('have unique ids', () => {
    const ids = paneCommands.map((command) => command.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('resolve only inside a pane', () => {
    const inPane = new Set(['pane']);
    const elsewhere = new Set<string>();
    expect(resolve(paneKeymap, parseChord('ArrowDown'), inPane)).toBe('cursor.next');
    expect(resolve(paneKeymap, parseChord('ArrowDown'), elsewhere)).toBeNull();
    expect(paneCommands.every((command) => ['pane', 'pane && grid', 'pane && list'].includes(command.when ?? ''))).toBe(true);
  });

  it('open and close folders in place with → and ← only in a list', () => {
    expect(resolve(paneKeymap, parseChord('ArrowRight'), new Set(['pane', 'list']))).toBe('outline.expand');
    expect(resolve(paneKeymap, parseChord('ArrowLeft'), new Set(['pane', 'list']))).toBe('outline.collapse');
    expect(resolve(paneKeymap, parseChord('ArrowLeft'), new Set(['pane', 'columns']))).toBeNull();
  });

  it('move by a card with ← and → only in a grid', () => {
    expect(resolve(paneKeymap, parseChord('ArrowRight'), new Set(['pane']))).toBeNull();
    expect(resolve(paneKeymap, parseChord('ArrowRight'), new Set(['pane', 'grid']))).toBe('cursor.right');
    expect(resolve(paneKeymap, parseChord('Shift+ArrowLeft'), new Set(['pane', 'grid']))).toBe('extend.left');
    expect(resolve(paneKeymap, parseChord('ArrowDown'), new Set(['pane', 'grid']))).toBe('cursor.next');
  });

  it("don't share keys with the app-wide commands", () => {
    const appKeys = new Set(appCommands.flatMap((command) => command.keys.map((key) => formatChord(parseChord(key)))));
    const shared = paneCommands.flatMap((command) => command.keys.map((key) => formatChord(parseChord(key)))).filter((key) => appKeys.has(key));
    expect(shared).toEqual([]);
    expect(appKeymapConflicts).toEqual([]);
  });

  it('keep the numpad and the main keyboard apart where they differ', () => {
    const inPane = new Set(['pane']);
    expect(resolve(paneKeymap, parseChord('Alt+Num+'), inPane)).toBe('select.same-extension');
    expect(resolve(paneKeymap, parseChord('Num*'), inPane)).toBe('select.invert');
    expect(resolve(paneKeymap, parseChord('*'), inPane)).toBe('select.invert');
  });
});
