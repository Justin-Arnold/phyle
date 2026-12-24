import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { dropTargetAt } from '@/interaction/drag';
import { useJobs } from '@/stores/jobs';
import { useOperations } from '@/stores/operations';
import { usePane } from '@/stores/pane';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';
import { FakeBackend, PIXEL_PNG } from '@/testing/fakeBackend';
import '@/theme/app.css';
import DialogHost from './DialogHost.vue';
import JobStrip from './JobStrip.vue';
import PaneView from './PaneView.vue';
import PreviewPanel from './preview/PreviewPanel.vue';
import QuickLook from './QuickLook.vue';

const HOME = '/home/test';

let backend: FakeBackend;
let pinia: ReturnType<typeof createPinia>;
let unmount: () => void;

const list = () => document.querySelector<HTMLElement>('[role=listbox][data-pane=left]');
const options = () => [...(list()?.querySelectorAll<HTMLElement>('[role=option]') ?? [])];
const panel = () => document.querySelector<HTMLElement>('aside[aria-label=Preview]');
const dialog = () => document.querySelector<HTMLElement>('[role=dialog]');
/** The name of the type icon the item at `path` shows in the left pane. */
const iconAt = (path: string, within: ParentNode | null = list()) =>
  within?.querySelector(`[data-path="${path}"] [data-icon]`)?.getAttribute('data-icon') ?? null;
const button = (name: string, within: ParentNode | null = document) =>
  [...(within?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((each) => each.textContent?.trim().startsWith(name)) ?? null;

/** A silent WAV recording `seconds` long, as a URL a video element can play; the test browser plays no video codecs. */
function silence(seconds: number): string {
  const rate = 8000;
  const samples = rate * seconds;
  const view = new DataView(new ArrayBuffer(44 + samples * 2));
  const text = (at: number, value: string) => [...value].forEach((char, index) => view.setUint8(at + index, char.charCodeAt(0)));
  text(0, 'RIFF');
  view.setUint32(4, 36 + samples * 2, true);
  text(8, 'WAVEfmt ');
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  text(36, 'data');
  view.setUint32(40, samples * 2, true);
  return URL.createObjectURL(new Blob([view.buffer], { type: 'audio/wav' }));
}

function mount(component: Parameters<typeof createVaporApp>[0], props: Record<string, unknown>, parent: HTMLElement) {
  const host = document.createElement('div');
  host.style.cssText = 'display:flex;flex-direction:column;min-width:0;min-height:0';
  parent.append(host);
  const app = createVaporApp(component, props);
  app.use(pinia);
  app.mount(host);
  return () => {
    app.unmount();
    host.remove();
  };
}

beforeEach(async () => {
  const files: Record<string, { kind?: 'directory' | 'file'; size?: number; content?: string }> = {
    [`${HOME}/docs`]: { kind: 'directory' },
    [`${HOME}/docs/inner`]: { kind: 'directory' },
    [`${HOME}/docs/inner/deep.txt`]: { content: 'deep\n' },
    [`${HOME}/docs/a.txt`]: { content: 'a\n' },
    [`${HOME}/notes.md`]: { content: '# Title\n\nSome `code` here.\nThird line\n' },
    [`${HOME}/photo.png`]: { size: 2048 },
  };
  for (let index = 1; index <= 12; index += 1) {
    files[`${HOME}/file-${String(index).padStart(2, '0')}.bin`] = { size: index * 1000 };
  }
  backend = new FakeBackend(files);
  backend.install();

  pinia = createPinia();
  setActivePinia(pinia);
  const root = document.createElement('div');
  root.style.cssText = 'display:flex;height:700px;width:1200px';
  document.body.append(root);
  const column = document.createElement('div');
  column.style.cssText = 'display:flex;flex-direction:column;flex:1;min-width:0';
  root.append(column);
  const side = document.createElement('div');
  side.style.cssText = 'display:flex;flex-direction:column;width:360px';
  root.append(side);
  const unmounts = [
    mount(PaneView, { paneId: 'left' }, column),
    mount(JobStrip, {}, column),
    mount(PreviewPanel, {}, side),
    mount(DialogHost, {}, document.body),
    mount(QuickLook, {}, document.body),
  ];
  unmount = () => {
    unmounts.forEach((each) => each());
    root.remove();
  };
  await usePane('left').open(HOME);
  await nextTick();
  useWorkspace().focusPane('left');
});

afterEach(() => {
  unmount();
  backend.uninstall();
});

describe('folders opened in place', () => {
  const DOCS = `${HOME}/docs`;
  const rowOf = (path: string) => list()?.querySelector<HTMLElement>(`[role=option][data-path="${path}"]`) ?? null;
  const chevronOf = (path: string) => rowOf(path)?.querySelector<HTMLElement>('[data-disclosure]') ?? null;
  const shownPaths = () => options().map((row) => row.dataset.path);
  const levelOf = (path: string) => rowOf(path)?.dataset.level;
  const leftOf = (element: Element | null | undefined) => Math.round(element?.getBoundingClientRect().left ?? Number.NaN);
  const focusedPath = () => usePane('left').focused?.path;

  it('opens a folder a level in below it from its chevron, leaving the selection alone', async () => {
    await expect.poll(() => chevronOf(DOCS)).not.toBeNull();
    expect(chevronOf(`${HOME}/file-01.bin`)).toBeNull();
    usePane('left').focusPath(`${HOME}/file-01.bin`);
    await userEvent.click(chevronOf(DOCS) as HTMLElement);
    await expect.poll(() => shownPaths().slice(0, 3)).toEqual([DOCS, `${DOCS}/inner`, `${DOCS}/a.txt`]);
    expect([levelOf(DOCS), levelOf(`${DOCS}/inner`), levelOf(`${DOCS}/a.txt`)]).toEqual(['0', '1', '1']);
    expect(rowOf(DOCS)?.getAttribute('aria-expanded')).toBe('true');
    expect(focusedPath()).toBe(`${HOME}/file-01.bin`);

    await userEvent.click(chevronOf(DOCS) as HTMLElement);
    await expect.poll(() => rowOf(`${DOCS}/a.txt`)).toBeNull();
    expect(rowOf(DOCS)?.getAttribute('aria-expanded')).toBe('false');
    expect(focusedPath()).toBe(`${HOME}/file-01.bin`);
  });

  it('lines the icons up, each level’s chevron under the icon above', async () => {
    await usePane('left').setExpanded(DOCS, true);
    await usePane('left').setExpanded(`${DOCS}/inner`, true);
    await expect.poll(() => rowOf(`${DOCS}/inner/deep.txt`)).not.toBeNull();
    const icon = (path: string) => rowOf(path)?.querySelector('[data-icon]');
    expect(leftOf(icon(`${HOME}/file-01.bin`))).toBe(leftOf(icon(DOCS)));
    expect(leftOf(list()?.querySelector('[data-icon=folder-up]'))).toBe(leftOf(icon(DOCS)));
    expect(leftOf(chevronOf(`${DOCS}/inner`))).toBe(leftOf(icon(DOCS)));
    expect(leftOf(icon(`${DOCS}/a.txt`))).toBe(leftOf(icon(`${DOCS}/inner`)));
    // A file keeps the chevron's column empty, so its icon lines up with the folders' beside it.
    expect(leftOf(icon(`${DOCS}/inner/deep.txt`)) - leftOf(icon(`${DOCS}/inner`))).toBe(24);
  });

  it('opens, steps in, closes and climbs with → and ←', async () => {
    usePane('left').focusPath(DOCS);
    list()?.focus();
    await userEvent.keyboard('{ArrowRight}');
    await expect.poll(() => rowOf(`${DOCS}/inner`)).not.toBeNull();
    expect(focusedPath()).toBe(DOCS);
    await userEvent.keyboard('{ArrowRight}');
    expect(focusedPath()).toBe(`${DOCS}/inner`);
    await userEvent.keyboard('{ArrowRight}');
    await expect.poll(() => rowOf(`${DOCS}/inner/deep.txt`)).not.toBeNull();
    await userEvent.keyboard('{ArrowLeft}');
    await expect.poll(() => rowOf(`${DOCS}/inner/deep.txt`)).toBeNull();
    expect(focusedPath()).toBe(`${DOCS}/inner`);
    await userEvent.keyboard('{ArrowLeft}');
    expect(focusedPath()).toBe(DOCS);
    await userEvent.keyboard('{ArrowLeft}');
    await expect.poll(() => rowOf(`${DOCS}/inner`)).toBeNull();
  });

  it('moves the cursor to a folder closed with the cursor inside it', async () => {
    await usePane('left').setExpanded(DOCS, true);
    usePane('left').focusPath(`${DOCS}/a.txt`);
    await nextTick();
    await userEvent.click(chevronOf(DOCS) as HTMLElement);
    await expect.poll(focusedPath).toBe(DOCS);
  });

  it('shows changes inside an open folder when it’s refreshed', async () => {
    await usePane('left').setExpanded(DOCS, true);
    backend.add(`${DOCS}/b.txt`, { content: 'b\n' });
    await useOperations().refreshShowing([DOCS]);
    await expect.poll(() => levelOf(`${DOCS}/b.txt`)).toBe('1');
  });

  it('drops onto a file inside an open folder into that folder', async () => {
    await usePane('left').setExpanded(DOCS, true);
    await expect.poll(() => rowOf(`${DOCS}/a.txt`)).not.toBeNull();
    const box = (rowOf(`${DOCS}/a.txt`) as HTMLElement).getBoundingClientRect();
    const target = dropTargetAt(box.left + 60, box.top + box.height / 2, [`${HOME}/file-01.bin`], () => HOME);
    expect(target?.folder).toBe(DOCS);
  });

  it('shows open folders’ items only in list view, and starts closed in a new folder', async () => {
    const pane = usePane('left');
    await pane.setExpanded(DOCS, true);
    await expect.poll(() => rowOf(`${DOCS}/a.txt`)).not.toBeNull();
    pane.setView('grid');
    await expect.poll(() => list()?.querySelector(`[data-path="${DOCS}/a.txt"]`)).toBeNull();
    pane.setView('list');
    await expect.poll(() => rowOf(`${DOCS}/a.txt`)).not.toBeNull();

    await pane.open(DOCS);
    await pane.goBack();
    await expect.poll(() => rowOf(DOCS)).not.toBeNull();
    expect(rowOf(`${DOCS}/a.txt`)).toBeNull();
  });
});

describe('grid view', () => {
  it('shows cards, with pictures of images, and moves by a card or a row of cards', async () => {
    await userEvent.keyboard('{Control>}{F1}{/Control}');
    expect(usePane('left').view).toBe('grid');
    await expect.poll(() => list()?.querySelector(`img[src="${PIXEL_PNG}"]`)).not.toBeNull();
    // Cards without a picture show their type's icon.
    expect(iconAt(`${HOME}/docs`)).toBe('folder');
    expect(iconAt(`${HOME}/notes.md`)).toBe('file-text');
    expect(iconAt(`${HOME}/photo.png`)).toBeNull();
    const first = options()[0]?.getBoundingClientRect();
    const perRow = options().filter((card) => Math.abs(card.getBoundingClientRect().top - (first?.top ?? 0)) < 2).length;
    expect(perRow).toBeGreaterThan(1);

    const pane = usePane('left');
    await userEvent.keyboard('{ArrowRight}');
    expect(pane.selection.cursor).toBe(1);
    await userEvent.keyboard('{ArrowDown}');
    expect(pane.selection.cursor).toBe(1 + perRow);

    await userEvent.keyboard('{Control>}{F2}{/Control}');
    expect(pane.view).toBe('list');
  });
});

describe('list view', () => {
  it('marks each row with its type’s icon', async () => {
    await expect.poll(() => iconAt(`${HOME}/docs`)).toBe('folder');
    expect(list()?.querySelector(`[data-path="${HOME}/docs"] [data-icon]`)?.classList).toContain('text-info');
    expect(iconAt(`${HOME}/file-01.bin`)).toBe('file');
    // The list draws only the rows in view, so the rest are checked in a shorter folder.
    await usePane('left').open(`${HOME}/docs`);
    await expect.poll(() => iconAt(`${HOME}/docs/inner`)).toBe('folder');
    expect(iconAt(`${HOME}/docs/a.txt`)).toBe('file-text');
    expect(list()?.querySelector(`[data-path="${HOME}/docs/a.txt"] [data-icon]`)?.classList).toContain('text-fg-muted');
  });

  it('stripes every other row only while the setting is on, fainter than a selected row', async () => {
    const rowAt = (index: number) => list()?.querySelector<HTMLElement>(`[role=option][data-index="${index}"]`);
    await expect.poll(() => rowAt(2)).not.toBeNull();
    expect(options().some((row) => row.classList.contains('bg-stripe'))).toBe(false);

    useSettings().update({ alternateRows: true });
    await expect.poll(() => rowAt(3)?.classList.contains('bg-stripe')).toBe(true);
    expect(rowAt(2)?.classList.contains('bg-stripe')).toBe(false);
    const stripe = getComputedStyle(rowAt(3) as HTMLElement).backgroundColor;
    expect(stripe).not.toBe('rgba(0, 0, 0, 0)');
    // The row the cursor is on is selected, and looks it.
    expect(rowAt(0)?.getAttribute('aria-selected')).toBe('true');
    expect(getComputedStyle(rowAt(0) as HTMLElement).backgroundColor).not.toBe(stripe);
  });

  it('sorts from the header, and the header’s handles resize the columns', async () => {
    const pane = usePane('left');
    button('Size')?.click();
    expect(pane.sortKey).toBe('size');
    await expect.poll(() => button('▲ Size')).not.toBeNull();

    const handle = document.querySelector<HTMLElement>('[role=separator][aria-label="Size column width"]');
    const before = useSettings().settings.columnWidths.left.size;
    handle?.focus();
    await userEvent.keyboard('{ArrowLeft}');
    expect(useSettings().settings.columnWidths.left.size).toBe(before + 12);
    await userEvent.keyboard('{Home}');
    expect(useSettings().settings.columnWidths.left.size).toBe(72);
    await userEvent.keyboard('{End}');
    expect(useSettings().settings.columnWidths.left.size).toBe(180);
    expect(useSettings().settings.columnWidths.right.size).toBe(88);
    await userEvent.keyboard('{Enter}');
    expect(useSettings().settings.columnWidths.left.size).toBe(88);
  });

  it('opens the parent folder from the ".." row', async () => {
    await usePane('left').open(`${HOME}/docs`);
    await nextTick();
    const parentRow = list()?.querySelector<HTMLElement>(`[data-path="${HOME}"]`);
    expect(iconAt(HOME)).toBe('folder-up');
    parentRow?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    await expect.poll(() => usePane('left').location).toBe(HOME);
  });
});

describe('column view', () => {
  it('opens a column for the focused folder, and another for a folder picked in it', async () => {
    const pane = usePane('left');
    pane.setView('columns');
    pane.focusPath(`${HOME}/docs`);
    const columns = () => [...document.querySelectorAll<HTMLElement>('[data-child-columns] [role=listbox]')];
    await expect.poll(() => columns().length).toBe(1);
    const inner = columns()[0]?.querySelector<HTMLElement>(`[data-path="${HOME}/docs/inner"]`);
    inner?.click();
    await expect.poll(() => columns().length).toBe(2);
    expect(columns()[1]?.textContent).toContain('deep.txt');
    expect(iconAt(`${HOME}/docs/inner/deep.txt`, columns()[1] ?? null)).toBe('file-text');

    inner?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    await expect.poll(() => pane.location).toBe(`${HOME}/docs/inner`);
  });

  it('scrolls to each column it opens, but not when the columns list again', async () => {
    const deep = `${HOME}/a/b/c/d`;
    backend.add(`${deep}/end.txt`);
    const pane = usePane('left');
    await pane.refresh();
    pane.setView('columns');
    pane.focusPath(`${HOME}/a`);
    const strip = () => document.querySelector<HTMLElement>('[data-child-columns]');
    const columns = () => [...(strip()?.querySelectorAll<HTMLElement>('[role=listbox]') ?? [])];
    // How far the last column's right edge is past the strip's. Zero or less is in view.
    const lastPast = () => (columns().at(-1)?.getBoundingClientRect().right ?? Infinity) - (strip()?.getBoundingClientRect().right ?? 0);
    for (const [index, folder] of [`${HOME}/a/b`, `${HOME}/a/b/c`, deep].entries()) {
      await expect.poll(() => columns()[index]?.querySelector<HTMLElement>(`[data-path="${folder}"]`)).not.toBeNull();
      columns()[index]?.querySelector<HTMLElement>(`[data-path="${folder}"]`)?.click();
      await expect.poll(() => columns().length).toBe(index + 2);
      await expect.poll(lastPast).toBeLessThanOrEqual(0.5);
    }
    expect(strip()?.scrollLeft).toBeGreaterThan(0);

    // A new file in the last column lists it again, and the strip stays where it was put.
    (strip() as HTMLElement).scrollLeft = 0;
    backend.add(`${deep}/new.txt`);
    await pane.refresh();
    await expect.poll(() => columns().at(-1)?.textContent ?? '').toContain('new.txt');
    expect(strip()?.scrollLeft).toBe(0);
  });
});

describe('the preview panel', () => {
  it('keeps the progress bar and controls in view in the narrow Work tab', async () => {
    backend.jobs.hold = true;
    const deletion = useJobs().run({
      request: { kind: 'delete', paths: [`${HOME}/notes.md`], disposal: 'permanent' },
      label: 'Deleting 1 item',
      detail: HOME,
    });
    await page.getByRole('tab', { name: /^Work/ }).click();
    const work = page.getByRole('tabpanel', { name: /^Work/ });
    const cancel = work.getByRole('button', { name: 'Cancel' });
    const bar = work.getByRole('progressbar');
    await expect.element(bar).toBeVisible();
    const tab = work.element();
    expect(tab.scrollWidth).toBe(tab.clientWidth);
    const controlsBottom = cancel.element().getBoundingClientRect().bottom;
    expect(bar.element().getBoundingClientRect().top).toBeGreaterThanOrEqual(controlsBottom);

    await work.getByRole('button', { name: 'Pause' }).click();
    await expect.element(work.getByRole('button', { name: 'Resume' })).toBeVisible();
    expect(tab.scrollWidth).toBe(tab.clientWidth);
    await cancel.click();
    expect((await deletion).status).toBe('cancelled');
  });

  it('fits a failed copy in Work even with a long file name', async () => {
    const name = 'x'.repeat(100) + '.txt';
    await useJobs().run({
      request: { kind: 'copy', items: [{ from: `${HOME}/${name}`, to: `${HOME}/docs/${name}` }] },
      label: `Copying “${name}”`,
    });
    await page.getByRole('tab', { name: /^Work/ }).click();
    const work = page.getByRole('tabpanel', { name: /^Work/ }).element();
    const failures = page.getByRole('list', { name: /^Items that failed/ }).element();
    expect(work.scrollWidth).toBe(work.clientWidth);
    expect(failures.scrollWidth).toBe(failures.clientWidth);
  });

  it('shows a text file highlighted, with its details and its checksum', async () => {
    usePane('left').focusPath(`${HOME}/notes.md`);
    await expect.poll(() => panel()?.querySelector('[data-code] .hljs-section')).not.toBeNull();
    expect(panel()?.textContent).toContain('MD text');
    await expect.poll(() => panel()?.textContent ?? '').toContain('Lines4');

    button('Compute', panel())?.click();
    await expect.poll(() => panel()?.textContent ?? '').toContain(`sha256-of-${backend.items.get(`${HOME}/notes.md`)?.size}`);
    const verify = panel()?.querySelector<HTMLInputElement>('input[aria-label^="A SHA-256"]');
    verify?.focus();
    await userEvent.keyboard(`sha256-of-${backend.items.get(`${HOME}/notes.md`)?.size}`);
    await expect.poll(() => panel()?.textContent ?? '').toContain('Matches the pasted hash.');
  });

  it('reads a remote text file again once it’s edited, and says when it’s empty', async () => {
    const path = 'remote://box/home/notes.txt';
    const shown = () => panel()?.querySelector('pre')?.textContent ?? null;
    backend.add(path, { content: 'first draft\n' });
    const pane = usePane('left');
    await pane.open('remote://box/home');
    pane.focusPath(path);
    await expect.poll(shown).toBe('first draft\n');
    // Saved from an editor: the listing comes back with a new time.
    backend.add(path, { content: 'second go\n' });
    await pane.refresh();
    await expect.poll(shown).toBe('second go\n');
    backend.add(path, { content: '' });
    await pane.refresh();
    await expect.poll(() => panel()?.querySelector('[data-empty-file]')?.textContent?.trim()).toBe('Empty file');
    expect(panel()?.querySelector('pre')).toBeNull();
  });

  it('measures a folder as a job', async () => {
    usePane('left').focusPath(`${HOME}/docs`);
    await expect.poll(() => button('Measure size', panel())).not.toBeNull();
    expect(panel()?.textContent).toContain('Holds2 items');
    // With nothing to preview, the panel shows the folder's icon.
    expect(panel()?.querySelector('[data-icon]')?.getAttribute('data-icon')).toBe('folder');
    button('Measure size', panel())?.click();
    await expect.poll(() => panel()?.textContent ?? '').toContain('2 files, 2 folders');
    expect(backend.started('measure')).toEqual([{ kind: 'measure', paths: [`${HOME}/docs`] }]);
  });

  it('sums up several items', async () => {
    const pane = usePane('left');
    pane.focusPath(`${HOME}/file-01.bin`);
    await nextTick();
    list()?.focus();
    await userEvent.keyboard('{Insert}{Insert}{Insert}');
    await expect.poll(() => panel()?.textContent ?? '').toContain('3 items selected');
    expect(panel()?.textContent).toContain('The files take 6.0 KB.');
  });
});

describe('Quick Look', () => {
  it('opens on Space, steps with the arrows, and closes on Space', async () => {
    const pane = usePane('left');
    pane.focusPath(`${HOME}/file-01.bin`);
    await nextTick();
    list()?.focus();
    await userEvent.keyboard(' ');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('file-01.bin');
    await userEvent.keyboard('{ArrowRight}');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('file-02.bin');
    expect(pane.focused?.name).toBe('file-02.bin');
    await userEvent.keyboard(' ');
    await expect.poll(dialog).toBeNull();
    await expect.poll(() => document.activeElement).toBe(list());
  });

  const clip = `${HOME}/clip.mp4`;
  const small = () => panel()?.querySelector('video') ?? null;
  const large = () => dialog()?.querySelector('video') ?? null;

  /** Shows a six-second clip in the preview panel, and gives its video once it can play. */
  async function showClip(): Promise<HTMLVideoElement> {
    backend.add(clip, { size: 64_000 });
    backend.mediaUrls.set(clip, silence(6));
    const pane = usePane('left');
    await pane.refresh();
    pane.focusPath(clip);
    await expect.poll(() => small()?.readyState ?? 0).toBeGreaterThan(0);
    return small() as HTMLVideoElement;
  }

  it('opens on Space after the panel’s video is played, carries on from there, then hands back where it got to', async () => {
    const video = await showClip();
    // A click on the big play button in the middle starts it. The button goes as it starts, and
    // takes the focus with it, so nothing has focus when Space is pressed.
    await userEvent.click(video);
    await expect.poll(() => video.paused).toBe(false);
    await expect.poll(() => video.currentTime).toBeGreaterThan(0.5);

    const play = vi.spyOn(HTMLMediaElement.prototype, 'play');
    await userEvent.keyboard(' ');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('clip.mp4');
    // The panel's video stops, and Quick Look's takes up from its time and plays.
    expect(video.paused).toBe(true);
    const handed = video.currentTime;
    expect(handed).toBeGreaterThan(0.5);
    await expect.poll(() => large()?.currentTime ?? 0).toBeGreaterThanOrEqual(handed);
    await expect.poll(() => play.mock.contexts.includes(large())).toBe(true);
    play.mockRestore();

    // Closing hands back where Quick Look got to, and the panel's video waits there. The seek is
    // asked again until it holds: in the test browser, one made just as playback starts can be lost.
    await expect
      .poll(() => {
        const shown = large();
        if (shown && Math.abs(shown.currentTime - 4.5) > 0.5) {
          shown.currentTime = 4.5;
        }
        return shown?.currentTime ?? 0;
      })
      .toBeCloseTo(4.5, 0);
    await userEvent.keyboard(' ');
    await expect.poll(dialog).toBeNull();
    await expect.poll(() => video.currentTime).toBeCloseTo(4.5, 0);
    expect(video.paused).toBe(true);
  });

  it('plays a video as it opens, unless the panel handed it over paused', async () => {
    const video = await showClip();
    list()?.focus();
    await userEvent.keyboard(' ');
    await expect.poll(() => large()?.paused).toBe(false);
    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();

    // Played in the panel and paused there, it opens paused where it was.
    await userEvent.click(video);
    await expect.poll(() => video.currentTime).toBeGreaterThan(0.3);
    video.pause();
    const time = video.currentTime;
    list()?.focus();
    await userEvent.keyboard(' ');
    await expect.poll(() => large()?.readyState ?? 0).toBeGreaterThan(0);
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(large()?.paused).toBe(true);
    expect(large()?.currentTime).toBeCloseTo(time, 1);
  });

  it('opens on Space while the panel’s video has the focus, but not once something else was pressed', async () => {
    const video = await showClip();
    // The control bar's buttons leave the focus on the video.
    video.focus();
    await userEvent.keyboard(' ');
    await expect.poll(() => dialog()?.textContent ?? '').toContain('clip.mp4');
    await userEvent.keyboard('{Escape}');
    await expect.poll(dialog).toBeNull();

    // Played, then a press on the panel's text: Space is no longer the video's.
    await userEvent.click(video);
    await expect.poll(() => video.paused).toBe(false);
    const name = [...(panel()?.querySelectorAll('p') ?? [])].find((each) => each.textContent?.includes('clip.mp4'));
    await userEvent.click(name as HTMLElement);
    (document.activeElement as HTMLElement | null)?.blur();
    await userEvent.keyboard(' ');
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(dialog()).toBeNull();
    video.pause();
  });
});
