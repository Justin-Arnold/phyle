import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp, nextTick } from 'vue';
import { SYNTHETIC_ROOT } from '@/sources';
import { usePane } from '@/stores/pane';
import '@/theme/app.css';
import DialogHost from './DialogHost.vue';
import PaneView from './PaneView.vue';

const folder = `${SYNTHETIC_ROOT}/200-items`;

let host: HTMLElement;
let unmount: () => void;

function list(): HTMLElement {
  const element = host.querySelector<HTMLElement>('[role=listbox]');
  if (!element) {
    throw new Error('The pane has no list');
  }
  return element;
}

const selectedRows = () => host.querySelectorAll('[role=option][aria-selected=true]').length;

beforeEach(async () => {
  host = document.createElement('div');
  host.style.height = '600px';
  host.style.display = 'flex';
  document.body.append(host);
  const pinia = createPinia();
  setActivePinia(pinia);
  const app = createVaporApp(PaneView, { paneId: 'left' });
  app.use(pinia);
  app.mount(host);
  // The dialogs a pane asks for are shown by the host, mounted beside it.
  const dialogHost = document.createElement('div');
  document.body.append(dialogHost);
  const dialogs = createVaporApp(DialogHost);
  dialogs.use(pinia);
  dialogs.mount(dialogHost);
  unmount = () => {
    app.unmount();
    dialogs.unmount();
    dialogHost.remove();
  };
  await usePane('left').open(folder);
  await nextTick();
  list().focus();
});

afterEach(() => {
  unmount();
  host.remove();
});

describe('a pane', () => {
  it('moves the cursor with the keyboard and announces it', async () => {
    await userEvent.keyboard('{ArrowDown}{ArrowDown}');
    expect(list().getAttribute('aria-activedescendant')).toBe('left-row-2');
    expect(selectedRows()).toBe(1);
  });

  it('extends the selection with Shift and selects all with Ctrl+A', async () => {
    await userEvent.keyboard('{ArrowDown}{Shift>}{ArrowDown}{ArrowDown}{/Shift}');
    expect(selectedRows()).toBe(3);
    await userEvent.keyboard('{Control>}a{/Control}');
    expect(usePane('left').selection.picked.size).toBe(usePane('left').visible.length);
  });

  it('keeps the selection on the same item when the filter narrows the list', async () => {
    const pane = usePane('left');
    await userEvent.keyboard('{End}');
    const name = pane.focused?.name ?? '';
    pane.setQuery(name.slice(0, -2));
    await nextTick();
    expect(pane.focused?.name).toBe(name);
  });

});
