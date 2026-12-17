import { afterEach, expect, it, vi } from 'vitest';
import { page } from 'vitest/browser';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { createPinia, setActivePinia } from 'pinia';
import { createVaporApp } from 'vue';
import { useNotices } from '@/stores/notices';
import { useSettingsWindow } from '@/stores/settingsWindow';
import '@/theme/app.css';
import JobStrip from './JobStrip.vue';
import SettingsWindow from './settings/SettingsWindow.vue';

vi.mock('../../../changelog', async (original) => {
  const { releases } = await original<typeof import('../../../changelog')>();
  const entries = ['0.3.1', '0.3.0', '0.2.0'].map(version => ({
    version, date: '2026-12-15', title: 'Test ' + version, groups: [],
  }));
  // Keep this upgrade scenario fixed as more patch releases ship.
  return { releases: [...entries, ...releases.filter(r => ['0.1.2', '0.1.1', '0.1.0'].includes(r.version))] };
});

const link = () => page.getByRole('button', { name: 'What’s new in 0.3' });
let saved: unknown = null;
let unmount: () => void;

function start() {
  mockIPC((cmd, args) => {
    if (cmd === 'plugin:app|version') return '0.3.1';
    if (cmd === 'prefs_load') return saved;
    if (cmd === 'prefs_save' && args && 'value' in args) saved = args.value;
    return null;
  });
  const pinia = createPinia();
  setActivePinia(pinia);
  const apps = [JobStrip, SettingsWindow].map(component => {
    const host = document.createElement('div');
    document.body.append(host);
    const app = createVaporApp(component);
    app.use(pinia);
    app.mount(host);
    return () => { app.unmount(); host.remove(); };
  });
  unmount = () => { apps.forEach(stop => stop()); clearMocks(); };
}

afterEach(() => {
  unmount();
  saved = null;
});

it('restores one pending notice, yields to errors and opens all missed versions', async () => {
  start();
  await expect.element(link()).toBeVisible();
  await expect.poll(() => saved).toEqual({ highest: '0.3.1', since: '0.1.1' });
  unmount();
  start();
  await expect.element(link()).toBeVisible();
  useNotices().show('Copy failed', 'error');
  await expect.element(page.getByText('Copy failed')).toBeVisible();
  await expect.element(link()).not.toBeInTheDocument();
  useNotices().clear();
  await link().click();
  await expect.element(page.getByText('What’s new since 0.1.1')).toBeVisible();
  expect(Array.from(document.querySelectorAll('details[open] summary span'), n => n.textContent))
    .toEqual(['0.3.1', '0.3.0', '0.2.0', '0.1.2']);
  await expect.poll(() => saved).toEqual({ highest: '0.3.1', since: null });
  await expect.element(link()).not.toBeInTheDocument();
});

it('clears the notice on a direct visit to About', async () => {
  start();
  useSettingsWindow().open('about');
  await expect.element(page.getByText('What’s new since 0.1.1')).toBeVisible();
  await expect.poll(() => saved).toEqual({ highest: '0.3.1', since: null });
});

it('shows the author and includes the current license and earlier attribution offline', async () => {
  start();
  useSettingsWindow().open('about');
  await expect.element(page.getByText('Copyright © 2026 Justin Arnold', { exact: false })).toBeVisible();
  await page.getByText('License and notices', { exact: true }).click();
  const terms = page.getByRole('region', { name: 'Phyle license and notices' });
  await expect.element(terms).toBeVisible();
  const text = terms.element().textContent;
  expect(text).toContain('GPL-3.0-only');
  expect(text).toContain('MIT License');
  expect(text).toContain('GNU GENERAL PUBLIC LICENSE');
  expect(text).toContain('END OF TERMS AND CONDITIONS');
});

it('dismisses without opening settings, and keeps the history available on restart', async () => {
  start();
  await page.getByRole('button', { name: 'Dismiss update notice' }).click();
  expect(useSettingsWindow().shown).toBe(false);
  await expect.poll(() => saved).toEqual({ highest: '0.3.1', since: null });
  unmount();
  start();
  useSettingsWindow().open('about');
  await expect.element(page.getByText('Version 0.3.1')).toBeVisible();
  await expect.element(page.getByText('Changelog', { exact: true })).toBeVisible();
  await page.getByText('First public release', { exact: false }).click();
  await expect.element(page.getByRole('link', { name: 'Learn more about Previews' }))
    .toHaveAttribute('href', 'https://phyle.lab118.xyz/docs/transfers-and-tools/#previews');
});
