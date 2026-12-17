import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { formatModified } from '@/model/format';
import { useSettings } from '@/stores/settings';
import { useSettingsWindow } from '@/stores/settingsWindow';
import '@/theme/app.css';
import SettingsWindow from './SettingsWindow.vue';

let calls: string[];
let unmount: () => void;

const current = () => useSettings().settings;
const dialog = () => page.getByRole('dialog', { name: 'Settings' });

beforeEach(() => {
  calls = [];
  let saved: unknown = null;
  let backups = { folder: null as string | null, keep: 3, localFolder: '/private/backups' };
  mockIPC((cmd, payload) => {
    calls.push(cmd);
    if (cmd === 'backup_settings') return backups;
    if (cmd === 'backup_folder_choose') return '/mnt/drive';
    if (cmd === 'backup_settings_save') {
      backups = { ...backups, ...payload };
      return backups;
    }
    if (cmd === 'prefs_save' && payload && 'value' in payload) {
      saved = payload.value;
    }
    if (cmd === 'prefs_load') {
      return saved;
    }
    if (cmd === 'plugin:app|name') {
      return 'Phyle';
    }
    if (cmd === 'plugin:app|version') {
      return '0.1.0';
    }
    return null;
  });
  const pinia = createPinia();
  setActivePinia(pinia);
  const host = document.createElement('div');
  document.body.append(host);
  const app = createVaporApp(SettingsWindow);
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

describe('the settings window', () => {
  it('opens at a section with focus on it, moves between sections with the arrows, and closes with Escape', async () => {
    useSettingsWindow().open('safety');
    await expect.element(dialog()).toBeVisible();
    await expect.poll(() => document.activeElement?.textContent?.trim()).toBe('Safety');
    await userEvent.keyboard('{ArrowDown}');
    await expect.element(page.getByRole('heading', { name: 'Tools' })).toBeVisible();
    expect(useSettingsWindow().section).toBe('tools');
    await userEvent.keyboard('{Escape}');
    await expect.poll(() => useSettingsWindow().shown).toBe(false);
    await expect.element(dialog()).not.toBeInTheDocument();
  });

  it('changes the backup destination and retention independently of the database', async () => {
    useSettingsWindow().open('safety');
    await expect.element(page.getByText('/private/backups')).toBeVisible();
    await page.getByRole('button', { name: 'Database backup folder' }).click();
    await expect.element(page.getByText('/mnt/drive')).toBeVisible();
    const limit = page.getByRole('combobox', { name: 'Migration backups to keep' });
    await expect.poll(() => limit.element().textContent).toContain('Last 3');
    await limit.click();
    await page.getByRole('option', { name: 'Keep all' }).click();
    await page.getByRole('button', { name: 'Use default' }).click();
    await expect.element(page.getByText('/private/backups')).toBeVisible();
    await expect.poll(() => limit.element().textContent).toContain('Keep all');
    expect(calls.filter((cmd) => cmd === 'backup_settings_save')).toHaveLength(3);
  });

  it('keeps all three previews static and saves the style selected by click or keyboard', async () => {
    useSettings().update({ windowButtons: 'none', windowControls: 'right' });
    useSettingsWindow().open();
    const styles = page.getByRole('radiogroup', { name: 'Window button style' });
    const mac = styles.getByRole('radio', { name: 'macOS' });
    const gnome = styles.getByRole('radio', { name: 'GNOME' });
    const windows = styles.getByRole('radio', { name: 'Windows' });
    await expect.element(mac).toHaveAttribute('aria-checked', 'true');
    for (const option of [mac, gnome, windows]) {
      expect(option.element().querySelectorAll('svg')).toHaveLength(3);
      expect(option.element().querySelector('button')).toBeNull();
    }
    await userEvent.hover(mac);
    expect(getComputedStyle(mac.element().querySelector('svg')!).opacity).toBe('0');

    // Click the sample Close symbol itself. It selects a style without calling the window.
    await userEvent.click(page.elementLocator(windows.element().querySelectorAll('svg')[2]!));
    await expect.element(windows).toHaveAttribute('aria-checked', 'true');
    expect(current().windowButtonStyle).toBe('windows');
    expect(calls.some((cmd) => cmd.startsWith('plugin:window|'))).toBe(false);
    windows.element().focus();
    await userEvent.keyboard('{ArrowLeft}');
    await expect.element(gnome).toHaveAttribute('aria-checked', 'true');
    expect(current()).toMatchObject({ windowButtonStyle: 'gnome', windowButtons: 'none', windowControls: 'right' });

    const reopened = useSettings(createPinia());
    await expect.poll(async () => {
      await reopened.load();
      return reopened.settings.windowButtonStyle;
    }).toBe('gnome');
  });

  it('changes settings in each section, and saves them', async () => {
    useSettingsWindow().open();
    await page.getByRole('radio', { name: 'Light' }).click();
    expect(current().appearance).toBe('light');
    await expect.element(page.getByText(/Light shows dark until it has one/)).toBeVisible();
    await page.getByRole('radio', { name: 'Green' }).click();
    expect(current().accent).toBe('#a3be8c');
    await page.getByRole('radio', { name: 'Gneiss’s own' }).click();
    expect(current().accent).toBe('');
    // The side is offered only once the buttons stop following the desktop.
    await expect.element(page.getByRole('radio', { name: 'Right' })).not.toBeInTheDocument();
    await page.getByRole('combobox', { name: 'Window buttons', exact: true }).click();
    await page.getByRole('option', { name: 'Close, minimize and maximize' }).click();
    expect(current().windowButtons).toBe('all');
    await page.getByRole('radio', { name: 'Right' }).click();
    expect(current().windowControls).toBe('right');

    await page.getByRole('tab', { name: 'Files' }).click();
    await page.getByRole('switch', { name: 'Show hidden files' }).click();
    expect(current().showHidden).toBe(true);
    await page.getByRole('radio', { name: 'Open in default application' }).click();
    expect(current().favoriteFileAction).toBe('open');
    await page.getByRole('switch', { name: 'Show “File” label on favourites' }).click();
    expect(current().showFavoriteFileLabel).toBe(false);
    expect(current().favoriteFileAction).toBe('open');
    const iso = page.getByRole('radio', { name: /^ISO/ });
    await expect.element(iso).toMatchTextContent(formatModified(Math.floor(Date.now() / 1000), 'iso').slice(0, 10));
    await iso.click();
    expect(current().dateFormat).toBe('iso');

    await page.getByRole('tab', { name: 'Startup' }).click();
    await page.getByRole('switch', { name: 'Reopen last session’s tabs' }).click();
    expect(current().restoreSession).toBe(false);

    await page.getByRole('tab', { name: 'Safety' }).click();
    await page.getByRole('radio', { name: 'Delete permanently' }).click();
    expect(current().deleteMode).toBe('permanent');
    await expect.element(page.getByText(/gone for good/)).toBeVisible();
    await page.getByRole('switch', { name: 'Ask before deleting' }).click();
    expect(current().confirmDelete).toBe(false);
    await page.getByRole('switch', { name: 'Copy several files at once' }).click();
    expect(current().parallelTransfers).toBe('off');

    await page.getByRole('tab', { name: 'Terminal' }).click();
    await page.getByRole('textbox', { name: 'Terminal command' }).fill('kitty --directory {dir}');
    expect(current().terminalCommand).toBe('kitty --directory {dir}');

    await page.getByRole('tab', { name: 'Features' }).click();
    const workspaces = page.getByRole('switch', { name: 'Workspaces' });
    await expect.element(workspaces).toHaveAttribute('aria-checked', 'false');
    await workspaces.click();
    expect(current().features.workspaces).toBe(true);

    await expect.poll(() => calls.includes('prefs_save')).toBe(true);
  });

  it('works by keyboard alone', async () => {
    useSettingsWindow().open('files');
    await expect.poll(() => document.activeElement?.textContent?.trim()).toBe('Files');
    // Into the section, then its first control: the view for new tabs.
    await userEvent.keyboard('{Tab}{Tab}{ArrowRight}');
    expect(current().defaultView).toBe('grid');
    await userEvent.keyboard('{Tab}{ArrowDown}');
    expect(current().dateFormat).toBe('iso');
    await userEvent.keyboard('{Tab} ');
    expect(current().showHidden).toBe(true);
  });

  it('fills the editor command in from a preset', async () => {
    useSettingsWindow().open('tools');
    const editor = page.getByRole('combobox', { name: 'Editor', exact: true });
    const command = page.getByRole('textbox', { name: 'Editor command' });
    await expect.element(editor).toMatchTextContent(/Default app/);

    await editor.click();
    await page.getByRole('option', { name: 'VS Code' }).click();
    expect(current().editorCommand).toBe('code %path%');
    await expect.element(command).toHaveValue('code %path%');
    await expect.element(editor).toMatchTextContent(/VS Code/);

    await editor.click();
    await page.getByRole('option', { name: 'Helix in a terminal' }).click();
    await expect.element(command).toHaveValue('xdg-terminal-exec hx %path%');
    await expect.element(page.getByText(/Opens through xdg-terminal-exec/)).toBeVisible();

    await command.fill('emacsclient -c %path%');
    expect(current().editorCommand).toBe('emacsclient -c %path%');
    await expect.element(editor).toMatchTextContent(/A command of your own/);
  });

  it('adds a custom tool, flags what it lacks, and removes it', async () => {
    useSettingsWindow().open('tools');
    await page.getByRole('button', { name: 'Add Tool' }).click();
    await expect.element(page.getByText('Give the tool a name.')).toBeVisible();
    await expect.element(page.getByText('Give the tool a command to run.')).toBeVisible();
    const [tool] = current().customTools;
    expect(tool).toMatchObject({ name: '', command: '', enabled: true, appliesTo: 'both', extensions: [] });
    expect(tool?.id).toMatch(/^tool-/);

    const name = page.getByRole('textbox', { name: 'Name', exact: true });
    await expect.element(name).toHaveFocus();
    await expect.element(name).toHaveAttribute('aria-invalid', 'true');
    await userEvent.keyboard('Shrink ');
    await expect.element(name).toHaveValue('Shrink ');
    expect(current().customTools[0]?.name).toBe('Shrink');
    await expect.element(page.getByText('Give the tool a name.')).not.toBeInTheDocument();

    await page.getByRole('textbox', { name: 'Command', exact: true }).fill('magick mogrify -resize 50% %paths%');
    await expect.element(page.getByText('Give the tool a command to run.')).not.toBeInTheDocument();
    await page.getByRole('textbox', { name: 'Extensions' }).fill('.JPG, png');
    await page.getByRole('switch', { name: 'Enabled' }).click();
    await page.getByRole('combobox', { name: 'Applies to' }).click();
    await page.getByRole('option', { name: 'Files only' }).click();
    expect(current().customTools[0]).toMatchObject({
      id: tool?.id,
      name: 'Shrink',
      command: 'magick mogrify -resize 50% %paths%',
      enabled: false,
      appliesTo: 'files',
      extensions: ['jpg', 'png'],
    });

    await page.getByRole('button', { name: 'Remove Shrink' }).click();
    expect(current().customTools).toEqual([]);
    await expect.element(page.getByRole('button', { name: 'Add Tool' })).toHaveFocus();
  });

  it('shows the app’s name and version', async () => {
    useSettingsWindow().open('about');
    await expect.element(page.getByText('Version 0.1.0')).toBeVisible();
    await expect.element(page.getByText('Phyle', { exact: true })).toBeVisible();
  });
});
