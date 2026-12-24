import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { selectAll } from '@/model/selection';
import { SYNTHETIC_ROOT } from '@/sources';
import { FakeBackend } from '@/testing/fakeBackend';
import { useNotices } from './notices';
import { usePane } from './pane';
import { useWorkspace } from './workspace';

let backend: FakeBackend;
const local = '/work/photos';
const nas = 'remote://nas/backup';
const directory = { kind: 'directory' } as const;

beforeEach(() => {
  backend = new FakeBackend();
  backend.install();
  setActivePinia(createPinia());
});

afterEach(() => {
  backend.release();
  backend.uninstall();
});

async function pair(a = local, b = nas) {
  for (const root of [a, b]) {
    backend.add(`${root}/May`, directory);
    backend.add(`${root}/July`, directory);
  }
  backend.add(`${a}/June`, directory);
  const workspace = useWorkspace();
  const left = usePane('left');
  const right = usePane('right');
  await Promise.all([left.open(a), right.open(b)]);
  expect(workspace.browsingInStep).toBe(false);
  workspace.toggleBrowsing();
  expect(workspace.browsingInStep).toBe(true);
  return { left, right, workspace };
}

describe('Browse in step', () => {
  it.each([[local, '/backup'], [local, nas], ['remote://one/album', nas]])(
    'follows either pane between %s and %s once, including empty folders and Up',
    async (a, b) => {
      const { left, right, workspace } = await pair(a, b);
      await left.open(`${a}/May`);
      await expect.poll(() => right.location).toBe(`${b}/May`);
      expect(right.entries).toEqual([]);
      await right.goParent();
      await expect.poll(() => left.location).toBe(a);
      expect(backend.callsOf('folder_list')).toHaveLength(6);
      await right.refresh();
      left.setView('grid');
      workspace.activate('right');
      left.newTab({ path: '/home/test' }, { show: false });
      expect(backend.callsOf('folder_list').filter((call) => call.path === a)).toHaveLength(2);
      expect(workspace.browsingInStep).toBe(true);
      expect(backend.started('copy')).toEqual([]);
    },
  );

  it('keeps independent histories when June is missing and recovers in both directions', async () => {
    const { left, right, workspace } = await pair();
    await left.open(`${local}/May`);
    await expect.poll(() => right.location).toBe(`${nas}/May`);
    const may = right.history;
    await left.open(`${local}/June`);
    await expect.poll(() => workspace.waitingForMatch).toBe(true);
    expect(useNotices().current?.text).toContain('No matching folder');
    expect(right.history).toEqual(may);
    expect(right.error).toBeNull();
    await left.open(`${local}/July`);
    await expect.poll(() => right.location).toBe(`${nas}/July`);
    expect(workspace.waitingForMatch).toBe(false);
    expect(useNotices().current).toBeNull();
    await right.goBack();
    await expect.poll(() => left.location).toBe(`${local}/May`);
    await right.goForward();
    await expect.poll(() => left.location).toBe(`${local}/July`);
    await left.goBack();
    await expect.poll(() => workspace.waitingForMatch).toBe(true);
    expect(left.location).toBe(`${local}/June`);
    expect(right.location).toBe(`${nas}/July`);
    await left.goForward();
    expect(workspace.waitingForMatch).toBe(false);
    expect(right.history?.entries).toEqual([nas, `${nas}/May`, `${nas}/July`]);
    expect(left.history?.entries).toEqual([local, `${local}/May`, `${local}/June`, `${local}/July`]);
    workspace.toggleBrowsing();
    await left.goBack();
    expect(right.location).toBe(`${nas}/July`);
  });

  it('uses one side’s Back and the other’s Forward without losing either forward entry', async () => {
    const { left, right } = await pair();
    await left.open(`${local}/July`);
    await expect.poll(() => right.location).toBe(`${nas}/July`);
    await left.goBack();
    await expect.poll(() => right.location).toBe(nas);
    await right.goForward();
    await expect.poll(() => left.location).toBe(`${local}/July`);
    expect(left.history?.entries).toHaveLength(2);
    expect(right.history?.entries).toHaveLength(2);
  });

  it.each([['denied', 'Permission denied'], ['remote_sign_in_needed', 'unavailable'], ['io', 'unavailable']] as const)(
    'leaves the old rows, picks and history intact on %s without prompting',
    async (code, notice) => {
      const { left, right, workspace } = await pair();
      const before = right.history;
      right.select(selectAll);
      const picks = right.selectedPaths;
      backend.failingFolders.set(`${nas}/May`, { code, message: 'Backend error' });
      await left.open(`${local}/May`);
      await expect.poll(() => workspace.waitingForMatch).toBe(true);
      expect(useNotices().current?.text).toContain(notice);
      expect(right.history).toBe(before);
      expect(right.location).toBe(nas);
      expect(right.selectedPaths).toEqual(picks);
      expect(right.error).toBeNull();
      expect(right.signInNeeded || right.denied).toBe(false);
      expect(backend.callsOf('folder_list').slice(-2)).toMatchObject([
        { path: `${local}/May`, quiet: false },
        { path: `${nas}/May`, quiet: true, sudoPassword: null },
      ]);
      expect(workspace.browsingInStep).toBe(true);
    },
  );

  it.each(['July', 'unlink', 'tab', 'selection'] as const)('discards a late June match after %s', async (action) => {
    const { left, right, workspace } = await pair();
    const june = `${nas}/June`;
    backend.add(june, directory);
    backend.hangingFolders.add(june);
    await left.open(`${local}/June`);
    await expect.poll(() => backend.callsOf('folder_list').some((call) => call.path === june)).toBe(true);
    expect(right.location).toBe(nas);
    if (action === 'July') {
      await left.open(`${local}/July`);
      await expect.poll(() => right.location).toBe(`${nas}/July`);
    } else if (action === 'unlink') {
      workspace.toggleBrowsing();
    } else if (action === 'tab') {
      left.newTab({ path: local });
    } else {
      right.select((sel, paths) => ({ ...sel, picked: new Set(paths.slice(0, 1)) }));
    }
    backend.release();
    await expect.poll(() => workspace.browsingInStep).toBe(action === 'July');
    if (action === 'selection') {
      expect(right.selection.picked.size).toBe(1);
      expect(useNotices().current?.text).toContain('keep your selection');
    } else {
      expect(backend.stoppedListings.size).toBeGreaterThan(0);
    }
    expect(right.location).toBe(action === 'July' ? `${nas}/July` : nas);
    expect(right.history?.entries).not.toContain(june);
  });

  it('follows on the first batch, and unlinking keeps both committed streams running', async () => {
    const { left, right, workspace } = await pair();
    for (const root of [local, nas]) {
      backend.add(`${root}/May/photo.jpg`);
      backend.hangingFolders.add(`${root}/May`);
    }
    const listing = left.open(`${local}/May`);
    await expect.poll(() => right.streaming).toBe(true);
    expect(left.streaming).toBe(true);
    workspace.toggleBrowsing();
    backend.release();
    expect(await listing).toBe(true);
    await expect.poll(() => right.streaming).toBe(false);
    expect(right.location).toBe(`${nas}/May`);
    expect(backend.stoppedListings.size).toBe(0);
  });

  it('protects explicit picks across a change of focus, even for a non-empty match', async () => {
    for (let n = 0; n < 28; n++) {
      backend.add(`${nas}/photo-${n}`);
    }
    backend.add(`${nas}/May/first.jpg`);
    const { left, right, workspace } = await pair();
    workspace.activate('right');
    right.select(selectAll);
    workspace.activate('left');
    await left.open(`${local}/May`);
    await expect.poll(() => workspace.browsingInStep).toBe(false);
    expect(right.selection.picked.size).toBe(30);
    expect(right.location).toBe(nas);
  });

  it.each(['parent', 'archive', 'synthetic', 'swap', 'replace', 'close', 'switch'])(
    'ends the link on %s',
    async (action) => {
      const { left, right, workspace } = await pair();
      const archive = 'archive:///work/photos/a.zip!/';
      backend.add(archive, directory);
      switch (action) {
        case 'parent': await left.goParent(); break;
        case 'archive': await left.open(archive); break;
        case 'synthetic': await left.open(SYNTHETIC_ROOT); break;
        case 'swap': workspace.swapPanes(); break;
        case 'replace': right.replaceTabs([{ path: nas }], 0); break;
        case 'close':
          left.newTab({ path: local }, { show: false });
          left.closeTab(left.activeTabId);
          break;
        case 'switch': right.newTab({ path: nas }); break;
      }
      expect(workspace.browsingInStep).toBe(false);
      if (action === 'archive' || action === 'synthetic') {
        expect(workspace.canLink).toBe(false);
      }
    },
  );
});
