// Folders other apps ask Phyle to show: each opens in the active pane, in a
// tab already showing it or a new one, with the cursor on the item asked for.

import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { usePane } from '@/stores/pane';
import { useShows } from '@/stores/shows';
import { useWorkspace } from '@/stores/workspace';
import { FakeBackend } from '@/testing/fakeBackend';
import '@/theme/app.css';
import PaneView from './PaneView.vue';

const HOME = '/home/test';
const FILMS = `${HOME}/films`;
const MUSIC = `${HOME}/music`;

let backend: FakeBackend;
let unmount: () => void;

beforeEach(async () => {
  backend = new FakeBackend({
    [`${FILMS}/a.mkv`]: {},
    [`${FILMS}/b.mkv`]: {},
    [`${FILMS}/c.mkv`]: {},
    [`${MUSIC}/song.flac`]: {},
    [`${HOME}/notes.txt`]: {},
  });
  backend.install();

  const pinia = createPinia();
  setActivePinia(pinia);
  const host = document.createElement('div');
  host.style.cssText = 'display:flex;flex-direction:column;height:600px;width:900px';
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
  unmount();
});

describe('showing what other apps ask', () => {
  it('opens a folder asked before the window was ready in a new tab, on the item', async () => {
    backend.shows.push({ folder: FILMS, item: `${FILMS}/b.mkv` });
    const pane = usePane('left');

    await useShows().start();

    await expect.poll(() => pane.location).toBe(FILMS);
    await expect.poll(() => pane.focused?.path).toBe(`${FILMS}/b.mkv`);
    expect(pane.tabList.map((tab) => tab.location)).toEqual([HOME, FILMS]);
  });

  it('opens each folder asked while running, and a folder itself without an item', async () => {
    const pane = usePane('left');
    await useShows().start();

    await backend.askToShow([
      { folder: FILMS, item: `${FILMS}/c.mkv` },
      { folder: MUSIC, item: null },
    ]);

    await expect.poll(() => pane.tabList.map((tab) => tab.location)).toEqual([HOME, FILMS, MUSIC]);
    expect(pane.location).toBe(MUSIC);
  });

  it('goes to a tab already showing the folder rather than opening another', async () => {
    const pane = usePane('left');
    pane.newTab({ path: FILMS });
    await expect.poll(() => pane.location).toBe(FILMS);
    pane.showTab(pane.tabList[0]?.id ?? '');
    await expect.poll(() => pane.location).toBe(HOME);
    await useShows().start();

    await backend.askToShow([{ folder: FILMS, item: `${FILMS}/a.mkv` }]);

    await expect.poll(() => pane.location).toBe(FILMS);
    await expect.poll(() => pane.focused?.path).toBe(`${FILMS}/a.mkv`);
    expect(pane.tabList).toHaveLength(2);
  });
});
