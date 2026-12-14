// From the repository root, with the app's npm dependencies installed.
import { chromium } from 'playwright';
import { createServer } from 'vite';

const server = await createServer({ server: { port: 0, host: '127.0.0.1' } });
let browser;
try {
  await server.listen();
  browser = await chromium.launch();
  const page = await browser.newPage({
    viewport: { width: 1240, height: 632 },
    deviceScaleFactor: 2, locale: 'en-US', timezoneId: 'UTC', colorScheme: 'dark',
  });
  page.on('pageerror', error => console.error(error));
  page.setDefaultTimeout(10000);
  // Freeze elapsed time so the queue never estimates speed from the mock.
  await page.clock.setFixedTime(1739350800000);
  await page.route('**/ui/index.html', async route => {
    const response = await route.fetch();
    await route.fulfill({ response, body: (await response.text()).replace('src/main.ts', 'src/testing/site.ts') });
  });
  await page.goto(new URL('ui/index.html', server.resolvedUrls.local[0]).href);
  await page.locator('[data-path="remote://vault/Highlands/originals.tar"]').waitFor();
  const capture = name => ({ path: 'site/public/' + name + '.png', animations: 'disabled' });
  await page.screenshot(capture('panes'));

  await page.evaluate(async () => (await import('/ui/src/testing/site.ts')).queue());
  await page.getByRole('button', { name: '1 of 3 jobs running' }).click();
  await page.getByText('Queued', { exact: true }).first().waitFor();
  await page.mouse.move(0, 0);
  await page.evaluate(async () => (await import('/ui/src/testing/site.ts')).progress());
  await page.getByRole('dialog').screenshot(capture('queue'));

  await page.keyboard.press('Escape');
  await page.setViewportSize({ width: 948, height: 408 });
  await page.evaluate(async () => (await import('/ui/src/testing/site.ts')).compare());
  const dialog = page.getByRole('dialog');
  await dialog.getByText('rough-cut.mp4').waitFor();
  await dialog.screenshot(capture('compare'));
} finally {
  await browser?.close();
  await server.close();
}
