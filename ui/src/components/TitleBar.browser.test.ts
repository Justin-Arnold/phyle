import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp } from 'vue';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { useLayout } from '@/stores/layout';
import { useLibrary } from '@/stores/library';
import { usePane } from '@/stores/pane';
import { useSettings } from '@/stores/settings';
import { useSurface } from '@/stores/surface';
import { useSettingsWindow } from '@/stores/settingsWindow';
import { useWindowButtons } from '@/stores/windowButtons';
import { useWorkspace } from '@/stores/workspace';
import '@/theme/app.css';
import TitleBar from './TitleBar.vue';

let calls: string[];
let unmount: () => void;

const header = () => document.querySelector('header') as HTMLElement;
const group = () => header().querySelector<HTMLElement>('[role=group][aria-label=Window]');
const labels = () => [...(group()?.querySelectorAll('button') ?? [])].map((button) => button.getAttribute('aria-label'));
/** The bar's left part: the left window buttons and the sidebar's controls. */
const start = () => header().querySelector<HTMLElement>('[data-bar-start]') as HTMLElement;
/** Which side of the title bar the buttons are on: first in its left part, or the bar's last child. */
const side = () => (start().firstElementChild === group() ? 'left' : header().lastElementChild === group() ? 'right' : null);
const isDivider = (element: Element | null | undefined) => element?.hasAttribute('data-bar-divider') ?? false;

/** Mounts the bar on a desktop whose button layout is `desktopLayout`. */
function mount(desktopLayout: string | null, maximized = false): void {
  calls = [];
  mockWindows('main');
  // The lists Places shows are empty. Other commands succeed quietly.
  mockIPC(
    (cmd, args) => {
      calls.push(cmd);
      if (cmd === 'group_rename') {
        return { ...args, sortOrder: 1, createdAt: 0, updatedAt: 0 };
      }
      if (cmd === 'button_layout') {
        return desktopLayout;
      }
      if (cmd.endsWith('_list')) {
        return [];
      }
      return cmd === 'plugin:window|is_maximized' ? maximized : null;
    },
    { shouldMockEvents: true },
  );
  const pinia = createPinia();
  setActivePinia(pinia);
  const host = document.createElement('div');
  document.body.append(host);
  const app = createVaporApp(TitleBar);
  app.use(pinia);
  app.mount(host);
  useWindowButtons().start();
  unmount = () => {
    app.unmount();
    host.remove();
    clearMocks();
  };
}

beforeEach(() => mount('appmenu:close'));
afterEach(() => unmount());

describe('TitleBar’s window buttons', () => {
  it('follow the desktop: on Hyprland’s layout, close alone on the right', async () => {
    await expect.poll(labels).toEqual(['Close']);
    expect(side()).toBe('right');
  });

  it('take the desktop’s side and order, and follow its changes', async () => {
    unmount();
    mount('close,minimize,maximize:');
    await expect.poll(labels).toEqual(['Close', 'Minimize', 'Maximize']);
    expect(side()).toBe('left');

    await emit('button-layout:changed', { layout: 'appmenu:minimize,close' });
    await expect.poll(labels).toEqual(['Minimize', 'Close']);
    expect(side()).toBe('right');
  });

  it('are the ones chosen in the settings, on the side chosen, or none', async () => {
    useSettings().update({ windowButtons: 'all', windowControls: 'right' });
    await expect.poll(labels).toEqual(['Minimize', 'Maximize', 'Close']);
    expect(side()).toBe('right');

    useSettings().update({ windowControls: 'left' });
    await expect.poll(labels).toEqual(['Close', 'Minimize', 'Maximize']);
    expect(side()).toBe('left');

    useSettings().update({ windowButtons: 'none' });
    await expect.poll(group).toBeNull();
  });

  it('restyle the same buttons live and keep following the desktop', async () => {
    await expect.poll(labels).toEqual(['Close']);
    const close = page.getByRole('button', { name: 'Close' });
    const width = () => close.element().getBoundingClientRect().width;
    expect(width()).toBe(20);
    // Windows uses the same palette red on hover as the macOS Close light.
    const closeRed = getComputedStyle(close.element().querySelector('svg')!.parentElement!).backgroundColor;
    useSettings().update({ windowButtonStyle: 'gnome' });
    await expect.poll(width).toBe(24);
    expect(side()).toBe('right');
    useSettings().update({ windowButtonStyle: 'windows' });
    await expect.poll(width).toBe(46);
    const face = close.element().firstElementChild!;
    await userEvent.hover(page.getByRole('button', { name: 'Open settings' }));
    expect(getComputedStyle(face).backgroundColor).not.toBe(closeRed);
    await userEvent.hover(close);
    expect(getComputedStyle(face).backgroundColor).toBe(closeRed);
    await emit('button-layout:changed', { layout: 'close:minimize,maximize' });
    await expect.poll(side).toBe('left');
    expect(width()).toBe(46);
    expect(header().querySelectorAll('[data-button]')).toHaveLength(3);
  });

  it('restore a maximized window without changing the layout', async () => {
    unmount();
    mount('close:maximize', true);
    useSettings().update({ windowButtonStyle: 'windows' });
    const restore = page.getByRole('button', { name: 'Restore' });
    await restore.click();
    expect(calls).toContain('plugin:window|toggle_maximize');
    expect(labels()).toEqual(['Close']);
    expect(side()).toBe('left');
  });

  it.each(['macos', 'gnome', 'windows'] as const)('minimize, maximize and close the window with %s buttons', async (windowButtonStyle) => {
    useSettings().update({ windowButtonStyle, windowButtons: 'all' });
    await page.getByRole('button', { name: 'Minimize' }).click();
    await page.getByRole('button', { name: 'Maximize' }).click();
    await page.getByRole('button', { name: 'Close' }).click();
    await expect
      .poll(() => calls.filter((cmd) => cmd.startsWith('plugin:window|')))
      .toEqual(expect.arrayContaining(['plugin:window|minimize', 'plugin:window|toggle_maximize', 'plugin:window|close']));
  });
});

describe('TitleBar’s own space', () => {
  /** The empty stretch between the pane's two sides in the toolbar. */
  const title = () => {
    const space = header().querySelector('[data-bar-space]');
    if (!space) {
      throw new Error('missing the bar’s space');
    }
    return page.elementLocator(space);
  };
  const windowCalls = (name: string) => calls.filter((cmd) => cmd === `plugin:window|${name}`).length;

  it('moves the window once a press travels, not on a click', async () => {
    await userEvent.click(title());
    expect(windowCalls('start_dragging')).toBe(0);

    await userEvent.dragAndDrop(title(), page.getByRole('button', { name: 'Open settings' }));
    await expect.poll(() => windowCalls('start_dragging')).toBe(1);
  });

  it('maximizes the window on a double click', async () => {
    await userEvent.dblClick(title());
    await expect.poll(() => windowCalls('toggle_maximize')).toBe(1);
    expect(windowCalls('start_dragging')).toBe(0);
  });

  it('leaves presses on the bar’s buttons to them', async () => {
    await userEvent.dragAndDrop(page.getByRole('button', { name: 'Open settings' }), title());
    await userEvent.dblClick(page.getByRole('button', { name: 'Close' }));
    expect(windowCalls('start_dragging')).toBe(0);
    expect(windowCalls('toggle_maximize')).toBe(0);
  });
});

describe('TitleBar’s sections', () => {
  it('returns from a disk tool through Places when the sidebar is hidden', async () => {
    const surface = useSurface();
    useWorkspace().focusPane('right');
    const open = vi.spyOn(usePane('right'), 'open').mockResolvedValue(true);
    surface.showDisk();
    await expect.poll(() => header().textContent).toContain('Disk Explorer');
    expect(header().textContent).not.toContain('Back to Files');

    await page.getByRole('button', { name: 'Hide the sidebar' }).click();
    await page.getByRole('button', { name: 'Places' }).click();
    await page.getByRole('button', { name: 'File System' }).click();
    expect(open).toHaveBeenCalledWith('/');
    expect(surface.files).toBe(true);
    expect(useLayout().sidebarVisible).toBe(false);
    await expect.element(page.getByRole('dialog')).not.toBeInTheDocument();
  });

  it('have a divider between each two, and none at the ends or for buttons that aren’t there', async () => {
    await expect.poll(labels).toEqual(['Close']);
    expect(isDivider(start().firstElementChild)).toBe(false);
    expect(isDivider(group()?.previousElementSibling)).toBe(true);
    expect(isDivider(start().lastElementChild)).toBe(true);

    unmount();
    mount('close,minimize,maximize:');
    await expect.poll(side).toBe('left');
    expect(isDivider(group()?.nextElementSibling)).toBe(true);
    expect(isDivider(header().lastElementChild)).toBe(false);
    expect(isDivider(header().lastElementChild?.previousElementSibling)).toBe(true);

    // No two dividers ever sit side by side.
    const dividers = [...header().querySelectorAll('[data-bar-divider]')];
    expect(dividers.some((divider) => isDivider(divider.nextElementSibling))).toBe(false);
  });

  it('start the pane’s controls at the sidebar’s edge while it’s open', async () => {
    const layout = useLayout();
    const edge = () => {
      const divider = start().lastElementChild as HTMLElement;
      return Math.round(divider.getBoundingClientRect().right - header().getBoundingClientRect().left);
    };
    await expect.poll(edge).toBe(layout.sidebarWidth);
    layout.setSidebarWidth(360);
    await expect.poll(edge).toBe(360);

    layout.toggleSidebar();
    await expect.poll(edge).toBeLessThan(120);
  });
});

describe('TitleBar’s icon buttons', () => {
  it('show and hide the sidebar and the preview panel, saying which they’ll do', async () => {
    const sidebar = page.getByRole('button', { name: 'Hide the sidebar' });
    await expect.element(sidebar).toHaveAttribute('aria-pressed', 'true');
    await sidebar.click();
    expect(useLayout().sidebarVisible).toBe(false);
    await expect.element(page.getByRole('button', { name: 'Show the sidebar' })).toHaveAttribute('aria-pressed', 'false');

    await page.getByRole('button', { name: 'Hide the preview panel' }).click();
    expect(useLayout().previewVisible).toBe(false);
    await page.getByRole('button', { name: 'Show the preview panel' }).click();
    expect(useLayout().previewVisible).toBe(true);
  });

  it('show the workspaces picker beside Places, with the sidebar hidden, only while workspaces are on', async () => {
    await page.getByRole('button', { name: 'Hide the sidebar' }).click();
    await expect.element(page.getByRole('button', { name: 'Places' })).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Workspaces' })).not.toBeInTheDocument();
    await page.getByRole('button', { name: 'Places' }).click();
    await expect.element(page.getByRole('dialog')).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'File System' })).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Locations' })).not.toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    useSettings().update({ features: { ...useSettings().settings.features, workspaces: true } });
    await expect.element(page.getByRole('button', { name: 'Workspaces' })).toBeInTheDocument();
  });

  it('open the settings, and aren’t a toggle when they show nothing', async () => {
    const settings = page.getByRole('button', { name: 'Open settings' });
    await expect.element(settings).not.toHaveAttribute('aria-pressed');
    await settings.click();
    expect(useSettingsWindow().shown).toBe(true);
  });

  it('cancels an inline rename in Places without closing the popover', async () => {
    useLibrary().groups = [{ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 }];
    useLayout().toggleSidebar();
    await page.getByRole('button', { name: 'Places' }).click();
    const heading = page.getByRole('button', { name: 'Work', exact: true });
    await expect.element(heading).toBeInTheDocument();
    (heading.element() as HTMLElement).focus();
    await userEvent.keyboard('{F2}');
    const field = page.getByRole('textbox', { name: 'Rename group' });
    await expect.element(field).toHaveFocus();
    await userEvent.keyboard('Personal{Escape}');
    await expect.element(heading).toHaveFocus();
    expect(calls).not.toContain('group_rename');
    await userEvent.keyboard('{Escape}');
    await expect.element(page.getByRole('dialog')).not.toBeInTheDocument();
  });

  it('saves when a click outside Places dismisses the popover', async () => {
    useLibrary().groups = [{ id: 'work', name: 'Work', sortOrder: 1, createdAt: 0, updatedAt: 0 }];
    useLayout().toggleSidebar();
    await page.getByRole('button', { name: 'Places' }).click();
    const heading = page.getByRole('button', { name: 'Work', exact: true });
    await expect.element(heading).toBeInTheDocument();
    (heading.element() as HTMLElement).focus();
    await userEvent.keyboard('{F2}');
    await expect.element(page.getByRole('textbox', { name: 'Rename group' })).toHaveFocus();
    await userEvent.keyboard('Projects');
    await page.getByRole('button', { name: 'Show the sidebar' }).click();
    await expect.element(page.getByRole('dialog')).not.toBeInTheDocument();
    await expect.poll(() => useLibrary().groups[0]?.name).toBe('Projects');
    expect(calls.filter((cmd) => cmd === 'group_rename')).toHaveLength(1);
  });

  it('include Places, an icon with a tip like the others', async () => {
    useLayout().toggleSidebar();
    const places = page.getByRole('button', { name: 'Places' });
    await expect.element(places).toBeInTheDocument();
    expect(places.element().textContent?.trim()).toBe('');
    expect(places.element().querySelector('svg')).not.toBeNull();
    await userEvent.hover(places);
    await expect.poll(() => document.querySelector('[role=tooltip]')?.textContent?.trim()).toBe('Places');
  });

  it('say what they do and their keys a moment after the pointer rests on them', async () => {
    await userEvent.hover(page.getByRole('button', { name: 'Open settings' }));
    expect(document.querySelector('[role=tooltip]')).toBeNull();
    await expect.poll(() => document.querySelector('[role=tooltip]')?.textContent?.replace(/\s+/g, ' ').trim()).toBe('Open settings Ctrl+,');
  });
});
