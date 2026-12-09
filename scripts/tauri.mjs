#!/usr/bin/env node
// Runs the Tauri CLI with the WebKitGTK settings Phyle's dev builds need.
// `--next` opens the new UI (PHYLE_UI=next) and isn't passed on to the CLI;
// arguments after `--` are passed on untouched.

import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const projectRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const localCli = resolve(projectRoot, 'node_modules', '.bin', 'tauri');
const command = existsSync(localCli) ? localCli : 'tauri';

const args = process.argv.slice(2);
const passThrough = args.indexOf('--');
const ownArgs = passThrough === -1 ? args : args.slice(0, passThrough);
const next = ownArgs.includes('--next');
const cliArgs = [
  ...ownArgs.filter((arg) => arg !== '--next'),
  ...(passThrough === -1 ? [] : args.slice(passThrough)),
];

const env = {
  ...process.env,
  ...(next ? { PHYLE_UI: 'next' } : {}),
  // WebKitGTK's compositing and DMA-BUF paths break rendering on some GPUs.
  WEBKIT_DISABLE_COMPOSITING_MODE: process.env.WEBKIT_DISABLE_COMPOSITING_MODE ?? '1',
  WEBKIT_DISABLE_DMABUF_RENDERER: process.env.WEBKIT_DISABLE_DMABUF_RENDERER ?? '1',
};

const child = spawn(command, cliArgs, {
  cwd: projectRoot,
  env,
  stdio: 'inherit',
});

child.on('error', (error) => {
  console.error(`Unable to start the Tauri CLI: ${error.message}`);
  process.exit(1);
});

child.on('exit', (code, signal) => {
  if (signal) {
    process.kill(process.pid, signal);
    return;
  }

  process.exit(code ?? 1);
});
