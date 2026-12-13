// Folders that arrive in batches: what the pane shows while the rest comes,
// where the cursor goes, and the listings stopped on the way.

import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import { FakeBackend } from '@/testing/fakeBackend';
import '@/theme/app.css';
import PaneView from './PaneView.vue';

const HOME = '/home/test';
const BIG = `${HOME}/big`;

let backend: FakeBackend;
let pinia: ReturnType<typeof createPinia>;
let unmount: () => void;

const list = () => document.querySelector<HTMLElement>('[role=listbox][data-pane=left]');
const rowPaths = () =>
  [...(list()?.querySelectorAll<HTMLElement>('[role=option][data-path]') ?? [])].map((row) => row.dataset.path ?? '');
const footer = () => document.querySelector<HTMLElement>('section footer')?.textContent?.trim() ?? '';
const listingsOf = (path: string) => backend.callsOf('folder_list').filter((args) => args.path === path);

beforeEach(async () => {
  const files: Record<string, { kind?: 'directory' | 'file' }> = {
    [`${HOME}/a-folder`]: { kind: 'directory' },
    [`${HOME}/b-folder`]: { kind: 'directory' },
    [`${HOME}/c-folder`]: { kind: 'directory' },
    [`${HOME}/d-folder`]: { kind: 'directory' },
    [`${HOME}/notes.txt`]: {},
    [`${HOME}/zz-last`]: { kind: 'directory' },
    [`${BIG}/sub`]: { kind: 'directory' },
    [`${BIG}/sub/inside.txt`]: {},
  };
  for (let index = 0; index < 29; index += 1) {
    files[`${BIG}/file-${String(index).padStart(2, '0')}.txt`] = {};
  }
  backend = new FakeBackend(files);
  backend.install();

  pinia = createPinia();
  setActivePinia(pinia);
  const host = document.createElement('div');
  host.style.cssText = 'display:flex;flex-direction:column;height:700px;width:900px';
  document.body.append(host);
  const app = createVaporApp(PaneView, { paneId: 'left' });
  app.use(pinia);
  app.mount(host);
  unmount = () => {
    app.unmount();
    host.remove();
  };
  await usePane('left').open(HOME);
  await nextTick();
  useWorkspace().focusPane('left');
});

afterEach(() => {
  backend.release();
  unmount();
  backend.uninstall();
});

describe('a folder arriving in batches', () => {
  it('shows from its first batch, with the footer counting, until the rest has come', async () => {
    const pane = usePane('left');
    backend.listingBatch = 10;
    backend.hangingFolders.add(BIG);

    const opened = pane.open(BIG);
    await expect.poll(() => pane.location).toBe(BIG);
    await expect.poll(() => footer()).toBe('Loading… 30 items');
    expect(pane.loading).toBe(true);
    expect(pane.streaming).toBe(true);
    expect(rowPaths()).toContain(`${BIG}/sub`);

    backend.release();
    expect(await opened).toBe(true);
    await expect.poll(() => footer()).toMatch(/^30 items, /);
    expect(pane.streaming).toBe(false);
  });

  it('puts the cursor on the folder you came from when it arrives in a later batch', async () => {
    const pane = usePane('left');
    await pane.open(`${HOME}/zz-last`);
    backend.listingBatch = 2;

    await pane.goParent();
    expect(pane.location).toBe(HOME);
    expect(pane.focused?.path).toBe(`${HOME}/zz-last`);
  });

  it('keeps the cursor where you moved it while the folder was still arriving', async () => {
    const pane = usePane('left');
    await pane.open(`${HOME}/zz-last`);
    backend.listingBatch = 2;
    backend.listingDelay = 150;

    const opened = pane.goParent();
    await expect.poll(() => pane.location).toBe(HOME);
    expect(pane.focused?.path).toBe(`${HOME}/a-folder`);
    await userEvent.keyboard('{ArrowDown}');
    expect(pane.focused?.path).toBe(`${HOME}/b-folder`);

    await opened;
    expect(pane.focused?.path).toBe(`${HOME}/b-folder`);
    expect(rowPaths()).toContain(`${HOME}/zz-last`);
  });

  it('stops a listing when you leave the folder, and none of it shows in the next', async () => {
    const pane = usePane('left');
    backend.listingBatch = 10;
    backend.listingDelay = 100;

    const leaving = pane.open(BIG);
    await expect.poll(() => pane.location).toBe(BIG);
    backend.listingDelay = 0;
    expect(await pane.open(`${HOME}/a-folder`)).toBe(true);
    expect(await leaving).toBe(false);

    const [big] = listingsOf(BIG);
    expect(backend.stoppedListings.has(big?.listing as string)).toBe(true);
    await new Promise((resolve) => setTimeout(resolve, 250));
    expect(pane.location).toBe(`${HOME}/a-folder`);
    expect(pane.entries).toEqual([]);
  });

  it('stops a listing that hasn’t sent anything when you go elsewhere first', async () => {
    const pane = usePane('left');
    backend.listingDelay = 200;

    const leaving = pane.open(BIG);
    await expect.poll(() => listingsOf(BIG).length).toBe(1);
    backend.listingDelay = 0;
    await pane.open(`${HOME}/b-folder`);
    expect(await leaving).toBe(false);
    expect(backend.stoppedListings.size).toBe(1);
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(pane.location).toBe(`${HOME}/b-folder`);
  });

  it('keeps the rows shown while a reload of the folder arrives, then swaps them in at once', async () => {
    const pane = usePane('left');
    const before = rowPaths();
    pane.focusPath(`${HOME}/notes.txt`);
    backend.add(`${HOME}/new.txt`);
    backend.listingBatch = 1;
    backend.hangingFolders.add(HOME);

    const reloading = pane.refresh();
    await expect.poll(() => listingsOf(HOME).length).toBe(2);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(rowPaths()).toEqual(before);
    expect(footer()).toBe('Loading…');

    backend.release();
    await reloading;
    expect(rowPaths()).toContain(`${HOME}/new.txt`);
    expect(pane.focused?.path).toBe(`${HOME}/notes.txt`);
  });

  it('keeps what arrived of a folder that stopped answering, under its error, and lists it again on refresh', async () => {
    const pane = usePane('left');
    backend.listingBatch = 10;
    backend.failingFolders.set(BIG, { code: 'timed_out', message: 'The folder didn’t answer for 30 seconds.' });

    expect(await pane.open(BIG)).toBe(false);
    expect(pane.location).toBe(BIG);
    expect(pane.error).toBe('The folder didn’t answer for 30 seconds.');
    expect(pane.entries.length).toBe(30);
    await expect.poll(() => document.querySelector('section')?.textContent).toContain('The folder didn’t answer for 30 seconds.');

    backend.failingFolders.clear();
    await userEvent.keyboard('{Control>}r{/Control}');
    await expect.poll(() => pane.error).toBeNull();
    expect(pane.entries.length).toBe(30);
  });

  it('stops the listing of a tab that closes', async () => {
    const pane = usePane('left');
    backend.hangingFolders.add(BIG);
    const tabId = pane.newTab({ path: BIG }) ?? '';
    await expect.poll(() => listingsOf(BIG).length).toBe(1);

    expect(pane.closeTab(tabId)).toBe(true);
    const [big] = listingsOf(BIG);
    expect(backend.stoppedListings.has(big?.listing as string)).toBe(true);
  });

  it('lists the columns again once per finished listing, not on every batch', async () => {
    const pane = usePane('left');
    pane.setView('columns');
    backend.listingBatch = 5;
    backend.listingDelay = 20;

    await pane.open(BIG);
    expect(pane.focused?.path).toBe(`${BIG}/sub`);
    await expect.poll(() => document.querySelector('[data-child-columns]')?.textContent).toContain('inside.txt');
    expect(listingsOf(`${BIG}/sub`).length).toBeLessThanOrEqual(2);
  });
});
