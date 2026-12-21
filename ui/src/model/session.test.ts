import { describe, expect, it } from 'vitest';
import { HISTORY_LIMIT, historyStart, type History } from './history';
import {
  defaultLayout,
  defaultSession,
  LAYOUT_LIMITS,
  PANE_LIMITS,
  readSession,
  SESSION_LIMITS,
  type PaneSession,
  type Session,
  type TabSession,
  type Workspace,
} from './session';

const HOME = '/home/user';

/** A tab at `path` with the defaults, and anything in `change`. */
function tab(path: string, change: Partial<TabSession> = {}): TabSession {
  return { path, view: 'list', sortKey: 'name', sortDirection: 'asc', history: historyStart(path), ...change };
}

function pane(tabs: TabSession[], active = 0): PaneSession {
  return { tabs, active };
}

/** The pane `readSession` reads from a saved first pane. */
function firstPane(saved: unknown): PaneSession {
  return readSession({ panes: [saved] }, HOME).panes[0] ?? pane([]);
}

/** The history `readSession` reads for a tab at `path`. */
function historyOf(path: string, history: unknown): History {
  return firstPane({ tabs: [{ path, history }] }).tabs[0]?.history ?? historyStart('missing');
}

function paths(count: number, prefix = '/t'): string[] {
  return Array.from({ length: count }, (_, index) => `${prefix}${index}`);
}

/** Values of every type, none of them a session. */
const GARBAGE: unknown[] = [
  undefined,
  null,
  0,
  42,
  Number.NaN,
  '',
  'session',
  true,
  false,
  [],
  [1, 'two', {}],
  () => ({}),
  Symbol('session'),
  10n,
  {},
  { panes: 'left and right', layout: 7, workspaces: {}, activePane: 'up', activeWorkspace: 3 },
  { panes: { left: 5, right: [] } },
  { panes: { left: { tabs: 'many', active: 'first' }, right: { tabs: [null, 1, 'a', []] } } },
  { panes: [5, []] },
  { panes: [{ tabs: 'many', active: 'first' }, { tabs: [null, 1, 'a', []] }], activePane: 'right' },
];

describe('defaultSession', () => {
  it('has two panes of one tab at home, the default layout and no workspaces', () => {
    expect(defaultSession(HOME)).toEqual({
      version: 1,
      panes: [pane([tab(HOME)]), pane([tab(HOME)])],
      activePane: 0,
      layout: {
        collapsedSections: [],
        sidebarVisible: true,
        sidebarWidth: 310,
        previewVisible: true,
        previewWidth: 340,
        shownPanes: 2,
        arrangement: 'side-by-side',
        split: 48,
      },
      workspaces: [],
      activeWorkspace: null,
      lastWorkspace: null,
    });
  });

  it('starts each tab with a history holding only home', () => {
    expect(defaultSession(HOME).panes[1]?.tabs[0]?.history).toEqual({ entries: [HOME], index: 0 });
  });
});

describe('readSession', () => {
  it('gives the defaults for garbage of every type', () => {
    for (const saved of GARBAGE) {
      expect(readSession(saved, HOME)).toEqual(defaultSession(HOME));
    }
  });

  it('reads back a session it was given, also through JSON', () => {
    const workspace: Workspace = {
      id: 'work',
      name: 'Work',
      panes: [pane([tab('/srv')]), pane([tab('/a'), tab('/b')], 1)],
      activePane: 1,
      collapsedSections: ['group:work'],
      createdAt: 100,
      updatedAt: 200,
    };
    const session: Session = {
      version: 1,
      panes: [
        pane(
          [
            tab('/a', { view: 'grid', sortKey: 'size', sortDirection: 'desc' }),
            tab('/b/c', { view: 'columns', sortKey: 'modified', history: { entries: ['/b', '/b/c', '/b/c/d'], index: 1 } }),
          ],
          1,
        ),
        pane([tab('/x', { sortKey: 'none' }), tab('/y', { sortKey: 'extension' })]),
        pane([tab('/z')]),
      ],
      activePane: 2,
      layout: {
        collapsedSections: ['devices'],
        sidebarVisible: false,
        sidebarWidth: 300.5,
        previewVisible: false,
        previewWidth: 500,
        shownPanes: 3,
        arrangement: 'stacked',
        split: 61.25,
      },
      workspaces: [workspace],
      activeWorkspace: 'work',
      lastWorkspace: 'work',
    };
    expect(readSession(session, HOME)).toEqual(session);
    expect(readSession(JSON.parse(JSON.stringify(session)), HOME)).toEqual(session);
  });

  it('restores the last sidebar workspace even when the panes changed, and reads older sessions', () => {
    const workspaces = [{ id: 'dev', name: 'Development', collapsedSections: ['recent', null, 'recent', ''] }];
    const restored = readSession({ lastWorkspace: 'dev', workspaces }, HOME);
    expect(restored.activeWorkspace).toBeNull();
    expect(restored.lastWorkspace).toBe('dev');
    expect(restored.workspaces[0]?.collapsedSections).toEqual(['recent']);
    expect(readSession({ activeWorkspace: 'dev', workspaces }, HOME).lastWorkspace).toBe('dev');
    expect(readSession({ lastWorkspace: 'missing', workspaces }, HOME).lastWorkspace).toBeNull();
  });

  it('ignores the saved version', () => {
    expect(readSession({ version: 7, activePane: 1 }, HOME)).toEqual({
      ...defaultSession(HOME),
      activePane: 1,
    });
  });

  it('keeps a shown pane active and makes anything else the first', () => {
    const three = [{ tabs: [{ path: '/a' }] }, { tabs: [{ path: '/b' }] }, { tabs: [{ path: '/c' }] }];
    expect(readSession({ activePane: 1 }, HOME).activePane).toBe(1);
    expect(readSession({ panes: three, layout: { shownPanes: 3 }, activePane: 2 }, HOME).activePane).toBe(2);
    // The third pane is there but hidden, so it can't be the active one.
    expect(readSession({ panes: three, activePane: 2 }, HOME).activePane).toBe(0);
    expect(readSession({ layout: { shownPanes: 1 }, activePane: 1 }, HOME).activePane).toBe(0);
    for (const odd of [2, -1, 0.5, '1', 'right', null]) {
      expect(readSession({ activePane: odd }, HOME).activePane).toBe(0);
    }
  });
});

describe('readSession panes', () => {
  it('gives a missing or empty pane one tab at home', () => {
    const session = readSession({ panes: [{ tabs: [], active: 3 }] }, HOME);
    expect(session.panes).toEqual([pane([tab(HOME)]), pane([tab(HOME)])]);
  });

  it(`adds panes at home to a list of fewer than ${PANE_LIMITS.min}`, () => {
    expect(readSession({ panes: [] }, HOME).panes).toEqual([pane([tab(HOME)]), pane([tab(HOME)])]);
    expect(readSession({ panes: [{ tabs: [{ path: '/a' }] }] }, HOME).panes).toEqual([
      pane([tab('/a')]),
      pane([tab(HOME)]),
    ]);
  });

  it(`keeps at most ${PANE_LIMITS.max} panes, dropping the extras from the end`, () => {
    const saved = paths(PANE_LIMITS.max + 2).map((path) => ({ tabs: [{ path }] }));
    expect(readSession({ panes: saved }, HOME).panes).toEqual(paths(PANE_LIMITS.max).map((path) => pane([tab(path)])));
  });

  it('reads an entry that is not a pane as a pane at home, and keeps the others in their places', () => {
    expect(readSession({ panes: ['pane', { tabs: [{ path: '/b' }] }, null] }, HOME).panes).toEqual([
      pane([tab(HOME)]),
      pane([tab('/b')]),
      pane([tab(HOME)]),
    ]);
  });

  it('drops tabs without a path', () => {
    const read = firstPane({ tabs: [{ path: '' }, { path: 5 }, {}, '/a', null, [], { view: 'grid' }, { path: '/b' }] });
    expect(read).toEqual(pane([tab('/b')]));
  });

  it('gives a pane whose tabs are all dropped one tab at home', () => {
    expect(firstPane({ tabs: [{ path: '' }, { path: null }], active: 1 })).toEqual(pane([tab(HOME)]));
  });

  it('keeps any non-empty path as it is', () => {
    const odd = ['  spaced  ', 'relative/folder', 'sftp://host/srv', '~', '/'];
    expect(firstPane({ tabs: odd.map((path) => ({ path })) }).tabs.map((read) => read.path)).toEqual(odd);
  });

  it('clamps the active tab', () => {
    const tabs = [{ path: '/a' }, { path: '/b' }];
    expect(firstPane({ tabs, active: 1 }).active).toBe(1);
    expect(firstPane({ tabs, active: 9 }).active).toBe(1);
    expect(firstPane({ tabs, active: -3 }).active).toBe(0);
    expect(firstPane({ tabs, active: 0.5 }).active).toBe(0);
    expect(firstPane({ tabs, active: '1' }).active).toBe(0);
    expect(firstPane({ tabs }).active).toBe(0);
  });

  it('keeps the active tab active when tabs before it are dropped', () => {
    const read = firstPane({ tabs: [{ path: '' }, { path: '/a' }, 'bad', { path: '/b' }], active: 3 });
    expect(read).toEqual(pane([tab('/a'), tab('/b')], 1));
  });

  it('moves to the next tab when the active one is dropped', () => {
    expect(firstPane({ tabs: [{ path: '/a' }, { path: '' }, { path: '/b' }], active: 1 })).toEqual(
      pane([tab('/a'), tab('/b')], 1),
    );
    expect(firstPane({ tabs: [{ path: '/a' }, { path: '/b' }, { path: '' }], active: 2 })).toEqual(
      pane([tab('/a'), tab('/b')], 1),
    );
  });

  it(`keeps at most ${SESSION_LIMITS.tabs} tabs, dropping the extras from the end`, () => {
    const saved = paths(SESSION_LIMITS.tabs + 6).map((path) => ({ path }));
    const read = firstPane({ tabs: saved, active: SESSION_LIMITS.tabs + 5 });
    expect(read.tabs).toHaveLength(SESSION_LIMITS.tabs);
    expect(read.tabs[0]?.path).toBe('/t0');
    expect(read.tabs.at(-1)?.path).toBe(`/t${SESSION_LIMITS.tabs - 1}`);
    expect(read.active).toBe(SESSION_LIMITS.tabs - 1);
  });

  it('keeps valid views and sorts, and gives unknown ones the defaults', () => {
    const read = firstPane({
      tabs: [
        { path: '/a', view: 'grid', sortKey: 'size', sortDirection: 'desc' },
        { path: '/b', view: 'columns', sortKey: 'modified', sortDirection: 'asc' },
        { path: '/c', view: 'icons', sortKey: 'modifiedAt', sortDirection: 'down' },
        { path: '/d', view: 3, sortKey: null, sortDirection: ['asc'] },
      ],
    });
    expect(read.tabs).toEqual([
      tab('/a', { view: 'grid', sortKey: 'size', sortDirection: 'desc' }),
      tab('/b', { view: 'columns', sortKey: 'modified' }),
      tab('/c'),
      tab('/d'),
    ]);
  });
});

describe('readSession history', () => {
  it('keeps a history whose current entry is the tab’s path', () => {
    expect(historyOf('/b', { entries: ['/a', '/b', '/c'], index: 1 })).toEqual({ entries: ['/a', '/b', '/c'], index: 1 });
  });

  it('starts a history at the path when there is none', () => {
    for (const history of [undefined, null, 'history', 4, [], ['/a'], {}, { entries: 'x', index: 0 }, { entries: [] }]) {
      expect(historyOf('/a', history)).toEqual({ entries: ['/a'], index: 0 });
    }
  });

  it('resets the history to the path when its current entry disagrees', () => {
    expect(historyOf('/z', { entries: ['/a', '/b'], index: 1 })).toEqual({ entries: ['/z'], index: 0 });
    expect(historyOf('/a', { entries: ['/a', '/b'], index: 1 })).toEqual({ entries: ['/a'], index: 0 });
  });

  it('clamps the index before checking the current entry', () => {
    expect(historyOf('/c', { entries: ['/a', '/b', '/c'], index: 10 })).toEqual({ entries: ['/a', '/b', '/c'], index: 2 });
    expect(historyOf('/a', { entries: ['/a', '/b', '/c'], index: -4 })).toEqual({ entries: ['/a', '/b', '/c'], index: 0 });
  });

  it('takes a missing or non-integer index as the newest entry', () => {
    expect(historyOf('/b', { entries: ['/a', '/b'] })).toEqual({ entries: ['/a', '/b'], index: 1 });
    expect(historyOf('/b', { entries: ['/a', '/b'], index: 0.5 })).toEqual({ entries: ['/a', '/b'], index: 1 });
    expect(historyOf('/b', { entries: ['/a', '/b'], index: '0' })).toEqual({ entries: ['/a', '/b'], index: 1 });
  });

  it('drops entries that are not paths and keeps the index on its entry', () => {
    expect(historyOf('/b', { entries: ['/a', 3, '', null, '/b', '/c'], index: 4 })).toEqual({
      entries: ['/a', '/b', '/c'],
      index: 1,
    });
  });

  it(`keeps the newest ${HISTORY_LIMIT} entries of a longer history`, () => {
    const entries = paths(HISTORY_LIMIT + 20, '/h');
    const last = entries.at(-1) ?? '';
    expect(historyOf(last, { entries, index: entries.length - 1 })).toEqual({
      entries: entries.slice(20),
      index: HISTORY_LIMIT - 1,
    });
    expect(historyOf('/h50', { entries, index: 50 })).toEqual({ entries: entries.slice(20), index: 30 });
  });

  it('drops the newest entries of a long history when the oldest would take the current one', () => {
    const entries = paths(HISTORY_LIMIT + 20, '/h');
    expect(historyOf('/h10', { entries, index: 10 })).toEqual({
      entries: entries.slice(10, 10 + HISTORY_LIMIT),
      index: 0,
    });
  });
});

describe('readSession layout', () => {
  const layoutOf = (layout: unknown) => readSession({ layout }, HOME).layout;

  it('keeps values within the limits', () => {
    const layout = {
      sidebarVisible: false,
      collapsedSections: ['network'],
      sidebarWidth: 333.5,
      previewVisible: false,
      previewWidth: 450,
      shownPanes: 1,
      arrangement: 'stacked',
      split: 30,
    };
    expect(layoutOf(layout)).toEqual(layout);
  });

  it('shows from one pane to all of them, and two when it doesn’t say', () => {
    const three = [{ tabs: [{ path: '/a' }] }, { tabs: [{ path: '/b' }] }, { tabs: [{ path: '/c' }] }];
    expect(layoutOf({ shownPanes: 0 }).shownPanes).toBe(1);
    expect(layoutOf({ shownPanes: 9 }).shownPanes).toBe(2);
    expect(readSession({ panes: three, layout: { shownPanes: 9 } }, HOME).layout.shownPanes).toBe(3);
    expect(readSession({ panes: three }, HOME).layout.shownPanes).toBe(2);
    for (const odd of [1.5, '1', null, Number.NaN]) {
      expect(layoutOf({ shownPanes: odd }).shownPanes).toBe(2);
    }
  });

  it('arranges panes side by side unless they are stacked', () => {
    expect(layoutOf({ arrangement: 'stacked' }).arrangement).toBe('stacked');
    expect(layoutOf({ arrangement: 'diagonal' }).arrangement).toBe('side-by-side');
    expect(layoutOf({ arrangement: 1 }).arrangement).toBe('side-by-side');
  });

  it('clamps widths and the split to their limits', () => {
    expect(layoutOf({ sidebarWidth: 0, previewWidth: 100, split: 5 })).toEqual({
      ...defaultLayout,
      sidebarWidth: LAYOUT_LIMITS.sidebarWidth.min,
      previewWidth: LAYOUT_LIMITS.previewWidth.min,
      split: LAYOUT_LIMITS.split.min,
    });
    expect(layoutOf({ sidebarWidth: 9000, previewWidth: 9000, split: 95 })).toEqual({
      ...defaultLayout,
      sidebarWidth: 420,
      previewWidth: 560,
      split: 72,
    });
    expect(layoutOf({ sidebarWidth: 280, previewWidth: 560, split: 28 })).toEqual({
      ...defaultLayout,
      sidebarWidth: 280,
      previewWidth: 560,
      split: 28,
    });
  });

  it('gives values that are not finite numbers or booleans the defaults', () => {
    expect(
      layoutOf({ sidebarVisible: 'no', sidebarWidth: '300', previewVisible: 0, previewWidth: Number.NaN, split: Infinity }),
    ).toEqual(defaultLayout);
    expect(layoutOf({ sidebarWidth: null, previewWidth: [400], split: { percent: 50 } })).toEqual(defaultLayout);
  });
});

describe('readSession workspaces', () => {
  const workspacesOf = (workspaces: unknown, activeWorkspace?: unknown) =>
    readSession({ workspaces, activeWorkspace }, HOME);

  it('reads a workspace and fills its missing parts', () => {
    const session = workspacesOf([{ name: 'Bare' }]);
    expect(session.workspaces).toEqual([
      {
        id: 'workspace-1',
        name: 'Bare',
        panes: [pane([tab(HOME)]), pane([tab(HOME)])],
        activePane: 0,
        collapsedSections: [],
        createdAt: 0,
        updatedAt: 0,
      },
    ]);
  });

  it('applies the pane rules to a workspace’s panes', () => {
    const [read] = workspacesOf([
      {
        id: 'w',
        name: 'W',
        panes: [{ tabs: [{ path: '' }, { path: '/a', view: 'odd' }], active: 7 }, { tabs: [] }],
        activePane: 1,
        createdAt: 5,
        updatedAt: 'later',
      },
    ]).workspaces;
    expect(read).toEqual({
      id: 'w',
      name: 'W',
      panes: [pane([tab('/a')]), pane([tab(HOME)])],
      activePane: 1,
      createdAt: 5,
      collapsedSections: [],
      updatedAt: 5,
    });
  });

  it('trims names, puts them on one line and cuts them to the limit', () => {
    const long = 'n'.repeat(SESSION_LIMITS.workspaceName + 20);
    const names = workspacesOf([
      { id: 'a', name: '  Photos  ' },
      { id: 'b', name: 'Two\n  lines' },
      { id: 'c', name: long },
      { id: 'd', name: `${'x'.repeat(SESSION_LIMITS.workspaceName - 1)} tail` },
    ]).workspaces.map((workspace) => workspace.name);
    expect(names).toEqual([
      'Photos',
      'Two lines',
      'n'.repeat(SESSION_LIMITS.workspaceName),
      'x'.repeat(SESSION_LIMITS.workspaceName - 1),
    ]);
  });

  it('drops a workspace with an empty or missing name', () => {
    const read = workspacesOf([{ id: 'a', name: '' }, { id: 'b', name: '   ' }, { id: 'c' }, { id: 'd', name: 4 }, 'e', null, { id: 'f', name: 'F' }]);
    expect(read.workspaces.map((workspace) => workspace.id)).toEqual(['f']);
  });

  it(`keeps at most ${SESSION_LIMITS.workspaces} workspaces`, () => {
    const saved = [{ name: '' }, ...paths(SESSION_LIMITS.workspaces + 8, 'w').map((id) => ({ id, name: id }))];
    const read = workspacesOf(saved).workspaces;
    expect(read).toHaveLength(SESSION_LIMITS.workspaces);
    expect(read[0]?.id).toBe('w0');
    expect(read.at(-1)?.id).toBe(`w${SESSION_LIMITS.workspaces - 1}`);
  });

  it('gives repeated or missing ids their own', () => {
    const ids = workspacesOf([
      { id: 'same', name: 'A' },
      { id: 'same', name: 'B' },
      { id: 'same-2', name: 'C' },
      { id: 'same', name: 'D' },
      { id: '', name: 'E' },
      { name: 'F' },
      { id: 'workspace-6', name: 'G' },
    ]).workspaces.map((workspace) => workspace.id);
    expect(ids).toEqual(['same', 'same-2', 'same-2-2', 'same-3', 'workspace-5', 'workspace-6', 'workspace-6-2']);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('keeps the active workspace only when it names one', () => {
    const saved = [{ id: 'a', name: 'A' }, { id: 'gone', name: '' }];
    expect(workspacesOf(saved, 'a').activeWorkspace).toBe('a');
    expect(workspacesOf(saved, 'gone').activeWorkspace).toBeNull();
    expect(workspacesOf(saved, 'missing').activeWorkspace).toBeNull();
    expect(workspacesOf(saved, '').activeWorkspace).toBeNull();
    expect(workspacesOf(saved, 1).activeWorkspace).toBeNull();
  });
});
