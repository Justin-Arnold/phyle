import { describe, expect, it } from 'vitest';
import { deleteQuestion, splitForDelete } from './deleting';

const REMOTE = 'remote://nas/share/old.iso';

describe('splitForDelete', () => {
  it('sorts local, remote and archive items apart', () => {
    expect(splitForDelete(['/home/a', REMOTE, 'archive://%2Fhome%2Fb.zip!/c'])).toEqual({
      local: ['/home/a'],
      remote: [REMOTE],
      readOnly: ['archive://%2Fhome%2Fb.zip!/c'],
    });
  });
});

describe('deleteQuestion', () => {
  it('distinguishes ambiguous whitespace, control characters and literal escapes', () => {
    const description = (name: string) => deleteQuestion({ local: ['/tmp/' + name], remote: [] }, 'trash').description;
    const names = ['a b', 'a  b', ' a b', 'a b ', 'a\tb', 'a\\tb', 'a\nb', 'a\u00a0b', 'a␠␠b'];
    expect(new Set(names.map(description)).size).toBe(names.length);
    expect(description('a  b')).toContain('a␠␠b');
    expect(description('a\tb')).toContain('a\\tb');
    expect(description('a\nb')).toContain('a\\nb');
  });

  it('isolates right-to-left names and shows embedded direction overrides literally', () => {
    const question = deleteQuestion({ local: ['/2026/שלום-1\u202etxt'], remote: [] }, 'permanent');
    expect(question.description).toBe('“\u2068שלום-1\\u202etxt\u2069” will be deleted. This can’t be undone.');
  });

  it('asks about the Trash for local items, only when confirmations are on', () => {
    expect(deleteQuestion({ local: ['/home/notes.txt'], remote: [] }, 'trash')).toEqual({
      title: 'Move to Trash?',
      description: '“notes.txt” goes to the Trash.',
      confirmLabel: 'Move to Trash',
      always: false,
    });
    expect(deleteQuestion({ local: ['/a', '/b'], remote: [] }, 'trash').description).toBe('2 items go to the Trash.');
  });

  it('warns that a permanent delete can’t be undone', () => {
    const question = deleteQuestion({ local: ['/a', '/b', '/c'], remote: [] }, 'permanent');
    expect(question).toMatchObject({ title: 'Delete permanently?', confirmLabel: 'Delete', always: false });
    expect(question.description).toBe('3 items will be deleted. This can’t be undone.');
  });

  it('always asks for remote items, which have no Trash', () => {
    const question = deleteQuestion({ local: [], remote: [REMOTE] }, 'trash');
    expect(question.always).toBe(true);
    expect(question.description).toContain('“old.iso” will be deleted from the remote');
    expect(question.description).toContain('can’t be undone');
  });

  it('says what happens to each part of a mixed selection', () => {
    const question = deleteQuestion({ local: ['/a', '/b'], remote: [REMOTE] }, 'trash');
    expect(question).toMatchObject({ title: 'Delete 3 items?', always: true });
    expect(question.description).toBe(
      'The 2 local items go to the Trash. The remote item “old.iso” is deleted from the remote, which can’t be undone.',
    );
    expect(deleteQuestion({ local: ['/a'], remote: [REMOTE, `${REMOTE}2`] }, 'trash').description).toBe(
      'The local item “a” goes to the Trash. The 2 remote items are deleted from the remote, which can’t be undone.',
    );
  });

  it('asks plainly about a permanent delete of a mixed selection', () => {
    const question = deleteQuestion({ local: ['/a'], remote: [REMOTE] }, 'permanent');
    expect(question).toMatchObject({ title: 'Delete permanently?', always: true });
    expect(question.description).toBe('2 items, local and remote, will be deleted. This can’t be undone.');
  });
});
