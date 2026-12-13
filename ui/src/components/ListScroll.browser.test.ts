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
const MOVIES = `${HOME}/movies`;
const TV = `${HOME}/tv`;

let backend: FakeBackend;
let unmount: () => void;

const list = () => document.querySelector<HTMLElement>('[role=listbox][data-pane=left]') as HTMLElement;
const options = () => [...list().querySelectorAll<HTMLElement>('[role=option]')];
const rowOf = (path: string) => list().querySelector<HTMLElement>(`[role=option][data-path="${path}"]`);
const focusedPath = () => usePane('left').focused?.path;

/** The paths of the rows on screen in the list, top to bottom. */
function pathsInView(): string[] {
  const view = list().getBoundingClientRect();
  return options()
    .filter((row) => {
      const box = row.getBoundingClientRect();
      return box.bottom > view.top && box.top < view.bottom;
    })
    .map((row) => row.dataset.path ?? '');
}

/** Waits for the list to settle after a change, scroll events included. */
async function settle(): Promise<void> {
  for (let frame = 0; frame < 3; frame += 1) {
    await new Promise((done) => requestAnimationFrame(done));
  }
}

beforeEach(async () => {
  const files: Record<string, { kind?: 'directory' | 'file'; size?: number }> = {
    [MOVIES]: { kind: 'directory' },
    [`${HOME}/music`]: { kind: 'directory' },
    [TV]: { kind: 'directory' },
  };
  for (let index = 1; index <= 100; index += 1) {
    files[`${MOVIES}/film-${String(index).padStart(3, '0')}.mkv`] = { size: index * 1000 };
  }
  backend = new FakeBackend(files);
  backend.install();
  const pinia = createPinia();
  setActivePinia(pinia);
  const host = document.createElement('div');
  host.style.cssText = 'display:flex;flex-direction:column;height:700px;width:900px';
  document.body.append(host);
  const app = createVaporApp(PaneView, { paneId: 'left' });
  app.use(pinia);
  app.mount(host);
  // The list scrolls only when the pane can't grow past the host, as in the window.
  (host.firstElementChild as HTMLElement).style.minHeight = '0';
  unmount = () => {
    app.unmount();
    host.remove();
  };
  await usePane('left').open(HOME);
  await nextTick();
  useWorkspace().focusPane('left');
  await expect.poll(() => rowOf(TV)).not.toBeNull();
  usePane('left').focusPath(TV);
  await settle();
});

afterEach(() => {
  unmount();
  backend.uninstall();
});

describe('the list keeps its rows in view', () => {
  it('stays where it is when a folder opens above the cursor', async () => {
    await userEvent.click(rowOf(MOVIES)?.querySelector('[data-disclosure]') as HTMLElement);
    await expect.poll(() => usePane('left').visible.length).toBe(103);
    await settle();

    expect(list().scrollTop).toBe(0);
    expect(pathsInView().slice(0, 3)).toEqual([MOVIES, `${MOVIES}/film-001.mkv`, `${MOVIES}/film-002.mkv`]);
    expect(pathsInView().length).toBeGreaterThan(15);
    expect(focusedPath()).toBe(TV);
  });

  it('scrolls to the cursor when the keyboard moves it, with the rows drawn where it scrolled', async () => {
    await usePane('left').setExpanded(MOVIES, true);
    await settle();
    list().focus();
    await userEvent.keyboard('{Home}');
    await userEvent.keyboard('{End}');
    await settle();

    expect(focusedPath()).toBe(TV);
    expect(list().scrollTop).toBeGreaterThan(0);
    expect(pathsInView().at(-1)).toBe(TV);
    expect(pathsInView().length).toBeGreaterThan(15);
  });

  it('scrolls to the cursor when the order changes', async () => {
    await usePane('left').setExpanded(MOVIES, true);
    await settle();
    list().focus();
    await userEvent.keyboard('{Home}');
    await userEvent.keyboard('{End}');
    await settle();
    expect(list().scrollTop).toBeGreaterThan(0);

    // Name, descending, puts tv first.
    usePane('left').setSort('name');
    await settle();

    expect(focusedPath()).toBe(TV);
    expect(pathsInView()[0]).toBe(TV);
    expect(pathsInView().length).toBeGreaterThan(15);
  });
});
