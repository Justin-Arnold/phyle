import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { commands, type JournalEntry_Serialize } from '@/api/bindings';
import { useFolderCompare } from '@/stores/folderCompare';
import { useJobs } from '@/stores/jobs';
import { useToolRuns } from '@/stores/toolRuns';
import { useJournal } from '@/stores/journal';
import { useLaunching } from '@/stores/launching';
import { useLayout } from '@/stores/layout';
import { useOperations } from '@/stores/operations';
import { useQuitting } from '@/stores/quitting';
import { usePane } from '@/stores/pane';
import { useNotices } from '@/stores/notices';
import { useWorkspace } from '@/stores/workspace';
import { FakeBackend } from '@/testing/fakeBackend';
import { WRONG_PASSWORD } from '@/testing/jobs';
import '@/theme/app.css';
import DialogHost from './DialogHost.vue';
import JobStrip from './JobStrip.vue';
import PaneView from './PaneView.vue';
import PreviewPanel from './preview/PreviewPanel.vue';

const HOME = '/home/test';
const DOCS = `${HOME}/docs`;

let backend: FakeBackend;
let unmount: () => void;

const dialog = () => document.querySelector<HTMLElement>('[role=dialog]');
const dialogField = () => dialog()?.querySelector<HTMLInputElement>('input') ?? null;
const list = (pane: 'left' | 'right') => document.querySelector<HTMLElement>(`[role=listbox][data-pane=${pane}]`);
const strip = () => document.querySelector<HTMLElement>('footer[aria-label=Jobs]');
const buttonNamed = (name: string, within: ParentNode = document) =>
  [...within.querySelectorAll<HTMLButtonElement>('button')].find((button) => button.textContent?.trim() === name) ?? null;

function mount(component: Parameters<typeof createVaporApp>[0], props: Record<string, unknown>, parent: HTMLElement) {
  const host = document.createElement('div');
  host.style.display = 'flex';
  host.style.flex = '1';
  parent.append(host);
  const app = createVaporApp(component, props);
  app.use(pinia);
  app.mount(host);
  return () => {
    app.unmount();
    host.remove();
  };
}

let pinia: ReturnType<typeof createPinia>;

/** Focuses `path` in the left pane's list. */
async function focusLeft(path: string): Promise<void> {
  usePane('left').focusPath(path);
  await nextTick();
  list('left')?.focus();
}

beforeEach(async () => {
  backend = new FakeBackend({
    [`${HOME}/b.txt`]: { size: 100 },
    [`${HOME}/notes.txt`]: { size: 100 },
    [DOCS]: { kind: 'directory' },
    [`${DOCS}/b.txt`]: { size: 5 },
    '/root': { kind: 'directory' },
  });
  backend.deniedFolders.add('/root');
  backend.install();

  pinia = createPinia();
  setActivePinia(pinia);
  const root = document.createElement('div');
  root.style.cssText = 'display:flex;flex-direction:column;height:700px;width:1000px';
  const panes = document.createElement('div');
  panes.style.cssText = 'display:flex;flex:1;min-height:0';
  root.append(panes);
  document.body.append(root);
  const unmounts = [
    mount(PaneView, { paneId: 'left' }, panes),
    mount(PaneView, { paneId: 'right' }, panes),
    mount(JobStrip, {}, root),
    mount(DialogHost, {}, document.body),
  ];
  unmount = () => {
    unmounts.forEach((each) => each());
    root.remove();
  };
  await usePane('left').open(HOME);
  await usePane('right').open(DOCS);
  await nextTick();
  useWorkspace().focusPane('left');
});

afterEach(() => {
  unmount();
  backend.uninstall();
});

describe('new folders and files', () => {
  it('makes a folder with F7 and focuses it', async () => {
    await userEvent.keyboard('{F7}');
    await expect.poll(dialogField).not.toBeNull();
    expect(dialogField()?.value).toBe('New Folder');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.has(`${HOME}/New Folder`)).toBe(true);
    await expect.poll(() => usePane('left').focused?.name).toBe('New Folder');
    expect(document.activeElement).toBe(list('left'));
  });

  it('asks for the password where access is denied, once more after a wrong one', async () => {
    await usePane('left').open('/root');
    list('left')?.focus();
    await userEvent.keyboard('{F7}');
    await expect.poll(dialogField).not.toBeNull();
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Administrator password');
    expect(dialogField()?.type).toBe('password');
    await userEvent.keyboard('wrong{Enter}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('didn’t accept');
    expect(dialogField()?.value).toBe('');
    await userEvent.keyboard('secret{Enter}');
    await expect.poll(() => backend.has('/root/New Folder')).toBe(true);
    expect(backend.callsOf('folder_create').map((args) => args.sudoPassword)).toEqual([null, 'wrong', 'secret']);
  });
});

describe('rename', () => {
  it('selects the name without its extension, and undo puts it back', async () => {
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{F2}');
    await expect.poll(dialogField).not.toBeNull();
    const field = dialogField();
    expect([field?.selectionStart, field?.selectionEnd]).toEqual([0, 5]);
    await userEvent.keyboard('plans{Enter}');
    await expect.poll(() => backend.names(HOME)).toEqual(['b.txt', 'docs', 'plans.txt']);
    await expect.poll(() => usePane('left').focused?.name).toBe('plans.txt');

    await useOperations().undo();
    expect(backend.names(HOME)).toEqual(['b.txt', 'docs', 'notes.txt']);
  });

  it('asks about a taken name, and Keep Both renames to a free one', async () => {
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{F2}');
    await expect.poll(dialogField).not.toBeNull();
    await userEvent.keyboard('{Control>}a{/Control}b.txt{Enter}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('“b.txt” already exists');
    expect(document.activeElement?.textContent?.trim()).toBe('Keep Both');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.names(HOME)).toEqual(['b.txt', 'b.txt-1', 'docs']);
  });
});

describe('inside a folder open in place', () => {
  beforeEach(async () => {
    await usePane('left').setExpanded(DOCS, true);
    await expect.poll(() => usePane('left').paths.includes(`${DOCS}/b.txt`)).toBe(true);
  });

  it('renames against the names in the item’s own folder', async () => {
    await focusLeft(`${DOCS}/b.txt`);
    await userEvent.keyboard('{F2}');
    await expect.poll(dialogField).not.toBeNull();
    // notes.txt is taken in the pane's folder, not in docs.
    await userEvent.keyboard('{Control>}a{/Control}notes.txt{Enter}');
    await expect.poll(() => backend.names(DOCS)).toEqual(['notes.txt']);
    await expect.poll(() => usePane('left').paths.includes(`${DOCS}/notes.txt`)).toBe(true);
  });

  it('deletes, and the open folder shows it gone', async () => {
    await focusLeft(`${DOCS}/b.txt`);
    await userEvent.keyboard('{Delete}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('goes to the Trash');
    buttonNamed('Move to Trash', dialog() ?? document)?.click();
    await expect.poll(() => backend.has(`${DOCS}/b.txt`)).toBe(false);
    await expect.poll(() => usePane('left').paths.includes(`${DOCS}/b.txt`)).toBe(false);
    expect(usePane('left').paths).toContain(DOCS);
  });
});

describe('delete', () => {
  it('refreshes a remote folder both open in place and shown in the other pane after a delete', async () => {
    const share = 'remote://nas/share';
    const folder = `${share}/backup`;
    const path = `${folder}/old.txt`;
    backend.add(path);
    backend.add(`${folder}/keep.txt`);
    backend.jobs.hold = true;
    await usePane('left').open(share);
    await usePane('left').setExpanded(folder, true);
    await usePane('right').open(folder);
    await focusLeft(path);
    await userEvent.keyboard('{Delete}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('deleted from the remote');
    buttonNamed('Delete', dialog() ?? document)?.click();
    await expect.poll(() => useJobs().jobs[0]?.status).toBe('running');
    backend.jobs.release();
    await expect.poll(() => backend.has(path)).toBe(false);
    await expect.poll(() => usePane('left').paths).toEqual([folder, `${folder}/keep.txt`]);
    await expect.poll(() => usePane('right').paths).toEqual([`${folder}/keep.txt`]);
    expect(list('left')?.textContent).not.toContain('old.txt');
    expect(list('right')?.textContent).not.toContain('old.txt');
  });

  it('asks, moves to the Trash as a job, and undo restores', async () => {
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{Delete}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('“notes.txt” goes to the Trash.');
    // Cancel has focus, so Enter alone never deletes.
    expect(document.activeElement?.textContent?.trim()).toBe('Cancel');
    buttonNamed('Move to Trash', dialog() ?? document)?.click();
    await expect.poll(() => backend.has(`${HOME}/notes.txt`)).toBe(false);
    expect(backend.trash.has(`${HOME}/notes.txt`)).toBe(true);
    await expect.poll(() => strip()?.textContent ?? '').toContain('Done');

    await useOperations().undo();
    expect(backend.has(`${HOME}/notes.txt`)).toBe(true);
  });

  it('gives focus back to the list when the question is cancelled', async () => {
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{Delete}');
    await expect.poll(dialog).not.toBeNull();
    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();
    await expect.poll(() => document.activeElement).toBe(list('left'));
    expect(backend.has(`${HOME}/notes.txt`)).toBe(true);
  });
});

describe('copy and move', () => {
  it('copies all 30 picks to the destination chosen by mouse Back over the inactive pane', async () => {
    const names = Array.from({ length: 30 }, (_, index) => `photo-${index}.jpg`);
    for (const name of names) {
      backend.add(`/photos/${name}`);
    }
    await usePane('left').open('/photos');
    await usePane('right').open(HOME);
    await userEvent.keyboard('{Control>}a{/Control}');
    const row = list('right')!.querySelector('[role=option]')!;
    const back = () => row.dispatchEvent(new MouseEvent('mousedown', { button: 3, bubbles: true }));
    await userEvent.keyboard('{F7}');
    await expect.poll(dialogField).not.toBeNull();
    back();
    expect(usePane('right').loading).toBe(false);
    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();
    back();
    await expect.poll(() => usePane('right').location).toBe(DOCS);
    expect(document.activeElement).toBe(list('left'));
    await userEvent.keyboard('{F5}');
    await expect.poll(() => backend.started('copy')).toHaveLength(1);
    const items = backend.started('copy')[0]!.items;
    expect(items).toHaveLength(30);
    for (const name of names) {
      expect(items).toContainEqual(expect.objectContaining({ from: `/photos/${name}`, to: `${DOCS}/${name}` }));
    }
  });

  it('copies to the other pane with F5, asking about a clash first', async () => {
    // Pick b.txt and notes.txt, which follow the docs folder.
    await focusLeft(`${HOME}/b.txt`);
    await userEvent.keyboard('{Insert}{Insert}');
    expect(usePane('left').selectedPaths).toEqual([`${HOME}/b.txt`, `${HOME}/notes.txt`]);
    await userEvent.keyboard('{F5}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('“b.txt” already exists');
    expect(dialog()?.textContent).toContain('Keep Both saves the incoming one as “b.txt-1”');
    buttonNamed('Skip', dialog() ?? document)?.click();
    await expect.poll(() => backend.names(DOCS)).toEqual(['b.txt', 'notes.txt']);
    expect(backend.items.get(`${DOCS}/b.txt`)?.size).toBe(5);
    await expect.poll(() => strip()?.textContent ?? '').toContain('Skipped 1 item: “b.txt”');
    expect(backend.started('copy')[0]?.items.map((item) => item.from)).toEqual([`${HOME}/notes.txt`]);

    // A copy is undone by sending the new copy to the Trash.
    await useOperations().undo();
    expect(backend.names(DOCS)).toEqual(['b.txt']);
  });

  it('drops onto a column of column view, and onto a folder in one, without selecting the page’s text', async () => {
    backend.add(`${DOCS}/inner`, { kind: 'directory' });
    const right = usePane('right');
    await right.open(HOME);
    right.setView('columns');
    right.focusPath(DOCS);
    const column = () => document.querySelector<HTMLElement>(`[data-column-pane=right][data-column-folder="${DOCS}"]`);
    const inner = () => column()?.querySelector<HTMLElement>(`[data-path="${DOCS}/inner"]`) ?? document.body;
    await expect.poll(() => inner()).not.toBe(document.body);
    const row = (path: string) => list('left')?.querySelector<HTMLElement>(`[data-path="${path}"]`) ?? document.body;

    // A folder's row in a column is that folder.
    await userEvent.dragAndDrop(row(`${HOME}/b.txt`), inner());
    await expect.poll(() => backend.has(`${DOCS}/inner/b.txt`)).toBe(true);
    // A drag selects none of the text it crosses, which would swallow the next drag's release.
    expect(window.getSelection()?.toString()).toBe('');

    // A column's empty space is its folder.
    await userEvent.dragAndDrop(row(`${HOME}/notes.txt`), column() ?? document.body, { targetPosition: { x: 60, y: 200 } });
    await expect.poll(() => backend.has(`${DOCS}/notes.txt`)).toBe(true);
    expect(backend.started('move')).toHaveLength(2);
  });

  it('keeps a folder opened as ~ by its full path, so a move out of it shows', async () => {
    // The default favourites are saved as ~ and ~/Desktop and the like.
    await usePane('left').open('~');
    expect(usePane('left').location).toBe(HOME);
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{F6}');
    await expect.poll(() => backend.has(`${DOCS}/notes.txt`)).toBe(true);
    await expect.poll(() => list('left')?.querySelector(`[data-path="${HOME}/notes.txt"]`) ?? null).toBeNull();
  });

  it('Ctrl-drags only the row pressed, and a Ctrl click still adds to the selection', async () => {
    const row = (path: string) => list('left')?.querySelector<HTMLElement>(`[data-path="${path}"]`) ?? document.body;
    await focusLeft(`${HOME}/b.txt`);
    expect(usePane('left').selectedPaths).toEqual([`${HOME}/b.txt`]);

    // Ctrl held: a copy of notes.txt alone, though b.txt shows as selected.
    await userEvent.keyboard('{Control>}');
    await userEvent.dragAndDrop(row(`${HOME}/notes.txt`), list('right') ?? document.body);
    await userEvent.keyboard('{/Control}');
    await expect.poll(() => backend.has(`${DOCS}/notes.txt`)).toBe(true);
    expect(backend.started('copy').map((request) => request.items.map((item) => item.from))).toEqual([[`${HOME}/notes.txt`]]);
    expect(backend.has(`${HOME}/notes.txt`)).toBe(true);
    expect(usePane('left').selectedPaths).toEqual([`${HOME}/notes.txt`]);

    await focusLeft(`${HOME}/b.txt`);
    await userEvent.click(row(`${HOME}/notes.txt`), { modifiers: ['Control'] });
    expect(usePane('left').selectedPaths).toEqual([`${HOME}/b.txt`, `${HOME}/notes.txt`]);
  });

  it('moves with a plain drag within one share of a server, and copies to another share', async () => {
    const media = 'remote://nas/Media';
    const backup = 'remote://nas/Backup';
    backend.add(`${media}/film.mkv`, { size: 100 });
    backend.add(`${media}/notes.txt`, { size: 5 });
    backend.add(`${media}/sub`, { kind: 'directory' });
    backend.add(backup, { kind: 'directory' });
    // The share is the first folder of a server remote's path.
    const shareOf = (path: string) => path.split('/')[3];
    backend.sameDevice = (paths, folder) => paths.every((path) => shareOf(path) === shareOf(folder));
    await usePane('left').open(media);
    await usePane('right').open(`${media}/sub`);
    const row = (path: string) => list('left')?.querySelector<HTMLElement>(`[data-path="${path}"]`) ?? document.body;
    await expect.poll(() => row(`${media}/film.mkv`)).not.toBe(document.body);

    await userEvent.dragAndDrop(row(`${media}/film.mkv`), list('right') ?? document.body);
    await expect.poll(() => backend.has(`${media}/sub/film.mkv`)).toBe(true);
    expect(backend.has(`${media}/film.mkv`)).toBe(false);
    expect(backend.started('move')).toHaveLength(1);

    await usePane('right').open(backup);
    await userEvent.dragAndDrop(row(`${media}/notes.txt`), list('right') ?? document.body);
    await expect.poll(() => backend.has(`${backup}/notes.txt`)).toBe(true);
    expect(backend.has(`${media}/notes.txt`)).toBe(true);
    expect(backend.started('copy')).toHaveLength(1);
  });

  it('refuses to copy a folder into itself', async () => {
    await usePane('right').open(HOME);
    await focusLeft(DOCS);
    await userEvent.keyboard('{F5}');
    await expect.poll(() => strip()?.textContent ?? '').toContain('is already in that folder');
    expect(backend.started('copy')).toEqual([]);
  });

  it('shows the items a failed move left behind, and why', async () => {
    await usePane('right').open('/root');
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{F6}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Administrator password');
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => strip()?.textContent ?? '').toContain('Permission denied');
    expect(backend.has(`${HOME}/notes.txt`)).toBe(true);
    buttonNamed('Details', strip() ?? document)?.click();
    await expect.poll(() => document.querySelector('[aria-label^="Items that failed"]')?.textContent ?? '').toContain(
      'notes.txt',
    );
  });
});

describe('jobs', () => {
  it('moves as root with the administrator password, running just the denied items again', async () => {
    await usePane('right').open('/root');
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{F6}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Administrator password');
    await userEvent.keyboard('secret{Enter}');
    await expect.poll(() => backend.has('/root/notes.txt')).toBe(true);
    expect(backend.has(`${HOME}/notes.txt`)).toBe(false);
    expect(backend.callsOf('job_retry').map((args) => args.sudoPassword)).toEqual(['secret']);
    await expect.poll(() => strip()?.textContent ?? '').toContain('Done');
  });

  it('shows a job waiting its turn as Queued, and Start now runs it', async () => {
    backend.jobs.hold = true;
    const jobs = useJobs();
    const first = jobs.run({ request: { kind: 'copy', items: [{ from: `${HOME}/notes.txt`, to: `${DOCS}/notes.txt` }] }, label: 'First copy' });
    await expect.poll(() => jobs.jobs.map((job) => job.status)).toEqual(['running']);
    const second = jobs.run({ request: { kind: 'copy', items: [{ from: `${HOME}/b.txt`, to: `${DOCS}/c.txt` }] }, label: 'Second copy' });
    await expect.poll(() => jobs.jobs.map((job) => job.status)).toEqual(['running', 'queued']);

    buttonNamed('1 of 2 jobs running', strip() ?? document)?.click();
    await expect.poll(() => document.body.textContent ?? '').toContain('Queued');
    buttonNamed('Start now')?.click();
    await expect.poll(() => jobs.jobs.map((job) => job.status)).toEqual(['running', 'running']);

    backend.jobs.release();
    await expect.poll(() => jobs.jobs.map((job) => job.status)).toEqual(['completed', 'completed']);
    await Promise.all([first, second]);
    expect(backend.names(DOCS)).toEqual(['b.txt', 'c.txt', 'notes.txt']);
  });

  it('shows Paused once the backend says so, and goes on after Resume', async () => {
    backend.jobs.hold = true;
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{F5}');
    await expect.poll(() => buttonNamed('Pause', strip() ?? document)).not.toBeNull();
    buttonNamed('Pause', strip() ?? document)?.click();
    await expect.poll(() => strip()?.textContent ?? '').toContain('Paused');
    expect(backend.callsOf('job_pause')).toHaveLength(1);

    buttonNamed('Resume', strip() ?? document)?.click();
    await expect.poll(() => buttonNamed('Pause', strip() ?? document)).not.toBeNull();
    backend.jobs.release();
    await expect.poll(() => backend.has(`${DOCS}/notes.txt`)).toBe(true);
    await expect.poll(() => strip()?.textContent ?? '').toContain('Done');
  });

  it('runs a failed copy’s items again with Retry', async () => {
    backend.jobs.hold = true;
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{F5}');
    await expect.poll(() => useJobs().jobs[0]?.status).toBe('running');
    // The file goes before the copy reaches it.
    backend.items.delete(`${HOME}/notes.txt`);
    backend.jobs.release();
    await expect.poll(() => strip()?.textContent ?? '').toContain('No such item');

    backend.jobs.hold = false;
    backend.add(`${HOME}/notes.txt`, { size: 100 });
    buttonNamed('Retry', strip() ?? document)?.click();
    await expect.poll(() => backend.has(`${DOCS}/notes.txt`)).toBe(true);
    await expect.poll(() => useJobs().jobs[0]?.status).toBe('completed');
    expect(backend.callsOf('job_retry').map((args) => args.sudoPassword)).toEqual([null]);
  });

  it('shows a job a quit cut short as Interrupted, until it’s dismissed', async () => {
    backend.jobs.interrupted(
      { kind: 'copy', items: [{ from: `${HOME}/notes.txt`, to: `${DOCS}/notes.txt` }] },
      'Copying notes.txt',
    );
    await useJobs().start();

    await expect.poll(() => strip()?.textContent ?? '').toContain('Interrupted when Phyle last closed');
    expect(buttonNamed('Retry', strip() ?? document)).toBeNull();
    // Its request wasn't kept, so it can't resume.
    expect(buttonNamed('Resume', strip() ?? document)).toBeNull();
    buttonNamed('Dismiss', strip() ?? document)?.click();
    await expect.poll(() => useJobs().jobs).toEqual([]);
    expect(backend.callsOf('job_dismiss')).toHaveLength(1);
  });

  it('resumes a job a quit cut short in the same job', async () => {
    const id = backend.jobs.interrupted(
      { kind: 'copy', items: [{ from: `${HOME}/notes.txt`, to: `${DOCS}/notes.txt` }] },
      'Copying notes.txt',
      { canResume: true },
    );
    await useJobs().start();

    await expect.poll(() => buttonNamed('Resume', strip() ?? document)).not.toBeNull();
    buttonNamed('Resume', strip() ?? document)?.click();

    await expect.poll(() => backend.has(`${DOCS}/notes.txt`)).toBe(true);
    await expect.poll(() => useJobs().jobs.map((job) => [job.id, job.status])).toEqual([[id, 'completed']]);
    expect(backend.callsOf('job_resume')).toEqual([{ jobId: id, sudoPassword: null }]);
  });

  it('asks for the password to resume a job that ran as root, and says when sudo refuses it', async () => {
    const id = backend.jobs.interrupted(
      { kind: 'copy', items: [{ from: `${HOME}/notes.txt`, to: `${DOCS}/notes.txt` }] },
      'Copying notes.txt',
      { canResume: true, asRoot: true },
    );
    await useJobs().start();

    buttonNamed('Resume', strip() ?? document)?.click();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('needs the password');
    await userEvent.keyboard(`${WRONG_PASSWORD}{Enter}`);
    await expect.poll(() => strip()?.textContent ?? '').toContain('sudo didn’t accept that password');
    expect(useJobs().jobs[0]?.status).toBe('interrupted');

    buttonNamed('Resume', strip() ?? document)?.click();
    await expect.poll(() => dialog()).not.toBeNull();
    await userEvent.keyboard('right{Enter}');
    await expect.poll(() => useJobs().jobs[0]?.status).toBe('completed');
    expect(backend.callsOf('job_resume')).toEqual([
      { jobId: id, sudoPassword: WRONG_PASSWORD },
      { jobId: id, sudoPassword: 'right' },
    ]);
  });

  it('leaves a job that ran as root interrupted when the password isn’t given', async () => {
    backend.jobs.interrupted(
      { kind: 'copy', items: [{ from: `${HOME}/notes.txt`, to: `${DOCS}/notes.txt` }] },
      'Copying notes.txt',
      { canResume: true, asRoot: true },
    );
    await useJobs().start();

    buttonNamed('Resume', strip() ?? document)?.click();
    await expect.poll(() => dialog()).not.toBeNull();
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => dialog()).toBeNull();
    expect(backend.callsOf('job_resume')).toEqual([]);
    expect(useJobs().jobs[0]?.status).toBe('interrupted');
  });
});

describe('the file menu', () => {
  it('filters its items, and the picked command’s dialog keeps focus', async () => {
    await focusLeft(`${HOME}/notes.txt`);
    const row = document.querySelector<HTMLElement>('[role=option][aria-selected=true]');
    const box = row?.getBoundingClientRect();
    row?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: (box?.left ?? 0) + 20, clientY: (box?.top ?? 0) + 5 }),
    );
    const menu = () => document.querySelector<HTMLElement>('[role=menu]');
    await expect.poll(menu).not.toBeNull();
    const filter = menu()?.querySelector<HTMLInputElement>('input[type=search]');
    expect(filter).toBeTruthy();
    filter?.focus();
    await userEvent.keyboard('ren');
    await expect.poll(() => [...(menu()?.querySelectorAll('[role=menuitem]') ?? [])].map((item) => item.textContent?.trim())).toEqual([
      'Rename…F2',
      'Batch rename…Shift+F2',
    ]);
    await userEvent.keyboard('{ArrowDown}{Enter}');
    await expect.poll(() => dialogField()?.value).toBe('notes.txt');
    await expect.poll(() => document.activeElement).toBe(dialogField());
  });

  it('compares the two panes’ folders from the folder’s menu', async () => {
    const box = list('left')?.getBoundingClientRect();
    // Below the rows is the folder's empty space.
    list('left')?.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: (box?.left ?? 0) + 20, clientY: (box?.bottom ?? 0) - 20 }),
    );
    const menu = () => document.querySelector<HTMLElement>('[role=menu]');
    await expect.poll(menu).not.toBeNull();
    const compare = [...(menu()?.querySelectorAll<HTMLElement>('[role=menuitem]') ?? [])].find((item) => item.textContent?.startsWith('Compare'));
    expect(compare?.textContent?.trim()).toBe('Compare with other pane…F9');
    await userEvent.click(compare as HTMLElement);
    await expect.poll(() => useFolderCompare().folders).toEqual({ left: HOME, right: DOCS });
  });
});

describe('open with', () => {
  it('uses the whole selection in display order and keeps it while the chooser is open', async () => {
    const paths = [`${HOME}/b.txt`, `${HOME}/notes.txt`];
    const pane = usePane('left');
    await focusLeft(paths[1]!);
    pane.select((sel) => ({ ...sel, picked: new Set([...paths].reverse()) }));
    useWorkspace().activeCommands()?.openWith();
    await expect.poll(() => dialog()?.textContent).toContain('Open 2 files with');
    expect(backend.callsOf('launch_choices')).toEqual([{ paths }]);
    pane.focusPath(DOCS);
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.callsOf('launch_with')).toEqual([
      { request: { paths, appId: 'org.gnome.TextEditor.desktop', remember: false, confirmed: null } },
    ]);
  });

  it.each([true, false])('confirms separate launches before opening a batch, approve=%s', async (approve) => {
    const entries = Array.from({ length: 10 }, (_, i) => ({
      kind: 'file' as const, name: `${i}.txt`, path: `${HOME}/${i}.txt`,
    }));
    const pending = useLaunching().openWith(entries);
    await expect.poll(() => dialog()?.textContent).toContain('Open 10 files with');
    await userEvent.click(dialog()!.querySelector<HTMLInputElement>('input[type=checkbox]')!);
    await userEvent.click(buttonNamed('Open', dialog()!)!);
    await expect.poll(() => dialog()?.textContent).toContain('10 separate launches');
    expect(backend.savedApp).toBeNull();
    await userEvent.click(buttonNamed(approve ? 'Open files' : 'Cancel', dialog()!)!);
    await pending;
    expect(backend.callsOf('launch_with')).toHaveLength(approve ? 2 : 1);
    expect(backend.savedApp).toBe(approve ? 'org.gnome.TextEditor.desktop' : null);
    if (approve) {
      expect(backend.callsOf('launch_with')[1]).toMatchObject({
        request: { confirmed: { appName: 'Text Editor', count: 10 }, paths: entries.map((entry) => entry.path) },
      });
    }
  });


  it('finds other apps without expanding, restores the old list and never opens hidden choices', async () => {
    await focusLeft(`${HOME}/notes.txt`);
    useWorkspace().activeCommands()?.openWith();
    const search = () => dialog()?.querySelector<HTMLInputElement>('input[type=search]');
    await expect.poll(search).not.toBeNull();
    await userEvent.keyboard('kaTe');
    await expect.poll(() => search()?.value).toBe('kaTe');
    expect(dialog()?.textContent).toContain('Kate');
    expect(dialog()?.textContent).not.toContain('Text Editor');
    await userEvent.fill(search()!, 'missing');
    await userEvent.keyboard('{Enter}');
    expect(buttonNamed('Open', dialog()!)?.disabled).toBe(true);
    expect(backend.callsOf('launch_with')).toHaveLength(0);
    await userEvent.clear(search()!);
    expect(dialog()?.textContent).not.toContain('Kate');
    await userEvent.click(buttonNamed('Show other apps', dialog()!)!);
    await userEvent.fill(search()!, 'code');
    await userEvent.clear(search()!);
    expect(dialog()?.textContent).toContain('Kate');
    await userEvent.fill(search()!, 'kate');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.callsOf('launch_with')).toMatchObject([{ request: { appId: 'kate.desktop', remember: false } }]);
  });

  it('waits for Show other apps when the file has no recommendations', async () => {
    backend.noRecommendations = true;
    await focusLeft(`${HOME}/notes.txt`);
    useWorkspace().activeCommands()?.openWith();
    await expect.poll(() => dialog()?.textContent).toContain('No recommended apps');
    expect(dialog()?.textContent).not.toContain('Kate');
    await userEvent.click(buttonNamed('Show other apps', dialog()!)!);
    expect(buttonNamed('Open', dialog()!)?.disabled).toBe(true);
    const kate = dialog()?.querySelector('[role=option]') as HTMLElement;
    expect(kate.textContent).toContain('Kate');
    await userEvent.click(kate);
    await userEvent.click(buttonNamed('Open', dialog()!)!);
    await expect.poll(() => backend.callsOf('launch_with')).toMatchObject([{ request: { appId: 'kate.desktop' } }]);
  });

  it('starts checked on a direct request with no default and resets explicitly without launching', async () => {
    backend.withoutApp.add(`${HOME}/notes.txt`);
    await focusLeft(`${HOME}/notes.txt`);
    useWorkspace().activeCommands()?.openWith();
    const check = () => dialog()?.querySelector<HTMLInputElement>('input[type=checkbox]');
    await expect.poll(() => check()?.checked).toBe(true);
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.savedApp).toBe('org.gnome.TextEditor.desktop');
    useWorkspace().activeCommands()?.openWith();
    await expect.poll(() => check()?.checked).toBe(false);
    await userEvent.keyboard('{ArrowDown}{Enter}');
    await expect.poll(() => backend.callsOf('launch_with')).toHaveLength(2);
    expect(backend.savedApp).toBe('org.gnome.TextEditor.desktop');
    useWorkspace().activeCommands()?.openWith();
    const reset = () => buttonNamed('Reset to system default', dialog() ?? document);
    await expect.poll(reset).not.toBeNull();
    await userEvent.click(reset()!);
    await expect.poll(() => backend.callsOf('launch_reset_default')).toEqual([{ key: 'mime:text/plain' }]);
    expect(backend.savedApp).toBeNull();
    expect(backend.callsOf('launch_with')).toHaveLength(2);
  });

  it('lists the apps with the default picked, and opens with the one chosen', async () => {
    await focusLeft(`${HOME}/notes.txt`);
    useWorkspace().activeCommands()?.openWith();
    await expect.poll(() => dialog()?.textContent ?? '').toContain('Open “notes.txt” with');
    await expect.poll(() => document.activeElement?.textContent ?? '').toContain('Text Editor');
    await userEvent.keyboard('{ArrowDown}{Enter}');
    await expect.poll(() => backend.callsOf('launch_with')).toEqual([
      { request: { paths: [`${HOME}/notes.txt`], appId: 'code.desktop', remember: false, confirmed: null } },
    ]);
  });

  it('asks which app when nothing opens the file, keeping the one picked', async () => {
    backend.withoutApp.add(`${HOME}/notes.txt`);
    await focusLeft(`${HOME}/notes.txt`);
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.callsOf('launch_default')).toEqual([{ path: `${HOME}/notes.txt` }]);
    await expect.poll(() => dialog()?.textContent ?? '').toContain('No app is set to open Plain text document. Pick one.');
    expect(dialog()?.querySelector<HTMLInputElement>('input[type=checkbox]')?.checked).toBe(true);
    await expect.poll(() => document.activeElement?.textContent ?? '').toContain('Text Editor');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.callsOf('launch_with')).toEqual([
      { request: { paths: [`${HOME}/notes.txt`], appId: 'org.gnome.TextEditor.desktop', remember: true, confirmed: null } },
    ]);
    expect(useNotices().current).toBeNull();
  });
});

describe('quitting with jobs running', () => {
  it('distinguishes commands from resumable file jobs for both quit choices', async () => {
    await useQuitting().start();
    await backend.askToQuit(2, 1);
    await expect.poll(() => dialog()?.textContent).toContain('partial changes');
    expect(dialog()?.textContent).toContain('resume 2 file jobs');
    buttonNamed('Keep running', dialog() ?? document)?.click();
    await expect.poll(() => backend.callsOf('app_keep_running')).toHaveLength(1);
    await backend.askToQuit(0, 2);
    await expect.poll(() => dialog()?.textContent).toContain('Stop 2 commands');
    expect(dialog()?.textContent).not.toContain('file jobs');
    buttonNamed('Stop and quit', dialog() ?? document)?.click();
    await expect.poll(() => backend.callsOf('app_quit')).toHaveLength(1);
  });

  it('quits once Quit is chosen', async () => {
    await useQuitting().start();
    await backend.askToQuit(2);
    await expect.poll(() => dialog()?.textContent ?? '').toContain(
      '2 jobs haven’t finished. You can resume them the next time you open Phyle.',
    );
    buttonNamed('Quit', dialog() ?? document)?.click();
    await expect.poll(() => backend.callsOf('app_quit')).toHaveLength(1);
    expect(backend.callsOf('app_keep_running')).toHaveLength(0);
  });

  it('stays open with Keep running', async () => {
    await useQuitting().start();
    await backend.askToQuit(1);
    await expect.poll(() => dialog()?.textContent ?? '').toContain('1 job hasn’t finished');
    buttonNamed('Keep running', dialog() ?? document)?.click();
    await expect.poll(() => backend.callsOf('app_keep_running')).toHaveLength(1);
    expect(backend.callsOf('app_quit')).toHaveLength(0);
    expect(dialog()).toBeNull();
  });
});

describe('the log', () => {
  const entry = (id: string, status = 'completed'): JournalEntry_Serialize => ({
    id, kind: 'job', operation: 'copy', label: id, detail: '', path: null,
    status, progress: null, error: null, createdAt: 1_000, updatedAt: 2_000,
    finishedAt: status === 'running' ? null : 2_000,
  });
  const clear = () => buttonNamed('Clear Log');
  const log = () => document.querySelector('[aria-label=Log]')?.textContent ?? '';

  function openLog() {
    useLayout().previewTab = 'log';
    const stop = mount(PreviewPanel, {}, document.body);
    const previous = unmount;
    unmount = () => {
      stop();
      previous();
    };
  }

  it('keeps completed output open, reopens it by journal ID and discards it on successful clear', async () => {
    const run = { id: 'run-1', name: 'Status', stopping: false, failed: false, result: null, journalId: null };
    const list = vi.spyOn(commands, 'toolRuns').mockResolvedValue([run]);
    const read = vi.spyOn(commands, 'toolOutput').mockResolvedValue({ status: 'ok', data: {
      text: 'session text', storageFailed: true, dropped: 100, total: 112, start: 100, end: 112,
    } });
    const tools = useToolRuns();
    const output = () => document.querySelector('[aria-label="Command output"]')?.textContent;
    const dismiss = () => document.querySelector<HTMLButtonElement>('[aria-label="Close output"]')?.click();
    openLog();
    try {
      await tools.launched(run.id);
      await expect.poll(output).toContain('session text');
      expect(output()).toContain('Earlier output was discarded');
      expect(output()).toContain('Temporary storage failed');
      dismiss();
      await expect.poll(() => buttonNamed('View output')).not.toBeNull();
      expect(backend.callsOf('tool_stop')).toHaveLength(0);
      buttonNamed('View output')?.click();
      await expect.poll(output).toContain('Running');
      buttonNamed('Stop')?.click();
      await expect.poll(() => backend.callsOf('tool_stop')).toEqual([{ id: run.id }]);
      backend.journal = [{ ...entry('summary'), operation: 'custom-tool', label: 'Status', kind: 'log' }];
      list.mockResolvedValue([{ ...run, result: 'Stopped', journalId: 'summary' }]);
      await tools.refresh();
      await expect.poll(output).toContain('Stopped');
      expect(useLayout().previewTab).toBe('log');
      dismiss();
      await expect.poll(() => buttonNamed('View output')).not.toBeNull();
      buttonNamed('View output')?.click();
      await expect.poll(output).toContain('session text');
      backend.failJournalClear = true;
      clear()?.click();
      await expect.poll(() => useNotices().current?.text).toContain('busy');
      expect(output()).toContain('session text');
      backend.failJournalClear = false;
      list.mockResolvedValue([]);
      clear()?.click();
      await expect.poll(output).toBeUndefined();
      expect(useLayout().previewTab).toBe('log');
    } finally {
      list.mockRestore();
      read.mockRestore();
      tools.$dispose();
    }
  });

  it('clears earlier history immediately and leaves running and recoverable jobs in the Log', async () => {
    const interrupted = backend.jobs.interrupted(
      { kind: 'copy', items: [{ from: `${HOME}/notes.txt`, to: `${DOCS}/notes.txt` }] },
      'Resume me',
      { id: 'resume-copy', canResume: true },
    );
    await useJobs().start();
    backend.journal = [
      entry('Copy 3 items'),
      entry('Moving', 'running'),
      entry('Retry me', 'failed'),
      { ...entry(interrupted, 'interrupted'), label: 'Resume me' },
    ];
    backend.protectedJobs.add('Retry me');
    backend.protectedJobs.add(interrupted);
    openLog();
    await expect.poll(log).toContain('Copy 3 items');
    expect(clear()?.disabled).toBe(false);
    expect(clear()?.closest('[role=tablist]')).toBeNull();
    clear()?.click();
    await expect.poll(clear).toHaveProperty('disabled', true);
    expect(dialog()).toBeNull();
    expect(log()).not.toContain('Copy 3 items');
    for (const label of ['Moving', 'Retry me', 'Resume me']) {
      expect(log()).toContain(label);
    }
    expect(backend.callsOf('journal_clear')).toHaveLength(1);
    expect(backend.jobs.named('Resume me')?.canResume).toBe(true);
    useLayout().previewTab = 'work';
    await expect.poll(clear).toBeNull();
    await expect.poll(() => document.querySelector('aside[aria-label=Preview]')?.textContent).toContain('Resume me');
  });

  it('can clear history older than the 120 visible rows and refreshes after a quick action', async () => {
    backend.journal = Array.from({ length: 120 }, (_, index) => entry(`Job ${index}`, 'running'));
    backend.journal.push(entry('Older entry'));
    openLog();
    await expect.poll(() => clear()?.disabled).toBe(false);
    expect(log()).not.toContain('Older entry');
    clear()?.click();
    await expect.poll(() => backend.journal.length).toBe(120);
    expect(clear()?.disabled).toBe(true);
    useJobs().log({ operation: 'rename', label: 'Renamed notes.txt' });
    await expect.poll(log).toContain('Renamed notes.txt');
    expect(clear()?.disabled).toBe(false);
  });

  it('reports storage failure, allows another attempt and ignores old list responses', async () => {
    backend.journal = [entry('Copy 3 items')];
    backend.failJournalClear = true;
    openLog();
    await expect.poll(log).toContain('Copy 3 items');
    clear()?.click();
    await expect.poll(() => useNotices().current?.text).toContain('The journal is busy');
    expect(log()).toContain('Copy 3 items');
    expect(clear()?.disabled).toBe(false);

    backend.failJournalClear = false;
    const before = useJournal().page;
    let release!: () => void;
    const read = vi.spyOn(commands, 'journalList').mockImplementationOnce(() => new Promise((resolve) => {
      release = () => resolve({ status: 'ok', data: before });
    }));
    try {
      const pending = useJournal().refresh();
      clear()?.click();
      await expect.poll(() => useJournal().page.entries.length).toBe(0);
      release();
      await pending;
      expect(log()).not.toContain('Copy 3 items');
      expect(useJournal().page.entries).toHaveLength(0);
    } finally {
      read.mockRestore();
    }
  });
});

describe('creation in a folder', () => {
  const item = (label: string) => [...document.querySelectorAll<HTMLElement>('[role=menuitem]')]
    .find((option) => option.textContent?.trim().startsWith(label));
  const row = (path: string) => list('left')?.querySelector<HTMLElement>(`[data-path="${path}"]`);
  const rightClick = async (element: HTMLElement | null | undefined) => {
    if (!element) {
      throw new Error('Missing menu target');
    }
    await userEvent.click(element, { button: 'right' });
    await expect.poll(() => document.querySelector('[role=menu]')).not.toBeNull();
  };
  const choose = async (label: string) => {
    await expect.poll(() => item(label)).toBeDefined();
    await userEvent.click(item(label)!);
    await expect.poll(dialogField).not.toBeNull();
    await expect.poll(() => document.activeElement).toBe(dialogField());
  };

  it.each(['list', 'grid', 'columns'] as const)('creates inside a folder in %s without navigating and reveals in the original pane', async (view) => {
    const left = usePane('left');
    left.setView(view);
    await focusLeft(`${HOME}/notes.txt`);
    await rightClick(row(DOCS));
    expect(item('New folder…')?.textContent?.trim()).toBe('New folder…');
    await choose('New file…');
    expect(dialog()?.textContent).toContain('New file in docs');
    // A sibling of docs already has this name.
    await userEvent.keyboard('notes.txt{Enter}');
    await expect.poll(() => backend.has(`${DOCS}/notes.txt`)).toBe(true);
    await expect.poll(() => usePane('right').paths).toContain(`${DOCS}/notes.txt`);
    expect(left.location).toBe(HOME);
    expect(left.showsFolder(DOCS)).toBe(false);
    const reveal = () => buttonNamed('Show in Folder');
    await expect.poll(reveal).not.toBeNull();
    const currentTab = left.newTab({ path: HOME });
    await expect.poll(() => left.location).toBe(HOME);
    useWorkspace().focusPane('right');
    await userEvent.click(reveal()!);
    await expect.poll(() => left.focused?.path).toBe(`${DOCS}/notes.txt`);
    expect(left.location).toBe(DOCS);
    expect(useWorkspace().activePane).toBe('left');
    expect(left.activeTabId).toBe(currentTab);
    expect(left.tabList.map((tab) => tab.location)).toEqual([HOME, DOCS]);
    expect(reveal()).toBeNull();
  });

  it('uses the expanded descendant and keeps the tree open', async () => {
    const left = usePane('left');
    const inner = `${DOCS}/inner`;
    backend.add(inner, { kind: 'directory' });
    await left.toggleExpanded(DOCS);
    await left.toggleExpanded(inner);
    await nextTick();
    await rightClick(row(inner));
    await choose('New folder…');
    await userEvent.keyboard('sub{Enter}');
    await expect.poll(() => left.paths).toContain(`${inner}/sub`);
    expect(left.location).toBe(HOME);
    expect(backend.has(`${DOCS}/sub`)).toBe(false);
    await expect.poll(() => buttonNamed('Show in Folder')).not.toBeNull();
    await userEvent.click(buttonNamed('Show in Folder')!);
    await expect.poll(() => left.focused?.path).toBe(`${inner}/sub`);
    expect(left.location).toBe(inner);
  });

  it('refreshes a visible later column without moving the first column', async () => {
    const left = usePane('left');
    const inner = `${DOCS}/inner`;
    backend.add(inner, { kind: 'directory' });
    left.setView('columns');
    left.focusPath(DOCS);
    const child = () => document.querySelector<HTMLElement>(`[data-column-pane=left] [data-path="${inner}"]`);
    await expect.poll(child).not.toBeNull();
    await userEvent.click(child()!);
    await expect.poll(() => document.querySelector(`[data-column-folder="${inner}"]`)).not.toBeNull();
    await rightClick(child());
    await choose('New file…');
    await userEvent.keyboard('fresh{Enter}');
    await expect.poll(() => document.querySelector(`[data-column-folder="${inner}"] [data-path="${inner}/fresh"]`)).not.toBeNull();
    expect(left.location).toBe(HOME);
    expect(left.focused?.path).toBe(DOCS);
  });

  it('hides both commands on a file and a mixed selection', async () => {
    await rightClick(row(`${HOME}/notes.txt`));
    expect(item('New file…')).toBeUndefined();
    expect(item('New folder…')).toBeUndefined();
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => document.querySelector('[role=menu]')).toBeNull();
    await focusLeft(DOCS);
    await userEvent.keyboard('{Shift>}{ArrowDown}{/Shift}');
    expect(usePane('left').selectedPaths.length).toBeGreaterThan(1);
    await rightClick(row(DOCS));
    expect(item('New file…')).toBeUndefined();
    expect(item('New folder…')).toBeUndefined();
  });

  it('suggests a free name in a closed folder, preserves a duplicate and retries in place', async () => {
    backend.add(`${DOCS}/New File`, {});
    await rightClick(row(DOCS));
    await choose('New file…');
    await expect.poll(() => dialogField()?.value).toBe('New File-1');
    await userEvent.keyboard('b.txt{Enter}');
    await expect.poll(() => dialog()?.textContent).toContain('already exists in docs');
    expect(dialogField()?.value).toBe('b.txt');
    expect(backend.items.get(`${DOCS}/b.txt`)?.size).toBe(5);
    await expect.poll(() => document.activeElement).toBe(dialogField());
    await userEvent.keyboard('free.txt{Enter}');
    await expect.poll(() => backend.has(`${DOCS}/free.txt`)).toBe(true);
    expect(backend.has(`${DOCS}/New File-1`)).toBe(false);
  });

  it('ignores a late name check after cancellation and uses names known in the other pane', async () => {
    backend.add(`${DOCS}/New File`, {});
    await usePane('right').refresh();
    let finish!: (exists: boolean) => void;
    backend.pendingProbe = new Promise((resolve) => { finish = resolve; });
    await rightClick(row(DOCS));
    await choose('New file…');
    expect(dialogField()?.value).toBe('New File-1');
    await expect.poll(() => backend.callsOf('entry_exists')).toHaveLength(1);
    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();
    await focusLeft(DOCS);
    await userEvent.keyboard('{F7}');
    await expect.poll(() => dialogField()?.value).toBe('New Folder');
    await expect.poll(() => backend.callsOf('entry_exists')).toHaveLength(2);
    finish(true);
    await nextTick();
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.has(`${HOME}/New Folder`)).toBe(true);
    expect(backend.callsOf('entry_exists')).toHaveLength(2);
    expect(backend.callsOf('file_create')).toHaveLength(0);
  });

  it('keeps Shift+F7 in the other pane and never overwrites typed input after a slow check', async () => {
    let finish!: (exists: boolean) => void;
    backend.pendingProbe = new Promise((resolve) => { finish = resolve; });
    await userEvent.keyboard('{Shift>}{F7}{/Shift}');
    await expect.poll(() => dialog()?.textContent).toContain('New folder in docs');
    await expect.poll(() => document.activeElement).toBe(dialogField());
    await userEvent.keyboard('My folder');
    finish(true);
    await nextTick();
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => backend.has(`${DOCS}/My folder`)).toBe(true);
    expect(buttonNamed('Show in Folder')).toBeNull();
  });
});
