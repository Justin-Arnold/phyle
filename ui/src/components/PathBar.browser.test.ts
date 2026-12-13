import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createVaporApp, nextTick, reactive, ref } from 'vue';
import { nameRemotesWith } from '@/model/paths';
import '@/theme/app.css';
import PathBar from './PathBar.vue';

const HOME = '/home/justin';

let host: HTMLElement;
let unmount: () => void;
let opened: string[];
let editing: boolean[];
const state = reactive({ location: '', active: true, editRequest: 0 });

const crumbs = () => [...host.querySelectorAll<HTMLButtonElement>('nav button')];
const field = () => host.querySelector<HTMLInputElement>('input');
const alert = () => host.querySelector<HTMLElement>('[role=alert]');

function trail(): HTMLElement {
  const element = host.querySelector<HTMLElement>('nav');
  if (!element) {
    throw new Error('The bar has no crumbs');
  }
  return element;
}

/** Asks the bar to edit, as Ctrl+L does, and waits for the field to take focus. */
async function requestEdit(): Promise<HTMLInputElement> {
  state.editRequest += 1;
  await expect.poll(() => document.activeElement === field() && field() !== null).toBe(true);
  return field() as HTMLInputElement;
}

beforeEach(() => {
  host = document.createElement('div');
  host.style.width = '480px';
  document.body.append(host);
  opened = [];
  editing = [];
  Object.assign(state, { location: '/home/justin/Music/Albums', active: true, editRequest: 0 });
  // A Vapor root reads its props through getters, so they follow `state`.
  const app = createVaporApp(PathBar, {
    location: () => state.location,
    home: () => HOME,
    active: () => state.active,
    editRequest: () => state.editRequest,
    onOpen: () => (path: string) => opened.push(path),
    onEditing: () => (on: boolean) => editing.push(on),
  });
  app.mount(host);
  unmount = () => app.unmount();
});

afterEach(() => {
  unmount();
  host.remove();
});

describe('the path bar', () => {
  it('shows a crumb for each folder, the last one as current', () => {
    expect(crumbs().map((crumb) => crumb.textContent?.trim())).toEqual(['justin', 'Music', 'Albums']);
    expect(crumbs().map((crumb) => crumb.getAttribute('aria-current'))).toEqual([null, null, 'page']);
  });

  it('starts with an icon for where the trail begins', async () => {
    const icon = () => host.querySelector('[data-icon]')?.getAttribute('data-icon');
    expect(icon()).toBe('house');
    state.location = '/etc/nixos';
    await nextTick();
    expect(icon()).toBe('hard-drive');
    state.location = 'remote://nas/photos';
    await nextTick();
    expect(icon()).toBe('server');
  });

  it('starts editing when the current folder’s crumb is clicked', async () => {
    const current = crumbs().at(-1);
    expect(current).toBeDefined();
    await userEvent.click(current as HTMLButtonElement);
    await expect.poll(() => document.activeElement === field() && field() !== null).toBe(true);
    expect(field()?.value).toBe('/home/justin/Music/Albums');
    expect(opened).toEqual([]);
  });

  it('opens a crumb’s folder when it is clicked', async () => {
    const music = crumbs()[1];
    expect(music).toBeDefined();
    await userEvent.click(music as HTMLButtonElement);
    expect(opened).toEqual(['/home/justin/Music']);
    expect(field()).toBeNull();
  });

  it('follows the location', async () => {
    state.location = 'remote://nas/photos';
    await nextTick();
    expect(crumbs().map((crumb) => crumb.textContent?.trim())).toEqual(['nas', 'photos']);
  });

  it('names a remote’s top as the remote is named, and follows a rename', async () => {
    const names = ref<ReadonlyMap<string, string>>(new Map([['nas', 'NAS - Media']]));
    nameRemotesWith((id) => names.value.get(id) ?? id);
    try {
      state.location = 'remote://nas/photos';
      await nextTick();
      expect(crumbs().map((crumb) => crumb.textContent?.trim())).toEqual(['NAS - Media', 'photos']);
      names.value = new Map([['nas', 'Films']]);
      await nextTick();
      expect(crumbs().map((crumb) => crumb.textContent?.trim())).toEqual(['Films', 'photos']);
    } finally {
      nameRemotesWith((id) => id);
    }
  });

  it('keeps the current folder in view when the crumbs don’t fit', async () => {
    host.style.width = '160px';
    state.location = '/home/justin/Documents/Projects/Phyle/Design/Archive/2026';
    await expect.poll(() => trail().scrollLeft).toBeGreaterThan(0);
    const last = crumbs().at(-1) as HTMLButtonElement;
    const box = trail().getBoundingClientRect();
    expect(last.getBoundingClientRect().right).toBeLessThanOrEqual(box.right + 1);
    expect(crumbs()[0]?.getBoundingClientRect().left).toBeLessThan(box.left);
  });

  it('starts editing only when the edit request changes', async () => {
    await nextTick();
    expect(field()).toBeNull();
    expect(editing).toEqual([]);

    const input = await requestEdit();
    expect(input.value).toBe('/home/justin/Music/Albums');
    expect([input.selectionStart, input.selectionEnd]).toEqual([0, input.value.length]);
    expect(editing).toEqual([true]);
  });

  it('starts editing on a click beside the crumbs', async () => {
    const box = trail().getBoundingClientRect();
    await userEvent.click(trail(), { position: { x: box.width - 8, y: box.height / 2 } });
    await expect.poll(() => document.activeElement === field() && field() !== null).toBe(true);
    expect(opened).toEqual([]);
    expect(editing).toEqual([true]);
  });

  it('opens a good path on Enter and stops editing', async () => {
    const input = await requestEdit();
    await userEvent.fill(input, '~/Downloads/');
    await userEvent.keyboard('{Enter}');
    expect(opened).toEqual(['/home/justin/Downloads']);
    await nextTick();
    expect(field()).toBeNull();
    expect(editing).toEqual([true, false]);
  });

  it('opens a relative path from the current folder', async () => {
    const input = await requestEdit();
    await userEvent.fill(input, '../Playlists');
    await userEvent.keyboard('{Enter}');
    expect(opened).toEqual(['/home/justin/Music/Playlists']);
  });

  it('shows why a bad path can’t be opened and keeps editing', async () => {
    const input = await requestEdit();
    await userEvent.fill(input, 'smb://nas/share');
    await userEvent.keyboard('{Enter}');
    await nextTick();
    expect(opened).toEqual([]);
    expect(field()).not.toBeNull();
    expect(alert()?.textContent?.trim()).toBe('Phyle can’t open smb:// addresses.');
    expect(input.getAttribute('aria-describedby')).toBe(alert()?.id);
    expect(editing).toEqual([true]);

    // Typing again clears the reason.
    await userEvent.keyboard('x');
    await nextTick();
    expect(alert()).toBeNull();
  });

  it('stops editing on Escape without opening anything', async () => {
    const input = await requestEdit();
    await userEvent.fill(input, '/etc');
    await userEvent.keyboard('{Escape}');
    await nextTick();
    expect(field()).toBeNull();
    expect(opened).toEqual([]);
    expect(editing).toEqual([true, false]);
    expect(crumbs()).toHaveLength(3);
  });

  it('stops editing when the field loses focus', async () => {
    const outside = document.createElement('button');
    document.body.append(outside);
    await requestEdit();
    outside.focus();
    await nextTick();
    expect(field()).toBeNull();
    expect(opened).toEqual([]);
    expect(editing).toEqual([true, false]);
    outside.remove();
  });
});
