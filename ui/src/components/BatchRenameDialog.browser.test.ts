import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp } from 'vue';
import { TEMPORARY_PREFIX } from '@/model/batchRename';
import type { Entry } from '@/model/entry';
import { nameOf } from '@/model/paths';
import { useBatchRename } from '@/stores/batchRename';
import { useJobs } from '@/stores/jobs';
import { useNotices } from '@/stores/notices';
import '@/theme/app.css';
import BatchRenameDialog from './BatchRenameDialog.vue';
import { answerListing } from '@/testing/listing';

const FOLDER = '/home/test/photos';

/**
 * One folder behind the IPC mock. Its renames refuse a taken name, where the
 * real backend would replace a file there, so a rename onto a name in use
 * shows up as a failure.
 */
class FakeFolder {
  readonly names: Set<string>;
  readonly renames: { from: string; to: string }[] = [];
  readonly calls: { cmd: string; args: Record<string, unknown> }[] = [];
  /** Makes a rename fail when it returns true. */
  failWhen: ((from: string, to: string) => boolean) | null = null;
  /** Holds each rename until it settles. */
  gate: Promise<void> | null = null;

  constructor(names: readonly string[]) {
    this.names = new Set(names);
  }

  callsOf(cmd: string): Record<string, unknown>[] {
    return this.calls.filter((call) => call.cmd === cmd).map((call) => call.args);
  }

  sortedNames(): string[] {
    return [...this.names].sort();
  }

  install(): void {
    mockIPC((cmd, payload) => this.handle(cmd, (payload ?? {}) as Record<string, unknown>), { shouldMockEvents: true });
  }

  private handle(cmd: string, args: Record<string, unknown>): unknown {
    this.calls.push({ cmd, args });
    switch (cmd) {
      case 'entry_rename':
        return this.gate ? this.gate.then(() => this.rename(args)) : this.rename(args);
      case 'folder_list':
        return answerListing(args, [...this.names].map((name) => entryOf(name)));
      case 'tags_list':
        return {};
      case 'journal_put':
        return args.entry;
      default:
        return null;
    }
  }

  private rename(args: Record<string, unknown>): null {
    const from = args.from as string;
    const to = args.to as string;
    if (this.failWhen?.(from, to)) {
      throw { code: 'io', message: 'Unable to rename item: Input/output error (os error 5)', path: from };
    }
    if (!this.names.has(nameOf(from))) {
      throw { code: 'missing', message: `No such item: ${from}`, path: from };
    }
    if (this.names.has(nameOf(to))) {
      throw { code: 'exists', message: `Already exists: ${to}`, path: to };
    }
    this.names.delete(nameOf(from));
    this.names.add(nameOf(to));
    this.renames.push({ from, to });
    return null;
  }
}

function entryOf(name: string): Entry {
  return {
    name,
    path: `${FOLDER}/${name}`,
    kind: 'file',
    size: 100,
    modifiedAt: 1_700_000_000,
    isHidden: name.startsWith('.'),
    isSymlink: false,
    isReadonly: false,
    tagColor: null,
  };
}

let folder: FakeFolder;
let unmount: () => void;

const dialog = () => document.querySelector<HTMLElement>('[role=dialog]');
const fieldNamed = (name: string) => dialog()?.querySelector<HTMLInputElement>(`input[aria-label="${name}"]`) ?? null;
const checkboxNamed = (name: string) =>
  [...(dialog()?.querySelectorAll<HTMLLabelElement>('label') ?? [])]
    .find((label) => label.textContent?.trim() === name)
    ?.querySelector<HTMLInputElement>('input[type=checkbox]') ?? null;
const buttonNamed = (name: string) =>
  [...(dialog()?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((button) => button.textContent?.trim() === name) ?? null;
/** Each preview row as “old → new”, with its problem after a bar. */
const previewRows = () =>
  [...(dialog()?.querySelectorAll<HTMLElement>('[data-preview-row]') ?? [])].map((row) => {
    const [oldName, newName] = [...row.children].map((cell) => cell.firstElementChild?.textContent?.trim() ?? cell.textContent?.trim());
    const problem = row.hasAttribute('data-problem') ? ` | ${row.querySelector('.text-xs')?.textContent?.trim()}` : '';
    return `${oldName} → ${newName}${problem}`;
  });

/** Opens batch rename on `names`, in that order, and waits for the dialog. */
async function openOn(names: readonly string[]): Promise<void> {
  useBatchRename().open(names.map(entryOf), FOLDER);
  await expect.poll(dialog).not.toBeNull();
}

/** Turns on numbering with `template` and `digits`, typed as a user would. */
async function number(template: string, digits: string): Promise<void> {
  const field = fieldNamed('Number template');
  const padding = dialog()?.querySelector<HTMLInputElement>('input[type=number][max="8"]');
  if (!field || !padding) {
    throw new Error('The number fields are missing');
  }
  await userEvent.fill(field, template);
  await userEvent.fill(padding, digits);
}

beforeEach(() => {
  folder = new FakeFolder(['a.jpg', 'b.jpg', 'c.jpg', 'notes.txt']);
  folder.install();
  const pinia = createPinia();
  setActivePinia(pinia);
  const host = document.createElement('div');
  document.body.append(host);
  const app = createVaporApp(BatchRenameDialog);
  app.use(pinia);
  app.mount(host);
  unmount = () => {
    app.unmount();
    host.remove();
  };
});

afterEach(() => {
  unmount();
  clearMocks();
});

describe('batch rename', () => {
  it('numbers three files in their order, through temporary names', async () => {
    await openOn(['c.jpg', 'a.jpg', 'b.jpg']);
    expect(document.activeElement).toBe(fieldNamed('Find'));
    expect(checkboxNamed('Number')?.checked).toBe(false);

    await number('Photo {n}', '2');
    expect(checkboxNamed('Number')?.checked).toBe(true);
    await expect.poll(previewRows).toEqual(['c.jpg → Photo 01.jpg', 'a.jpg → Photo 02.jpg', 'b.jpg → Photo 03.jpg']);
    expect(dialog()?.textContent).toContain('All 3 names change');
    expect(buttonNamed('Rename')?.disabled).toBe(false);

    // Enter in a field renames.
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => folder.sortedNames()).toEqual(['Photo 01.jpg', 'Photo 02.jpg', 'Photo 03.jpg', 'notes.txt']);
    expect(dialog()).toBeNull();

    // First each item to a temporary name, then each to its new one.
    const renames = folder.renames.map(({ from, to }) => [nameOf(from), nameOf(to)]);
    expect(renames.slice(0, 3).map(([from]) => from)).toEqual(['c.jpg', 'a.jpg', 'b.jpg']);
    const temporary = renames.slice(0, 3).map(([, to]) => to ?? '');
    expect(temporary.every((name) => name.startsWith(TEMPORARY_PREFIX))).toBe(true);
    expect(new Set(temporary).size).toBe(3);
    expect(renames.slice(3)).toEqual([
      [temporary[0], 'Photo 01.jpg'],
      [temporary[1], 'Photo 02.jpg'],
      [temporary[2], 'Photo 03.jpg'],
    ]);
    expect(folder.callsOf('entry_rename').every((args) => args.sudoPassword === null)).toBe(true);

    await expect.poll(() => useNotices().current?.text).toBe('Renamed 3 items');
    await expect.poll(() => folder.callsOf('tags_move')).toEqual([
      {
        moves: [
          { from: `${FOLDER}/c.jpg`, to: `${FOLDER}/Photo 01.jpg` },
          { from: `${FOLDER}/a.jpg`, to: `${FOLDER}/Photo 02.jpg` },
          { from: `${FOLDER}/b.jpg`, to: `${FOLDER}/Photo 03.jpg` },
        ],
      },
    ]);
    expect(useJobs().jobs.map((job) => [job.operation, job.status])).toEqual([['batch-rename', 'completed']]);
  });

  it('marks two items getting the same name, and won’t rename', async () => {
    await openOn(['a.jpg', 'b.jpg']);
    await userEvent.fill(fieldNamed('Find') as HTMLInputElement, 'a');
    await userEvent.fill(fieldNamed('Replace with') as HTMLInputElement, 'b');
    await expect.poll(previewRows).toEqual([
      'a.jpg → b.jpg | Another item gets this name too.',
      'b.jpg → b.jpg | Another item gets this name too.',
    ]);
    expect(dialog()?.textContent).toContain('2 names can’t be used');
    expect(buttonNamed('Rename')?.disabled).toBe(true);

    await userEvent.keyboard('{Enter}');
    buttonNamed('Rename')?.click();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(folder.callsOf('entry_rename')).toEqual([]);
    expect(dialog()).not.toBeNull();

    // A name taken by an item outside the batch is marked too.
    await userEvent.fill(fieldNamed('Replace with') as HTMLInputElement, 'c');
    await expect.poll(previewRows).toEqual([
      'a.jpg → c.jpg | An item that isn’t being renamed has this name.',
      'b.jpg → b.jpg',
    ]);

    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();
    expect(useBatchRename().isOpen).toBe(false);
  });

  it('shows a bad regular expression and won’t rename', async () => {
    await openOn(['a.jpg']);
    checkboxNamed('Regex')?.click();
    await userEvent.fill(fieldNamed('Find') as HTMLInputElement, '(a');
    await expect.poll(() => dialog()?.querySelector('[role=alert]')?.textContent ?? '').toContain('Invalid regular expression');
    expect(fieldNamed('Find')?.getAttribute('aria-invalid')).toBe('true');
    expect(buttonNamed('Rename')?.disabled).toBe(true);
  });

  it('changes the case, of the extension too once it’s included', async () => {
    await openOn(['IMG_1.JPG']);
    const radio = (name: string) =>
      [...(dialog()?.querySelectorAll<HTMLElement>('[role=radio]') ?? [])].find((each) => each.textContent?.trim() === name);
    radio('Title Case')?.click();
    await expect.poll(previewRows).toEqual(['IMG_1.JPG → Img_1.JPG']);
    expect(checkboxNamed('Case')?.checked).toBe(true);

    // The arrow keys move along the case styles.
    radio('Title Case')?.focus();
    await userEvent.keyboard('{ArrowLeft}');
    await expect.poll(previewRows).toEqual(['IMG_1.JPG → IMG_1.JPG']);
    await userEvent.keyboard('{ArrowLeft}');
    await expect.poll(previewRows).toEqual(['IMG_1.JPG → img_1.JPG']);

    const extension = dialog()?.querySelector<HTMLElement>('[role=switch]');
    expect(extension?.getAttribute('aria-checked')).toBe('false');
    extension?.click();
    await expect.poll(previewRows).toEqual(['IMG_1.JPG → img_1.jpg']);
    expect(extension?.getAttribute('aria-checked')).toBe('true');
  });

  it('renders only the preview rows in view', async () => {
    const names = Array.from({ length: 300 }, (_, index) => `file ${index}.txt`);
    names.forEach((name) => folder.names.add(name));
    await openOn(names);
    await userEvent.fill(fieldNamed('Prefix') as HTMLInputElement, 'old ');
    await expect.poll(() => previewRows()[0]).toBe('file 0.txt → old file 0.txt');
    expect(previewRows().length).toBeLessThan(40);

    const list = dialog()?.querySelector<HTMLElement>('ul[aria-label=Preview]')?.parentElement?.parentElement;
    list?.scrollTo({ top: list.scrollHeight });
    await expect.poll(() => previewRows().at(-1)).toBe('file 299.txt → old file 299.txt');
    expect(previewRows().length).toBeLessThan(40);
  });

  it('puts every name back when a rename in the second pass fails', async () => {
    // a.jpg's move from its temporary name to its new one fails.
    folder.failWhen = (from, to) => nameOf(from).startsWith(TEMPORARY_PREFIX) && nameOf(to) === 'Photo 2.jpg';
    await openOn(['c.jpg', 'a.jpg', 'b.jpg']);
    await number('Photo {n}', '1');
    await expect.poll(previewRows).toEqual(['c.jpg → Photo 1.jpg', 'a.jpg → Photo 2.jpg', 'b.jpg → Photo 3.jpg']);
    buttonNamed('Rename')?.click();

    await expect.poll(() => useJobs().jobs[0]?.status).toBe('failed');
    expect(folder.sortedNames()).toEqual(['a.jpg', 'b.jpg', 'c.jpg', 'notes.txt']);
    const job = useJobs().jobs[0];
    expect(job?.error).toBe(
      'Couldn’t rename “a.jpg”, so nothing was renamed: Unable to rename item: Input/output error (os error 5)',
    );
    expect(useJobs().extras.get(job?.id ?? '')?.failed).toEqual([
      { path: `${FOLDER}/a.jpg`, name: 'a.jpg', reason: 'Unable to rename item: Input/output error (os error 5)' },
    ]);

    // Four renames went ahead (three to temporary names, c.jpg on to its new
    // one), and were undone newest first.
    const renames = folder.renames.map(({ from, to }) => [nameOf(from), nameOf(to)]);
    expect(renames).toHaveLength(8);
    const temporary = renames.slice(0, 3).map(([, to]) => to);
    expect(renames.slice(4)).toEqual([
      ['Photo 1.jpg', temporary[0]],
      [temporary[2], 'b.jpg'],
      [temporary[1], 'a.jpg'],
      [temporary[0], 'c.jpg'],
    ]);
    expect(folder.callsOf('tags_move')).toEqual([]);
    expect(useNotices().current).toBeNull();
  });

  it('puts every name back when the job is cancelled', async () => {
    let release = () => {};
    folder.gate = new Promise((resolve) => {
      release = resolve;
    });
    await openOn(['a.jpg', 'b.jpg']);
    await userEvent.fill(fieldNamed('Suffix') as HTMLInputElement, '-x');
    buttonNamed('Rename')?.click();
    await expect.poll(() => folder.callsOf('entry_rename').length).toBe(1);
    const id = useJobs().jobs[0]?.id ?? '';
    void useJobs().cancel(id);
    folder.gate = null;
    release();

    await expect.poll(() => useJobs().jobs[0]?.status).toBe('cancelled');
    expect(folder.sortedNames()).toEqual(['a.jpg', 'b.jpg', 'c.jpg', 'notes.txt']);
    const renames = folder.renames.map(({ from, to }) => [nameOf(from), nameOf(to)]);
    expect(renames).toEqual([
      ['a.jpg', renames[0]?.[1]],
      [renames[0]?.[1], 'a.jpg'],
    ]);
  });
});
