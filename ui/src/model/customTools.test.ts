import { describe, expect, it } from 'vitest';
import { commonParent, toolTarget, toolsFor } from './customTools';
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

describe('command inputs', () => {
  const remote = { ...file('a.jpg'), path: 'remote://nas/photos/a.jpg' };
  const dir = { ...folder('photos'), path: 'remote://nas/photos' };
  it('passes only remote files, without a remote working directory', () => {
    expect(toolTarget(tool({}), [remote], dir.path)).toMatchObject({ paths: [remote.path], cwd: null });
    expect(toolTarget(tool({}), [remote, dir], dir.path)).toBeNull();
    expect(toolTarget(tool({ input: 'folder' }), [], dir.path)).toBeNull();
  });
  it('keeps the folder separate from any selection', () => {
    expect(toolTarget(tool({ input: 'folder' }), [remote], '/a')).toMatchObject({ paths: [], cwd: '/a' });
    expect(toolTarget(tool({ input: 'folder' }), [], 'archive://%2Fa.zip!/')).toBeNull();
  });
  it('runs independently from Home or a fixed folder and rejects placeholders', () => {
    const none = tool({ input: 'none' });
    expect(toolTarget(none, [remote], dir.path)).toMatchObject({ paths: [], cwd: null });
    expect(toolTarget({ ...none, workingDirectory: '~/src' }, [], 'archive://%2Fa.zip!/')).toMatchObject({ cwd: '~/src' });
    expect(toolTarget({ ...none, command: 'edit %path%' }, [], '/a')).toBeNull();
    expect(toolTarget({ ...none, workingDirectory: 'remote://nas' }, [], '/a')).toBeNull();
  });
});
