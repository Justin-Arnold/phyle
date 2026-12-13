import { describe, expect, it } from 'vitest';
import { commonParent, toolsFor } from './customTools';
import type { CustomTool } from './settings';

const tool = (change: Partial<CustomTool>): CustomTool => ({
  id: 't',
  name: 'Tool',
  command: 'run',
  enabled: true,
  appliesTo: 'both',
  extensions: [],
  ...change,
});

const file = (name: string) => ({ name, kind: 'file' as const });
const folder = (name: string) => ({ name, kind: 'directory' as const });

describe('toolsFor', () => {
  it('keeps enabled tools that fit every item', () => {
    const tools = [
      tool({ id: 'any' }),
      tool({ id: 'off', enabled: false }),
      tool({ id: 'blank', command: '  ' }),
      tool({ id: 'nameless', name: ' ' }),
      tool({ id: 'files', appliesTo: 'files' }),
      tool({ id: 'folders', appliesTo: 'folders' }),
      tool({ id: 'images', appliesTo: 'files', extensions: ['png', 'jpg'] }),
    ];
    expect(toolsFor(tools, [file('a.png')]).map((each) => each.id)).toEqual(['any', 'files', 'images']);
    expect(toolsFor(tools, [file('a.png'), file('b.txt')]).map((each) => each.id)).toEqual(['any', 'files']);
    expect(toolsFor(tools, [folder('x')]).map((each) => each.id)).toEqual(['any', 'folders']);
    expect(toolsFor(tools, [])).toEqual([]);
  });

  it('matches extensions case-insensitively', () => {
    expect(toolsFor([tool({ extensions: ['jpg'] })], [file('IMG.JPG')])).toHaveLength(1);
  });
});

describe('commonParent', () => {
  it('gives the shared parent, or the fallback', () => {
    expect(commonParent(['/a/b/x', '/a/b/y'], '/home')).toBe('/a/b');
    expect(commonParent(['/a/x', '/b/y'], '/home')).toBe('/home');
  });
});
