import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp } from 'vue';
import { mockIPC } from '@tauri-apps/api/mocks';
import type { CompareSide_Serialize, CompareStatus, Comparison_Serialize, Difference_Serialize } from '@/api/bindings';
import { nameOf, parentOf } from '@/model/paths';
import { useFolderCompare } from '@/stores/folderCompare';
import { useJobs } from '@/stores/jobs';
import { useNotices } from '@/stores/notices';
import { useOperations } from '@/stores/operations';
import { FakeBackend, type FakeItem } from '@/testing/fakeBackend';
import '@/theme/app.css';
import DialogHost from './DialogHost.vue';
import FolderCompare from './FolderCompare.vue';

const HOME = '/home/test';
const LEFT = `${HOME}/photos`;
const RIGHT = `${HOME}/backup`;
/** Two seconds apart or less counts as the same time, as in the backend. */
const SAME_TIME = 2;

type Invoke = (cmd: string, args: unknown, options?: unknown) => Promise<unknown>;

/** The fake backend, comparing folders over its tree the way the real one does. */
class CompareBackend extends FakeBackend {
  /** A comparison to answer with instead of walking the tree. */
  canned: Comparison_Serialize | null = null;

  override install(): void {
    super.install();
    const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } }).__TAURI_INTERNALS__;
    const others = internals.invoke;
    mockIPC(
      (cmd, payload) => {
        if (cmd !== 'folders_compare') {
          return others(cmd, payload);
        }
        const args = (payload ?? {}) as { left: string; right: string; options: { includeHidden: boolean } | null };
        this.calls.push({ cmd, args });
        return this.canned ?? this.compare(args.left, args.right, args.options?.includeHidden ?? false);
      },
      { shouldMockEvents: true },
    );
  }

  /** Compares two folders: only one side's items, and files that differ, are listed; shared folders are looked into. */
  compare(left: string, right: string, includeHidden: boolean): Comparison_Serialize {
    const entries: Difference_Serialize[] = [];
    let identical = 0;
    const side = (item: FakeItem | undefined): CompareSide_Serialize | null =>
      item ? { size: item.kind === 'directory' ? null : item.size, modifiedAt: item.modifiedAt, isDir: item.kind === 'directory' } : null;
    const namesIn = (folder: string) =>
      [...this.items.keys()].filter((path) => path !== folder && parentOf(path) === folder).map(nameOf);
    const walk = (relative: string) => {
      const below = (root: string) => (relative === '' ? root : `${root}/${relative}`);
      const names = [...new Set([...namesIn(below(left)), ...namesIn(below(right))])]
        .filter((name) => includeHidden || !name.startsWith('.'))
        .sort();
      for (const name of names) {
        const path = relative === '' ? name : `${relative}/${name}`;
        const onLeft = this.items.get(`${left}/${path}`);
        const onRight = this.items.get(`${right}/${path}`);
        const note = (status: CompareStatus) =>
          entries.push({
            relativePath: path,
            name,
            isDir: (onLeft ?? onRight)?.kind === 'directory',
            left: side(onLeft),
            right: side(onRight),
            status,
          });
        if (!onLeft || !onRight) {
          note(onLeft ? 'only_left' : 'only_right');
        } else if (onLeft.kind === 'directory' && onRight.kind === 'directory') {
          walk(path);
        } else if (onLeft.kind !== onRight.kind) {
          note('type_conflict');
        } else {
          const delta = onLeft.modifiedAt - onRight.modifiedAt;
          if (onLeft.size === onRight.size && Math.abs(delta) <= SAME_TIME) {
            identical += 1;
          } else {
            note(delta > SAME_TIME ? 'left_newer' : delta < -SAME_TIME ? 'right_newer' : 'differs');
          }
        }
      }
    };
    walk('');
    entries.sort((a, b) => (a.relativePath < b.relativePath ? -1 : 1));
    const count = (...statuses: CompareStatus[]) => entries.filter((entry) => statuses.includes(entry.status)).length;
    return {
      leftRoot: left,
      rightRoot: right,
      entries,
      onlyLeft: count('only_left'),
      onlyRight: count('only_right'),
      differing: count('left_newer', 'right_newer', 'differs', 'type_conflict'),
      identical,
      truncated: false,
    };
  }
}

let backend: CompareBackend;
let unmount: () => void;

const dialogs = () => [...document.querySelectorAll<HTMLElement>('[role=dialog]')];
const compareWindow = () => dialogs().find((dialog) => dialog.textContent?.includes('Compare Folders')) ?? null;
const question = () => dialogs().find((dialog) => !dialog.textContent?.includes('Compare Folders')) ?? null;
const checkbox = (path: string) => document.querySelector<HTMLInputElement>(`input[aria-label="Include ${path}"]`);
const rows = () => [...document.querySelectorAll<HTMLTableRowElement>('tbody tr')];
const rowPaths = () => rows().map((row) => row.cells[1]?.textContent?.trim());
const buttonNamed = (name: string, within: ParentNode = document) =>
  [...within.querySelectorAll<HTMLButtonElement>('button')].find((button) => button.textContent?.trim() === name) ?? null;
const radioNamed = (name: string) =>
  [...document.querySelectorAll<HTMLElement>('[role=radio]')].find((radio) => radio.textContent?.trim() === name) ?? null;
const summary = () => compareWindow()?.querySelector('header [role=status]')?.textContent?.trim() ?? '';
/** Each row's include box: checked, unchecked, or off where it can't take part. */
const checks = () =>
  Object.fromEntries(
    rowPaths().map((path) => {
      const box = checkbox(path ?? '');
      return [path, box?.disabled ? 'off' : box?.checked ? 'yes' : 'no'];
    }),
  );

function mount(component: Parameters<typeof createVaporApp>[0], pinia: ReturnType<typeof createPinia>) {
  const host = document.createElement('div');
  document.body.append(host);
  const app = createVaporApp(component);
  app.use(pinia);
  app.mount(host);
  return () => {
    app.unmount();
    host.remove();
  };
}

/** Opens the window on the two folders and waits for the rows. */
async function openWindow(): Promise<void> {
  useFolderCompare().open(LEFT, RIGHT);
  await expect.poll(() => rows().length).toBeGreaterThan(0);
}

beforeEach(() => {
  const at = 5_000;
  backend = new CompareBackend({
    [`${LEFT}/a.jpg`]: { size: 300, modifiedAt: at },
    [`${LEFT}/b.jpg`]: { size: 40, modifiedAt: at + 100 },
    [`${LEFT}/c.jpg`]: { size: 50, modifiedAt: at },
    [`${LEFT}/d.jpg`]: { size: 70, modifiedAt: at },
    [`${LEFT}/e`]: { kind: 'directory', modifiedAt: at },
    [`${LEFT}/e/1.jpg`]: { size: 10, modifiedAt: at },
    [`${LEFT}/f`]: { size: 5, modifiedAt: at },
    [`${LEFT}/sub`]: { kind: 'directory', modifiedAt: at },
    [`${LEFT}/sub/g.jpg`]: { size: 9, modifiedAt: at },
    [`${LEFT}/sub/same.jpg`]: { size: 1, modifiedAt: at },
    [`${LEFT}/.hidden`]: { size: 1, modifiedAt: at },
    [`${RIGHT}/b.jpg`]: { size: 40, modifiedAt: at },
    [`${RIGHT}/c.jpg`]: { size: 60, modifiedAt: at + 100 },
    [`${RIGHT}/d.jpg`]: { size: 80, modifiedAt: at },
    [`${RIGHT}/f`]: { kind: 'directory', modifiedAt: at },
    [`${RIGHT}/f/inner.txt`]: { size: 3, modifiedAt: at },
    [`${RIGHT}/old.jpg`]: { size: 20, modifiedAt: at },
    [`${RIGHT}/sub`]: { kind: 'directory', modifiedAt: at },
    [`${RIGHT}/sub/same.jpg`]: { size: 1, modifiedAt: at },
  });
  backend.install();

  const pinia = createPinia();
  setActivePinia(pinia);
  // DialogHost mounts first, as in App.vue.
  const unmounts = [mount(DialogHost, pinia), mount(FolderCompare, pinia)];
  unmount = () => unmounts.forEach((each) => each());
});

afterEach(() => {
  unmount();
  backend.uninstall();
});

describe('comparing', () => {
  it('lists the differences, including what a sync to the right should take', async () => {
    await openWindow();
    expect(rowPaths()).toEqual(['a.jpg', 'b.jpg', 'c.jpg', 'd.jpg', 'e', 'f', 'old.jpg', 'sub/g.jpg']);
    expect(checks()).toEqual({
      'a.jpg': 'yes',
      'b.jpg': 'yes',
      'c.jpg': 'no',
      'd.jpg': 'yes',
      e: 'yes',
      f: 'no',
      'old.jpg': 'off',
      'sub/g.jpg': 'yes',
    });
    expect(backend.callsOf('folders_compare')[0]).toEqual({
      left: LEFT,
      right: RIGHT,
      options: { includeHidden: false, maxDepth: 64, compareContents: false },
    });
    expect(summary()).toBe('Copy 5 items (419 bytes plus 1 folder) to the right, replacing 2');
    const shown = compareWindow();
    expect(shown?.textContent).toContain('1 identical');
    expect(buttonNamed('Only left 3', shown ?? document)?.getAttribute('aria-pressed')).toBe('false');
    // The filter field has focus, so typing narrows the list at once.
    expect(document.activeElement?.getAttribute('aria-label')).toBe('Filter by path');
    const first = rows()[0];
    expect([...(first?.cells ?? [])].map((cell) => cell.textContent?.trim())).toEqual([
      '',
      'a.jpg',
      'Only left',
      'Copy',
      '300 bytes',
      expect.any(String),
      '—',
      '',
    ]);
  });

  it('takes the other side’s defaults when the direction turns', async () => {
    await openWindow();
    checkbox('a.jpg')?.click();
    expect(checkbox('a.jpg')?.checked).toBe(false);
    radioNamed('Right → Left')?.click();
    await expect.poll(() => radioNamed('Right → Left')?.getAttribute('aria-checked')).toBe('true');
    expect(checks()).toEqual({
      'a.jpg': 'off',
      'b.jpg': 'no',
      'c.jpg': 'yes',
      'd.jpg': 'yes',
      e: 'off',
      f: 'no',
      'old.jpg': 'yes',
      'sub/g.jpg': 'off',
    });
    expect(summary()).toBe('Copy 3 items (160 bytes) to the left, replacing 2');
  });

  it('narrows the rows by path and by status, and compares again with hidden items', async () => {
    await openWindow();
    await userEvent.keyboard('JPG');
    await expect.poll(rowPaths).toEqual(['a.jpg', 'b.jpg', 'c.jpg', 'd.jpg', 'old.jpg', 'sub/g.jpg']);
    buttonNamed('Only right 1')?.click();
    await expect.poll(rowPaths).toEqual(['old.jpg']);
    expect(buttonNamed('Only right 1')?.getAttribute('aria-pressed')).toBe('true');
    // The filter only narrows the view: the sync still takes every included row.
    expect(summary()).toContain('Copy 5 items');
    buttonNamed('Only right 1')?.click();
    await expect.poll(rowPaths).toHaveLength(6);

    // The box in the header takes every row shown that can take part.
    const all = document.querySelector<HTMLInputElement>('input[aria-label="Include every row shown"]');
    expect(all?.indeterminate).toBe(true);
    all?.click();
    await expect.poll(() => checkbox('c.jpg')?.checked).toBe(true);
    expect(checks()).toMatchObject({ 'a.jpg': 'yes', 'c.jpg': 'yes', 'old.jpg': 'off' });
    expect(all?.checked).toBe(true);
    all?.click();
    await expect.poll(() => checkbox('a.jpg')?.checked).toBe(false);
    // Rows the filter hides keep their choice.
    expect(summary()).toBe('Copy 1 item (1 folder) to the right');

    const hidden = [...document.querySelectorAll<HTMLLabelElement>('label')].find((label) =>
      label.textContent?.includes('Include hidden items'),
    );
    hidden?.querySelector('input')?.click();
    await expect.poll(() => backend.callsOf('folders_compare').length).toBe(2);
    expect(backend.callsOf('folders_compare')[1]?.options).toEqual({ includeHidden: true, maxDepth: 64, compareContents: false });
    await userEvent.keyboard('{Control>}a{/Control}hidden');
    await expect.poll(rowPaths).toEqual(['.hidden']);
    expect(buttonNamed('Only left 4')).not.toBeNull();

    const contents = [...document.querySelectorAll<HTMLLabelElement>('label')].find((label) =>
      label.textContent?.includes('Compare contents'),
    );
    contents?.querySelector('input')?.click();
    await expect.poll(() => backend.callsOf('folders_compare').length).toBe(3);
    expect(backend.callsOf('folders_compare')[2]?.options).toEqual({ includeHidden: true, maxDepth: 64, compareContents: true });
  });

  it('renders at most 1,000 rows, says how many more, and says when the backend stopped early', async () => {
    const entries: Difference_Serialize[] = Array.from({ length: 1_005 }, (_, index) => ({
      relativePath: `file-${String(index).padStart(4, '0')}`,
      name: `file-${index}`,
      isDir: false,
      left: { size: 1, modifiedAt: 1, isDir: false },
      right: null,
      status: 'only_left',
    }));
    backend.canned = { leftRoot: LEFT, rightRoot: RIGHT, entries, onlyLeft: 1_005, onlyRight: 0, differing: 0, identical: 0, truncated: true };
    await openWindow();
    expect(rows()).toHaveLength(1_000);
    expect(compareWindow()?.textContent).toContain('and 5 more');
    expect(compareWindow()?.textContent).toContain('The comparison stopped early');
    expect(summary()).toBe('Copy 1,005 items (1.0 KB) to the right');
    await userEvent.keyboard('file-100');
    await expect.poll(rowPaths).toEqual(['file-1000', 'file-1001', 'file-1002', 'file-1003', 'file-1004']);
    expect(compareWindow()?.textContent).not.toContain('and 5 more');
  });

  it('opens on local folders only', async () => {
    useFolderCompare().open('remote://nas/photos', RIGHT);
    expect(useNotices().current?.text).toContain('Only local folders can be compared');
    useFolderCompare().open(LEFT, 'archive://%2Fhome%2Ftest%2Fa.zip!/');
    expect(useFolderCompare().isOpen).toBe(false);
    expect(compareWindow()).toBeNull();
    expect(backend.callsOf('folders_compare')).toEqual([]);
  });

  it('closes with Escape', async () => {
    await openWindow();
    await userEvent.keyboard('{Escape}');
    await expect.poll(compareWindow).toBeNull();
    expect(useFolderCompare().isOpen).toBe(false);
  });
});

describe('syncing', () => {
  it('copies the included items as a job, compares again, and undo takes the new copies back', async () => {
    await openWindow();
    buttonNamed('Sync')?.click();
    await expect.poll(() => backend.callsOf('folders_compare').length).toBe(2);
    await expect.poll(rowPaths).toEqual(['c.jpg', 'f', 'old.jpg']);

    const [sync] = backend.started('sync');
    expect(sync?.items).toEqual([
      { from: `${LEFT}/a.jpg`, to: `${RIGHT}/a.jpg` },
      { from: `${LEFT}/b.jpg`, to: `${RIGHT}/b.jpg`, overwrite: true },
      { from: `${LEFT}/d.jpg`, to: `${RIGHT}/d.jpg`, overwrite: true },
      { from: `${LEFT}/e`, to: `${RIGHT}/e` },
      { from: `${LEFT}/sub/g.jpg`, to: `${RIGHT}/sub/g.jpg` },
    ]);
    expect(sync?.trash).toEqual([]);
    expect(backend.has(`${RIGHT}/e/1.jpg`)).toBe(true);
    expect(backend.items.get(`${RIGHT}/d.jpg`)?.size).toBe(70);
    const [job] = useJobs().jobs;
    expect(job?.label).toBe('Syncing “photos” to the right');
    expect(job?.status).toBe('completed');

    await useOperations().undo();
    expect(backend.names(RIGHT)).toEqual(['b.jpg', 'c.jpg', 'd.jpg', 'f', 'old.jpg', 'sub']);
    expect(backend.names(`${RIGHT}/sub`)).toEqual(['same.jpg']);
  });

  it('asks before mirror mode moves items to the Trash, and does nothing when cancelled', async () => {
    await openWindow();
    const mirror = [...document.querySelectorAll<HTMLLabelElement>('label')].find((label) => label.textContent?.trim() === 'Mirror');
    mirror?.querySelector('input')?.click();
    await expect.poll(() => checkbox('old.jpg')?.checked).toBe(true);
    expect(summary()).toBe('Copy 5 items (419 bytes plus 1 folder) to the right, replacing 2; move 1 to the Trash');

    buttonNamed('Sync')?.click();
    await expect.poll(() => question()?.textContent ?? '').toContain('“old.jpg” is only on the right');
    expect(question()?.textContent).toContain('Move 1 item to the Trash?');
    // Escape answers the question alone; the window stays open under it.
    await userEvent.keyboard('{Escape}');
    await expect.poll(question).toBeNull();
    expect(compareWindow()).not.toBeNull();
    expect(backend.started()).toEqual([]);

    buttonNamed('Sync')?.click();
    await expect.poll(question).not.toBeNull();
    buttonNamed('Sync and Move to Trash', question() ?? document)?.click();
    await expect.poll(() => backend.callsOf('folders_compare').length).toBe(2);
    expect(backend.started('sync')[0]?.trash).toEqual([`${RIGHT}/old.jpg`]);
    expect(backend.trash.has(`${RIGHT}/old.jpg`)).toBe(true);
    expect(backend.started('sync')[0]?.items).toHaveLength(5);
    await expect.poll(rowPaths).toEqual(['c.jpg', 'f']);
  });

  it('replaces an item of the other type by sending it to the Trash first', async () => {
    await openWindow();
    checkbox('f')?.click();
    await expect.poll(summary).toBe('Copy 6 items (424 bytes plus 1 folder) to the right, replacing 3');
    buttonNamed('Sync')?.click();
    await expect.poll(() => backend.callsOf('folders_compare').length).toBe(2);
    expect(backend.started('sync')[0]?.trash).toEqual([`${RIGHT}/f`]);
    expect(backend.started('sync')[0]?.items).toContainEqual({ from: `${LEFT}/f`, to: `${RIGHT}/f` });
    expect(backend.items.get(`${RIGHT}/f`)).toMatchObject({ kind: 'file', size: 5 });
    await expect.poll(rowPaths).toEqual(['c.jpg', 'old.jpg']);
  });
});
