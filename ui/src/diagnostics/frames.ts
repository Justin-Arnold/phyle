// Frame timing: a requestAnimationFrame loop that records the time between
// frames while a recording runs, the summary of a recording, the display's
// refresh rate measured over idle frames, and the scripted scroll test.
//
// The clock and requestAnimationFrame are passed in, so the tests run in Node
// with fake timestamps. The shared meter that the app uses is made on first
// use from the window's own.

/** The clock and frame scheduler the meter runs on. */
export interface FrameClock {
  now(): number;
  /** The clock's smallest step, when it's known; it is measured otherwise. */
  readonly resolutionMs?: number;
  /** Calls back at the start of the next frame with that frame's timestamp. */
  requestFrame(callback: (time: number) => void): number;
  cancelFrame(handle: number): void;
}

/** The display's refresh rate, as the webview's frames show it. */
export interface RefreshRate {
  /** Frames a second over the idle frames sampled. */
  readonly measuredHz: number;
  /** The common display rate nearest the measurement, within 5%, or null when none is. */
  readonly nominalHz: number | null;
  /** One refresh: 1000 / nominalHz, or 1000 / measuredHz when there's no nominal rate. */
  readonly frameMs: number;
  /** How many frame intervals were sampled. */
  readonly samples: number;
}

/** A frame that took longer than the long-frame limit. */
export interface LongFrame {
  /** When the frame ended, in ms from the recording's first frame. */
  readonly atMs: number;
  readonly durationMs: number;
}

export interface FrameSummary {
  readonly type: 'frames';
  readonly label: string;
  /** The first recorded frame's timestamp, on the performance.now() clock. */
  readonly startedAt: number;
  /** From the first recorded frame to the last. */
  readonly durationMs: number;
  /** The refresh rate when the recording started, if it had been measured. */
  readonly refreshRate: RefreshRate | null;
  /** The smallest step of the clock; the webview may round timestamps to whole ms. */
  readonly timerResolutionMs: number;
  /**
   * How much more than a limit a frame may take and still count as within
   * it: the clock's step, but at least FRAME_ALLOWANCE_FLOOR_MS.
   */
  readonly allowanceMs: number;
  /** How many frame intervals were recorded. */
  readonly count: number;
  readonly medianMs: number;
  readonly p95Ms: number;
  readonly p99Ms: number;
  readonly maxMs: number;
  readonly budgetMs: number;
  /** The share of frames, 0 to 1, that took less than the budget plus the allowance. */
  readonly shareUnderBudget: number;
  readonly longFrameMs: number;
  /** The frames that took longer than longFrameMs, in order. */
  readonly longFrames: readonly LongFrame[];
  /** Every interval, in ms, in order. */
  readonly intervals: readonly number[];
}

export interface RecordingOptions {
  /** The budget for shareUnderBudget; one refresh when left out, or 16.7 ms before the rate is known. */
  readonly budgetMs?: number;
}

export interface FrameMeter {
  /** Keeps the frame loop running, for a live frame rate, until the returned function is called. */
  watch(): () => void;
  /** Calls `listener` with each frame's timestamp until the returned function is called. */
  onFrame(listener: (time: number) => void): () => void;
  /** Frames a second over the last second, or null before two frames have been seen. */
  liveFps(): number | null;
  /**
   * Measures the refresh rate over the next `frames` frame intervals, which
   * should be idle ones: nothing scrolling or animating. Null when the frames
   * gave no usable measurement.
   */
  detectRefreshRate(frames?: number): Promise<RefreshRate | null>;
  /** The last refresh rate measured, or null before one has been. */
  refreshRate(): RefreshRate | null;
  /** The smallest step of the clock, measured once. */
  timerResolution(): number;
  isRecording(): boolean;
  /** The label of the recording running, or null. */
  recordingLabel(): string | null;
  /** Starts recording frame intervals from the next frame on. A recording already running is dropped. */
  startRecording(label: string, options?: RecordingOptions): void;
  /** Stops the recording and summarises it; null when none was running. */
  stopRecording(): FrameSummary | null;
}

/** The limit for longFrames: the approved "none over 50 ms". */
export const LONG_FRAME_MS = 50;

/** The budget used before the refresh rate is known: one frame at 60 Hz. */
export const DEFAULT_BUDGET_MS = 16.7;

/**
 * The least allowance over a frame limit. Frame timestamps are taken when the
 * main thread starts each frame, so they wobble by a fraction of a ms even on
 * a fine clock, and a perfectly smooth run at 160 Hz has a median of exactly
 * 6.25 ms. An allowance under half a refresh can't let a dropped frame
 * through, since a dropped frame adds a whole refresh.
 */
export const FRAME_ALLOWANCE_FLOOR_MS = 0.5;

/** Display refresh rates that a measurement snaps to. */
const commonRates = [
  24, 30, 48, 50, 60, 72, 75, 85, 90, 100, 120, 144, 160, 165, 170, 175, 180, 200, 240, 280, 300, 360,
];

/**
 * How far a measurement may be from a common rate to count as it. WebKit
 * paces frames with a 16 ms timer when it has no display to follow, which
 * measures as 62.5 Hz and counts as 60 Hz.
 */
const rateTolerance = 0.05;

/** How many timestamps the live frame rate keeps: about a second at 360 Hz. */
const recentLimit = 400;

/**
 * The nearest-rank percentile of `sorted`, which must be in ascending order:
 * the smallest value with at least `fraction` of the values at or below it.
 * It is always one of the values; 0 for an empty list.
 */
export function percentile(sorted: readonly number[], fraction: number): number {
  if (sorted.length === 0) {
    return 0;
  }
  // The small allowance keeps a product like 0.95 * 20 from rounding up a rank.
  const rank = Math.ceil(fraction * sorted.length - 1e-9);
  const index = Math.min(sorted.length, Math.max(1, rank)) - 1;
  return sorted[index] ?? 0;
}

/** The share of `intervals`, 0 to 1, under `budgetMs`, allowing `allowanceMs` for the clock's rounding. */
export function shareUnder(intervals: readonly number[], budgetMs: number, allowanceMs = 0): number {
  if (intervals.length === 0) {
    return 0;
  }
  const limit = budgetMs + allowanceMs;
  const under = intervals.filter((interval) => interval < limit).length;
  return under / intervals.length;
}

/** The time between consecutive frame timestamps, rounded to the microsecond. */
export function frameIntervals(frameTimes: readonly number[]): number[] {
  const intervals: number[] = [];
  for (let index = 1; index < frameTimes.length; index++) {
    const interval = (frameTimes[index] ?? 0) - (frameTimes[index - 1] ?? 0);
    intervals.push(Math.round(interval * 1000) / 1000);
  }
  return intervals;
}

export interface SummaryOptions {
  readonly budgetMs: number;
  readonly refreshRate?: RefreshRate | null;
  readonly timerResolutionMs?: number;
  readonly longFrameMs?: number;
}

/** Summarises a recording from the timestamps of the frames it saw. */
export function summariseFrames(label: string, frameTimes: readonly number[], options: SummaryOptions): FrameSummary {
  const intervals = frameIntervals(frameTimes);
  const sorted = [...intervals].sort((a, b) => a - b);
  const first = frameTimes[0] ?? 0;
  const timerResolutionMs = options.timerResolutionMs ?? 0;
  const allowanceMs = Math.max(timerResolutionMs, FRAME_ALLOWANCE_FLOOR_MS);
  const longFrameMs = options.longFrameMs ?? LONG_FRAME_MS;

  const longFrames: LongFrame[] = [];
  intervals.forEach((interval, index) => {
    if (interval > longFrameMs) {
      longFrames.push({ atMs: (frameTimes[index + 1] ?? first) - first, durationMs: interval });
    }
  });

  return {
    type: 'frames',
    label,
    startedAt: first,
    durationMs: frameTimes.length > 1 ? (frameTimes[frameTimes.length - 1] ?? first) - first : 0,
    refreshRate: options.refreshRate ?? null,
    timerResolutionMs,
    allowanceMs,
    count: intervals.length,
    medianMs: percentile(sorted, 0.5),
    p95Ms: percentile(sorted, 0.95),
    p99Ms: percentile(sorted, 0.99),
    maxMs: sorted[sorted.length - 1] ?? 0,
    budgetMs: options.budgetMs,
    shareUnderBudget: shareUnder(intervals, options.budgetMs, allowanceMs),
    longFrameMs,
    longFrames,
    intervals,
  };
}

/**
 * The refresh rate from idle frame intervals. Intervals more than half a
 * frame from the median are dropped frames or stalls and are left out; the
 * rest are averaged, which also evens out a clock that rounds to whole ms.
 */
export function refreshRateFromIntervals(intervals: readonly number[]): RefreshRate | null {
  const sorted = [...intervals].filter((interval) => interval > 0).sort((a, b) => a - b);
  const median = percentile(sorted, 0.5);
  if (median <= 0) {
    return null;
  }

  const steady = sorted.filter((interval) => interval >= median * 0.5 && interval <= median * 1.5);
  const mean = steady.reduce((total, interval) => total + interval, 0) / steady.length;
  const measuredHz = 1000 / mean;

  let nominalHz: number | null = null;
  for (const rate of commonRates) {
    const distance = Math.abs(measuredHz - rate) / rate;
    if (distance <= rateTolerance && (nominalHz === null || distance < Math.abs(measuredHz - nominalHz) / nominalHz)) {
      nominalHz = rate;
    }
  }

  return {
    measuredHz: Math.round(measuredHz * 10) / 10,
    nominalHz,
    frameMs: 1000 / (nominalHz ?? measuredHz),
    samples: steady.length,
  };
}

/**
 * The smallest step the clock moves by, found by reading it until it has
 * changed `steps` times. WebKit rounds performance.now() to whole ms outside
 * cross-origin-isolated pages. 0 when the clock never moves.
 */
export function measureTimerResolution(now: () => number, steps = 5): number {
  let smallest = Infinity;
  let previous = now();
  let seen = 0;
  // A cap on reads, so a clock that never moves can't hang the page.
  for (let reads = 0; reads < 1_000_000 && seen < steps; reads++) {
    const current = now();
    if (current > previous) {
      smallest = Math.min(smallest, current - previous);
      previous = current;
      seen++;
    }
  }
  return Number.isFinite(smallest) ? Math.round(smallest * 1000) / 1000 : 0;
}

interface Recording {
  readonly label: string;
  readonly budgetMs: number;
  readonly refreshRate: RefreshRate | null;
  readonly frameTimes: number[];
}

interface Detection {
  readonly wanted: number;
  readonly intervals: number[];
  readonly resolve: (rate: RefreshRate | null) => void;
}

/** A frame meter on `clock`. */
export function createFrameMeter(clock: FrameClock): FrameMeter {
  const listeners = new Set<(time: number) => void>();
  const detections: Detection[] = [];
  const recent: number[] = [];
  let watchers = 0;
  let handle: number | null = null;
  let lastTime: number | null = null;
  let recording: Recording | null = null;
  let measuredRate: RefreshRate | null = null;
  let resolution: number | null = clock.resolutionMs ?? null;

  function needed(): boolean {
    return watchers > 0 || listeners.size > 0 || recording !== null || detections.length > 0;
  }

  function run(): void {
    if (handle === null && needed()) {
      handle = clock.requestFrame(tick);
    }
  }

  function tick(time: number): void {
    handle = null;
    const interval = lastTime === null ? null : time - lastTime;
    lastTime = time;

    recent.push(time);
    while (recent.length > recentLimit || (recent.length > 2 && time - (recent[0] ?? time) > 1000)) {
      recent.shift();
    }

    recording?.frameTimes.push(time);

    if (interval !== null) {
      for (const detection of [...detections]) {
        detection.intervals.push(interval);
        if (detection.intervals.length >= detection.wanted) {
          detections.splice(detections.indexOf(detection), 1);
          const rate = refreshRateFromIntervals(detection.intervals);
          if (rate !== null) {
            measuredRate = rate;
          }
          detection.resolve(rate);
        }
      }
    }

    for (const listener of [...listeners]) {
      listener(time);
    }

    if (needed()) {
      // A listener that started something has already asked for the next frame.
      handle ??= clock.requestFrame(tick);
    } else {
      // The next run starts afresh, so the pause isn't measured as a frame.
      lastTime = null;
      recent.length = 0;
    }
  }

  function stopIfIdle(): void {
    if (!needed() && handle !== null) {
      clock.cancelFrame(handle);
      handle = null;
      lastTime = null;
      recent.length = 0;
    }
  }

  function timerResolution(): number {
    resolution ??= measureTimerResolution(() => clock.now());
    return resolution;
  }

  function onFrame(listener: (time: number) => void): () => void {
    // A wrapper, so adding the same function twice gives two subscriptions.
    const entry = (time: number): void => listener(time);
    listeners.add(entry);
    run();
    return () => {
      listeners.delete(entry);
      stopIfIdle();
    };
  }

  return {
    watch() {
      watchers++;
      run();
      let stopped = false;
      return () => {
        if (!stopped) {
          stopped = true;
          watchers--;
          stopIfIdle();
        }
      };
    },

    onFrame,

    liveFps() {
      const first = recent[0];
      const last = recent[recent.length - 1];
      if (recent.length < 2 || first === undefined || last === undefined || last <= first) {
        return null;
      }
      return ((recent.length - 1) * 1000) / (last - first);
    },

    detectRefreshRate(frames = 60) {
      return new Promise((resolve) => {
        detections.push({ wanted: Math.max(2, frames), intervals: [], resolve });
        run();
      });
    },

    refreshRate: () => measuredRate,

    timerResolution,

    isRecording: () => recording !== null,

    recordingLabel: () => recording?.label ?? null,

    startRecording(label, options = {}) {
      timerResolution();
      recording = {
        label,
        budgetMs: options.budgetMs ?? measuredRate?.frameMs ?? DEFAULT_BUDGET_MS,
        refreshRate: measuredRate,
        frameTimes: [],
      };
      run();
    },

    stopRecording() {
      const finished = recording;
      if (finished === null) {
        return null;
      }
      recording = null;
      stopIfIdle();
      return summariseFrames(finished.label, finished.frameTimes, {
        budgetMs: finished.budgetMs,
        refreshRate: finished.refreshRate,
        timerResolutionMs: timerResolution(),
      });
    },
  };
}

let sharedMeter: FrameMeter | null = null;

/** The app's frame meter, on the window's clock and requestAnimationFrame. */
export function frameMeter(): FrameMeter {
  sharedMeter ??= createFrameMeter({
    now: () => performance.now(),
    requestFrame: (callback) => requestAnimationFrame(callback),
    cancelFrame: (handle) => cancelAnimationFrame(handle),
  });
  return sharedMeter;
}

/** Starts a recording on the app's frame meter. */
export function startRecording(label: string, options?: RecordingOptions): void {
  frameMeter().startRecording(label, options);
}

/** Stops the app's recording and summarises it; null when none was running. */
export function stopRecording(): FrameSummary | null {
  return frameMeter().stopRecording();
}

/** The parts of a scrolling element the scroll test uses. */
export interface ScrollElement {
  scrollTop: number;
  readonly scrollHeight: number;
  readonly clientHeight: number;
}

export interface ScrollTestOptions {
  readonly label?: string;
  readonly budgetMs?: number;
  /** Default 4,000 px a second. */
  readonly speedPxPerSecond?: number;
  /** Default 10 seconds. */
  readonly durationMs?: number;
  /** Stops the test early; it still resolves with what was recorded. */
  readonly signal?: AbortSignal;
}

export const SCROLL_TEST_SPEED = 4000;
export const SCROLL_TEST_DURATION_MS = 10_000;

/** Frames left after jumping to the top, so the jump isn't measured. */
const settleFrames = 2;

/**
 * Where the scroll test puts the element `elapsedMs` into the test. It moves
 * at a steady speed down from the top and back up, turning at the bottom or,
 * when the list is longer than the test can cover, halfway through the test,
 * so it always ends back near the top.
 */
export function scrollTestPosition(
  elapsedMs: number,
  rangePx: number,
  speedPxPerSecond: number,
  durationMs: number,
): number {
  const leg = Math.min(Math.max(0, rangePx), (speedPxPerSecond * durationMs) / 2000);
  if (leg <= 0) {
    return 0;
  }
  const distance = (speedPxPerSecond * Math.max(0, elapsedMs)) / 1000;
  const along = distance % (2 * leg);
  return along <= leg ? along : 2 * leg - along;
}

/**
 * Scrolls `element` down and back at a steady speed for the test's duration
 * while `meter` records, then puts the element back where it was. The
 * position is set at the start of each frame from the frame's timestamp, so
 * a slow frame makes the next step longer rather than slowing the scroll.
 */
export function runScrollTest(
  meter: FrameMeter,
  element: ScrollElement,
  options: ScrollTestOptions = {},
): Promise<FrameSummary> {
  const label = options.label ?? 'scroll';
  const speed = options.speedPxPerSecond ?? SCROLL_TEST_SPEED;
  const durationMs = options.durationMs ?? SCROLL_TEST_DURATION_MS;
  const originalTop = element.scrollTop;

  return new Promise((resolve) => {
    let settling = settleFrames;
    let startTime: number | null = null;
    let finished = false;

    element.scrollTop = 0;

    const stop = meter.onFrame((time) => {
      if (finished) {
        return;
      }
      if (settling > 0) {
        settling--;
        if (settling === 0) {
          meter.startRecording(label, { budgetMs: options.budgetMs });
        }
        return;
      }

      startTime ??= time;
      const elapsed = time - startTime;
      if (elapsed >= durationMs || options.signal?.aborted === true) {
        finish();
        return;
      }
      const range = element.scrollHeight - element.clientHeight;
      element.scrollTop = scrollTestPosition(elapsed, range, speed, durationMs);
    });

    function finish(): void {
      finished = true;
      // The summary comes first: stopping the listener can stop the loop.
      const summary = meter.isRecording() ? meter.stopRecording() : null;
      stop();
      element.scrollTop = originalTop;
      resolve(summary ?? summariseFrames(label, [], { budgetMs: options.budgetMs ?? DEFAULT_BUDGET_MS }));
    }
  });
}
