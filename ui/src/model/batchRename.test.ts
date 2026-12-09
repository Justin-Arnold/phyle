import { describe, expect, it } from 'vitest';
import {
  allDirectlyIn,
  badName,
  changeCase,
  defaultRules,
  DUPLICATE_PROBLEM,
  fillTemplate,
  formatNumber,
  leftOver,
  newNameOf,
  planRenames,
  previewRenames,
  replacerOf,
  settledNumberRule,
  splitName,
  TAKEN_PROBLEM,
  TEMPORARY_PREFIX,
  undoSteps,
  type RenameItem,
  type RenameRules,
  type ReplaceRule,
} from './batchRename';

const FOLDER = '/home/test/photos';

function file(name: string, folder = FOLDER): RenameItem {
  return { path: `${folder}/${name}`, name, isFolder: false };
}

function folder(name: string): RenameItem {
  return { path: `${FOLDER}/${name}`, name, isFolder: true };
}

/** The default rules with some of them changed. */
function rules(change: (rules: RenameRules) => void): RenameRules {
  const made = defaultRules();
  change(made);
  return made;
}

function replaceRule(rule: Partial<ReplaceRule>): ReplaceRule {
  return { ...defaultRules().replace, on: true, ...rule };
}

/** The preview of `items` in a folder holding `folderNames`, under the default rules as `change` leaves them. */
function previewOf(items: readonly RenameItem[], folderNames: readonly string[], change: (rules: RenameRules) => void) {
  return previewRenames(items, rules(change), folderNames);
}

/** The new names the rules give `names`, in order. */
function renamed(names: readonly string[], change: (rules: RenameRules) => void): string[] {
  return previewRenames(names.map((name) => file(name)), rules(change), names).rows.map((row) => row.newName);
}

function apply(rule: Partial<ReplaceRule>, text: string): string {
  const replacer = replacerOf(replaceRule(rule));
  if (!replacer.ok) {
    throw new Error(replacer.error);
  }
  return replacer.apply(text);
}

describe('splitName', () => {
  it('splits at the last dot, keeping the extension as typed', () => {
    expect(splitName('photo.jpg', false)).toEqual({ stem: 'photo', extension: '.jpg' });
    expect(splitName('Photo.JPG', false)).toEqual({ stem: 'Photo', extension: '.JPG' });
    expect(splitName('archive.tar.gz', false)).toEqual({ stem: 'archive.tar', extension: '.gz' });
  });

  it('gives dot-files, names with no extension and folders no extension', () => {
    expect(splitName('.bashrc', false)).toEqual({ stem: '.bashrc', extension: '' });
    expect(splitName('README', false)).toEqual({ stem: 'README', extension: '' });
    expect(splitName('ends.', false)).toEqual({ stem: 'ends.', extension: '' });
    expect(splitName('Project v1.2', true)).toEqual({ stem: 'Project v1.2', extension: '' });
  });

  it('finds the extension of a hidden file that has one', () => {
    expect(splitName('.notes.txt', false)).toEqual({ stem: '.notes', extension: '.txt' });
  });
});

describe('the replace rule', () => {
  it('replaces every occurrence of plain text, ignoring case unless asked', () => {
    expect(apply({ find: 'a', replacement: 'o' }, 'banana')).toBe('bonono');
    expect(apply({ find: 'IMG', replacement: 'Photo' }, 'img_1 IMG_2')).toBe('Photo_1 Photo_2');
    expect(apply({ find: 'IMG', replacement: 'Photo', matchCase: true }, 'img_1 IMG_2')).toBe('img_1 Photo_2');
  });

  it('treats plain text and its replacement literally', () => {
    expect(apply({ find: 'a.b', replacement: '$&$1' }, 'a.b axb')).toBe('$&$1 axb');
    expect(apply({ find: '(1)', replacement: '[2]', matchCase: true }, 'copy (1)')).toBe('copy [2]');
    expect(apply({ find: 'x-y/z', replacement: '_' }, 'X-Y/Z')).toBe('_');
  });

  it('runs a regular expression, with groups in the replacement', () => {
    expect(apply({ find: '(\\d+)', replacement: 'n$1', regex: true }, 'a1 b22')).toBe('an1 bn22');
    expect(apply({ find: '^img', replacement: 'pic', regex: true }, 'IMG_img')).toBe('pic_img');
    expect(apply({ find: '^img', replacement: 'pic', regex: true, matchCase: true }, 'IMG_img')).toBe('IMG_img');
    expect(apply({ find: '^', replacement: '> ', regex: true }, 'a')).toBe('> a');
  });

  it('says why a regular expression is bad', () => {
    const replacer = replacerOf(replaceRule({ find: '(unclosed', regex: true }));
    expect(replacer.ok).toBe(false);
    expect(replacer.ok ? '' : replacer.error).toMatch(/Invalid regular expression/);
  });

  it('does nothing when off or with nothing to find', () => {
    expect(apply({ find: '' }, 'name')).toBe('name');
    const off = replacerOf({ ...replaceRule({ find: 'a', replacement: 'b' }), on: false });
    expect(off.ok && off.apply('a')).toBe('a');
    // A bad pattern in a rule that's off is no problem.
    expect(replacerOf({ ...replaceRule({ find: '(', regex: true }), on: false }).ok).toBe(true);
  });
});

describe('changeCase', () => {
  it('keeps, lowers and raises', () => {
    expect(changeCase('My Photo', 'keep')).toBe('My Photo');
    expect(changeCase('My Photo', 'lower')).toBe('my photo');
    expect(changeCase('My Photo', 'upper')).toBe('MY PHOTO');
  });

  it('starts each word with a capital in Title Case', () => {
    expect(changeCase('the QUICK brown-fox_jumps.over', 'title')).toBe('The Quick Brown-Fox_Jumps.Over');
    expect(changeCase('it’s rock\'n\'roll', 'title')).toBe('It’s Rock\'n\'roll');
    expect(changeCase('2nd place (final)', 'title')).toBe('2nd Place (Final)');
    expect(changeCase('élan über', 'title')).toBe('Élan Über');
    // A combining accent belongs to its letter's word.
    expect(changeCase('cafés menu', 'title')).toBe('Cafés Menu');
  });

  it('starts only the first letter with a capital in Sentence case', () => {
    expect(changeCase('THE Quick Brown', 'sentence')).toBe('The quick brown');
    expect(changeCase('01 - track ONE', 'sentence')).toBe('01 - Track one');
  });
});

describe('numbering', () => {
  it('pads numbers with zeros, after a minus sign', () => {
    expect(formatNumber(7, 1)).toBe('7');
    expect(formatNumber(7, 3)).toBe('007');
    expect(formatNumber(1234, 2)).toBe('1234');
    expect(formatNumber(-3, 2)).toBe('-03');
  });

  it('fills the template in one pass', () => {
    expect(fillTemplate('{name} {n}', 'photo', '1')).toBe('photo 1');
    expect(fillTemplate('{n}-{name}-{n}', 'a', '2')).toBe('2-a-2');
    expect(fillTemplate('Holiday {n}', 'ignored', '3')).toBe('Holiday 3');
    expect(fillTemplate('{name}', 'a{n}', '4')).toBe('a{n}');
  });

  it('numbers the items in order from the start, by the step', () => {
    expect(
      renamed(['c.jpg', 'a.jpg', 'b.jpg'], (made) => {
        made.number = { on: true, template: '{name}_{n}', start: 10, step: 5, digits: 3 };
      }),
    ).toEqual(['c_010.jpg', 'a_015.jpg', 'b_020.jpg']);
  });

  it('settles what the number fields gave', () => {
    const base = defaultRules().number;
    expect(settledNumberRule({ ...base, start: Number.NaN, step: 2.7, digits: 0 })).toMatchObject({ start: 1, step: 2, digits: 1 });
    expect(settledNumberRule({ ...base, start: '' as unknown as number, step: -1, digits: 12 })).toMatchObject({
      start: 1,
      step: -1,
      digits: 8,
    });
  });
});

describe('newNameOf', () => {
  const keep = (text: string) => text;

  it('applies replace, add, number and case in that order', () => {
    const made = rules((each) => {
      each.add = { on: true, prefix: 'x', suffix: '' };
      each.number = { ...each.number, on: true, template: '{name}-{n}' };
      each.letterCase = { on: true, style: 'upper' };
    });
    const replacer = replacerOf(replaceRule({ find: 'a', replacement: 'b' }));
    expect(newNameOf(file('a.txt'), 0, made, replacer.ok ? replacer.apply : keep)).toBe('XB-1.txt');
  });

  it('leaves the extension alone unless it is included', () => {
    const upper = rules((each) => {
      each.letterCase = { on: true, style: 'upper' };
      each.add = { on: true, prefix: '', suffix: '_v2' };
    });
    expect(newNameOf(file('photo.jpg'), 0, upper, keep)).toBe('PHOTO_V2.jpg');
    expect(newNameOf(file('photo.jpg'), 0, { ...upper, includeExtension: true }, keep)).toBe('PHOTO.JPG_V2');
    expect(newNameOf(file('.bashrc'), 0, upper, keep)).toBe('.BASHRC_V2');
    expect(newNameOf(folder('my.folder'), 0, upper, keep)).toBe('MY.FOLDER_V2');
  });

  it('skips rules that are off', () => {
    const off = rules((each) => {
      each.add = { on: false, prefix: 'x', suffix: 'y' };
      each.letterCase = { on: false, style: 'upper' };
    });
    expect(newNameOf(file('a.txt'), 3, off, keep)).toBe('a.txt');
  });
});

describe('badName', () => {
  it('refuses empty names, slashes, NULs, “.” and “..”', () => {
    expect(badName('')).toMatch(/empty/);
    expect(badName('   ')).toMatch(/empty/);
    expect(badName('a/b')).toMatch(/“\/”/);
    expect(badName('a\0b')).toMatch(/NUL/);
    expect(badName('.')).toMatch(/can’t be used/);
    expect(badName('..')).toMatch(/can’t be used/);
    expect(badName('...')).toBeNull();
    expect(badName('.hidden')).toBeNull();
  });
});

describe('previewRenames', () => {
  it('marks unchanged names, and is ready when something changes', () => {
    const preview = previewOf([file('a.txt'), file('b.txt')], ['a.txt', 'b.txt'], (each) => {
      each.replace = replaceRule({ find: 'a', replacement: 'z' });
    });
    expect(preview.rows).toEqual([
      { path: `${FOLDER}/a.txt`, oldName: 'a.txt', newName: 'z.txt', changed: true, problem: null },
      { path: `${FOLDER}/b.txt`, oldName: 'b.txt', newName: 'b.txt', changed: false, problem: null },
    ]);
    expect(preview).toMatchObject({ changed: 1, problems: 0, ruleProblem: null, ready: true });
  });

  it('is not ready when nothing changes', () => {
    const preview = previewRenames([file('a.txt')], defaultRules(), ['a.txt']);
    expect(preview).toMatchObject({ changed: 0, problems: 0, ready: false });
  });

  it('marks names that can’t be used', () => {
    const preview = previewOf([file('a.txt'), file('b.txt'), folder('dir')], [], (each) => {
      each.replace = replaceRule({ find: '^(a|b|dir)$', replacement: '', regex: true });
    });
    expect(preview.rows.map((row) => row.newName)).toEqual(['.txt', '.txt', '']);
    // “.txt” twice is a clash; an empty folder name can't be used.
    expect(preview.rows.map((row) => row.problem)).toEqual([DUPLICATE_PROBLEM, DUPLICATE_PROBLEM, 'A name can’t be empty.']);
    expect(preview).toMatchObject({ problems: 3, ready: false });

    const slash = previewOf([file('a.txt')], [], (each) => {
      each.add = { on: true, prefix: 'x/', suffix: '' };
    });
    expect(slash.rows[0]?.problem).toBe('A name can’t contain “/”.');

    const dots = previewOf([folder('a'), folder('b')], [], (each) => {
      each.replace = replaceRule({ find: '^a$', replacement: '.', regex: true });
    });
    expect(dots.rows[0]?.problem).toBe('“.” can’t be used as a name.');
    expect(dots.rows[1]?.problem).toBeNull();
  });

  it('marks two items getting the same name, even when one keeps its name', () => {
    const preview = previewOf([file('a.txt'), file('b.txt')], ['a.txt', 'b.txt'], (each) => {
      each.replace = replaceRule({ find: 'a', replacement: 'b' });
    });
    expect(preview.rows.map((row) => row.problem)).toEqual([DUPLICATE_PROBLEM, DUPLICATE_PROBLEM]);
    expect(preview.ready).toBe(false);
  });

  it('marks a name taken by an item that isn’t being renamed', () => {
    const preview = previewOf([file('a.txt')], ['a.txt', 'b.txt', 'c.txt'], (each) => {
      each.replace = replaceRule({ find: 'a', replacement: 'c' });
    });
    expect(preview.rows[0]?.problem).toBe(TAKEN_PROBLEM);
    expect(preview.ready).toBe(false);
  });

  it('lets items swap names and follow each other in a chain', () => {
    const numbered = (start: number, step: number) =>
      rules((each) => {
        each.number = { on: true, template: '{n}', start, step, digits: 1 };
      });
    const swap = previewRenames([file('1'), file('2')], numbered(2, -1), ['1', '2']);
    expect(swap.rows.map((row) => row.newName)).toEqual(['2', '1']);
    expect(swap.ready).toBe(true);

    const chain = previewRenames([file('1'), file('2')], numbered(2, 1), ['1', '2']);
    expect(chain.rows.map((row) => row.newName)).toEqual(['2', '3']);
    expect(chain.ready).toBe(true);

    // A name of an item outside the batch is still taken.
    const doubled = previewOf([file('a'), file('b')], ['a', 'b', 'aa'], (each) => {
      each.replace = replaceRule({ find: '^(a|b)$', replacement: '$1$1', regex: true });
    });
    expect(doubled.rows.map((row) => row.problem)).toEqual([TAKEN_PROBLEM, null]);
  });

  it('blocks a bad regular expression and shows the names without it', () => {
    const preview = previewOf([file('a.txt')], ['a.txt'], (each) => {
      each.replace = replaceRule({ find: '[', regex: true });
      each.add = { on: true, prefix: 'new-', suffix: '' };
    });
    expect(preview.ruleProblem).toMatch(/Invalid regular expression/);
    expect(preview.rows[0]?.newName).toBe('new-a.txt');
    expect(preview).toMatchObject({ problems: 0, ready: false });
  });

  it('numbers a folder’s items with the extension left alone', () => {
    expect(
      renamed(['IMG_0042.JPG', 'IMG_0043.JPG', 'notes'], (made) => {
        made.replace = replaceRule({ find: 'IMG_\\d+', replacement: 'Holiday', regex: true });
        made.number = { on: true, template: '{name} {n}', start: 1, step: 1, digits: 2 };
        made.letterCase = { on: true, style: 'lower' };
      }),
    ).toEqual(['holiday 01.JPG', 'holiday 02.JPG', 'notes 03']);
  });
});

describe('planRenames', () => {
  /** Rows that swap a and b, keeping c. */
  const swapRows = [
    { path: `${FOLDER}/a`, oldName: 'a', newName: 'b', changed: true, problem: null },
    { path: `${FOLDER}/b`, oldName: 'b', newName: 'a', changed: true, problem: null },
    { path: `${FOLDER}/c`, oldName: 'c', newName: 'c', changed: false, problem: null },
  ];

  it('moves every changed item to a temporary name first, then to its new name', () => {
    const plan = planRenames(FOLDER, swapRows, ['a', 'b', 'c', 'd'], 'tok');
    expect(plan?.steps).toEqual([
      { from: `${FOLDER}/a`, to: `${FOLDER}/${TEMPORARY_PREFIX}tok-0`, item: `${FOLDER}/a` },
      { from: `${FOLDER}/b`, to: `${FOLDER}/${TEMPORARY_PREFIX}tok-1`, item: `${FOLDER}/b` },
      { from: `${FOLDER}/${TEMPORARY_PREFIX}tok-0`, to: `${FOLDER}/b`, item: `${FOLDER}/a` },
      { from: `${FOLDER}/${TEMPORARY_PREFIX}tok-1`, to: `${FOLDER}/a`, item: `${FOLDER}/b` },
    ]);
    expect(plan?.moves).toEqual([
      { from: `${FOLDER}/a`, to: `${FOLDER}/b` },
      { from: `${FOLDER}/b`, to: `${FOLDER}/a` },
    ]);
  });

  it('picks temporary names that clash with nothing in the folder, old, new or temporary', () => {
    const taken = `${TEMPORARY_PREFIX}tok-0`;
    const rows = [
      { path: `${FOLDER}/a`, oldName: 'a', newName: `${TEMPORARY_PREFIX}tok-1`, changed: true, problem: null },
      { path: `${FOLDER}/b`, oldName: 'b', newName: `${TEMPORARY_PREFIX}tok-0-1`, changed: true, problem: null },
    ];
    const plan = planRenames(FOLDER, rows, ['a', 'b', taken], 'tok');
    const temporary = plan?.steps.slice(0, 2).map((step) => step.to.slice(FOLDER.length + 1)) ?? [];
    expect(temporary).toEqual([`${TEMPORARY_PREFIX}tok-0-2`, `${TEMPORARY_PREFIX}tok-1-1`]);
    const everyName = new Set(['a', 'b', taken, ...rows.map((row) => row.newName)]);
    for (const name of temporary) {
      expect(everyName.has(name)).toBe(false);
    }
    expect(new Set(temporary).size).toBe(temporary.length);
  });

  it('plans nothing when a row has a problem', () => {
    const rows = [{ path: `${FOLDER}/a`, oldName: 'a', newName: 'b', changed: true, problem: TAKEN_PROBLEM }];
    expect(planRenames(FOLDER, rows, ['a', 'b'], 'tok')).toBeNull();
  });

  it('plans no steps when nothing changes', () => {
    const rows = [{ path: `${FOLDER}/a`, oldName: 'a', newName: 'a', changed: false, problem: null }];
    expect(planRenames(FOLDER, rows, ['a'], 'tok')).toEqual({ steps: [], moves: [] });
  });

  it('works in a remote folder', () => {
    const remote = 'remote://nas/share/photos';
    const rows = [{ path: `${remote}/a.jpg`, oldName: 'a.jpg', newName: 'b.jpg', changed: true, problem: null }];
    expect(planRenames(remote, rows, ['a.jpg'], 'tok')?.steps).toEqual([
      { from: `${remote}/a.jpg`, to: `${remote}/${TEMPORARY_PREFIX}tok-0`, item: `${remote}/a.jpg` },
      { from: `${remote}/${TEMPORARY_PREFIX}tok-0`, to: `${remote}/b.jpg`, item: `${remote}/a.jpg` },
    ]);
  });
});

describe('undoing', () => {
  const steps = [
    { from: '/f/a', to: '/f/.t0', item: '/f/a' },
    { from: '/f/b', to: '/f/.t1', item: '/f/b' },
    { from: '/f/.t0', to: '/f/b', item: '/f/a' },
  ];

  it('undoes the done steps newest first', () => {
    expect(undoSteps(steps)).toEqual([
      { from: '/f/b', to: '/f/.t0', item: '/f/a' },
      { from: '/f/.t1', to: '/f/b', item: '/f/b' },
      { from: '/f/.t0', to: '/f/a', item: '/f/a' },
    ]);
    expect(undoSteps([])).toEqual([]);
  });

  it('says where each item is left when undoing stops', () => {
    // The first undo step failed, so all three remain.
    expect(leftOver(undoSteps(steps))).toEqual([
      { item: '/f/a', at: '/f/b' },
      { item: '/f/b', at: '/f/.t1' },
    ]);
    expect(leftOver([])).toEqual([]);
  });
});

describe('allDirectlyIn', () => {
  it('checks that every path sits right inside the folder', () => {
    expect(allDirectlyIn([`${FOLDER}/a`, `${FOLDER}/b`], FOLDER)).toBe(true);
    expect(allDirectlyIn([`${FOLDER}/a`], `${FOLDER}/`)).toBe(true);
    expect(allDirectlyIn([`${FOLDER}/a`, `${FOLDER}/sub/b`], FOLDER)).toBe(false);
    expect(allDirectlyIn(['/elsewhere/a'], FOLDER)).toBe(false);
    expect(allDirectlyIn(['/a'], '/')).toBe(true);
    expect(allDirectlyIn(['remote://nas/a'], 'remote://nas')).toBe(true);
    expect(allDirectlyIn(['a'], 'not a location')).toBe(false);
  });
});
