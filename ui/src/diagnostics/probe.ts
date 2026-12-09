import { frameMeter, runScrollTest, type FrameSummary } from './frames';
import { clearLatency, latencySummary } from './latency';
import { readMemory } from './memory';
import { SCROLL_LABEL, SCROLL_WITH_JOB_LABEL, judge } from './thresholds';
import { isSimulating, toggleSimulatedJob } from './simulatedJob';

declare global {
  interface Window {
    /** Set by Rust when PHYLE_PROBE names a port: run the measurements and report there. */
    __PHYLE_PROBE__?: number;
  }
}

/** What the measurement run needs from the app. */
export interface ProbeHooks {
  /** Opens `folder` in both panes and focuses the left one. */
  openBoth(folder: string): Promise<void>;
  /** Opens a small folder, then `folder` again, in the left pane. */
  reopen(folder: string): Promise<void>;
  /** The left pane's list. */
  list(): HTMLElement;
  /** The left pane's filter field. */
  filter(): HTMLInputElement;
}

/** The port to report to, from Rust's script or from `?probe=` in a browser. */
export function probePort(): number | null {
  const fromRust = window.__PHYLE_PROBE__;
  const fromQuery = Number(new URLSearchParams(window.location.search).get('probe'));
  const port = typeof fromRust === 'number' ? fromRust : fromQuery;
  return Number.isInteger(port) && port > 0 && port < 65_536 ? port : null;
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function press(target: HTMLElement, key: string, options: KeyboardEventInit = {}): void {
  target.dispatchEvent(new KeyboardEvent('keydown', { key, code: key, bubbles: true, cancelable: true, ...options }));
}

function type(input: HTMLInputElement, text: string): void {
  input.value = text;
  input.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: text.slice(-1) }));
}

async function scroll(list: HTMLElement, label: string, frameMs: number): Promise<FrameSummary> {
  list.scrollTop = 0;
  await wait(500);
  return runScrollTest(frameMeter(), list, { label, budgetMs: frameMs });
}

/**
 * Runs every approved measurement on the 50,000-item folder and posts the
 * results to the local port as JSON.
 */
export async function runProbe(port: number, folder: string, hooks: ProbeHooks): Promise<void> {
  await hooks.openBoth(folder);
  await wait(1500);

  const meter = frameMeter();
  const stopWatching = meter.watch();
  const rate = await meter.detectRefreshRate(120);
  const frameMs = rate?.frameMs ?? 16.7;
  clearLatency();

  const list = hooks.list();
  const scrolling = await scroll(list, SCROLL_LABEL, frameMs);

  list.scrollTop = 0;
  list.focus();
  press(list, 'Home');
  await wait(300);
  for (let step = 0; step < 40; step += 1) {
    press(list, 'ArrowDown');
    await wait(120);
  }

  for (let round = 0; round < 10; round += 1) {
    press(list, 'a', { code: 'KeyA', ctrlKey: true });
    await wait(300);
    press(list, 'Home');
    await wait(300);
  }

  const filter = hooks.filter();
  filter.focus();
  for (const text of ['i', 'it', 'ite', 'item', 'item 4', 'item 49', 'item 4', 'item', 'it', '']) {
    type(filter, text);
    await wait(250);
  }
  list.focus();

  for (let round = 0; round < 5; round += 1) {
    await hooks.reopen(folder);
    await wait(400);
  }

  if (!isSimulating()) {
    toggleSimulatedJob();
  }
  const scrollingWithJob = await scroll(list, SCROLL_WITH_JOB_LABEL, frameMs);
  toggleSimulatedJob();

  stopWatching();
  const latency = latencySummary();
  const memory = readMemory();
  const report = {
    page: window.location.href,
    userAgent: navigator.userAgent,
    devicePixelRatio: window.devicePixelRatio,
    viewport: { width: window.innerWidth, height: window.innerHeight },
    refreshRate: rate,
    verdicts: [judge(scrolling), judge(scrollingWithJob), ...latency.map((kind) => judge(kind)), judge(memory)],
    scrolling: { ...scrolling, intervals: undefined },
    scrollingWithJob: { ...scrollingWithJob, intervals: undefined },
    latency,
    memory,
  };

  // A plain-text body needs no CORS preflight; the reply isn't read.
  await fetch(`http://127.0.0.1:${port}/report`, {
    method: 'POST',
    mode: 'no-cors',
    headers: { 'Content-Type': 'text/plain' },
    body: JSON.stringify(report),
  });
}
