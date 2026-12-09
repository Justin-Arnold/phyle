import { describe, expect, it } from 'vitest';
import {
  FRAME_ALLOWANCE_FLOOR_MS,
  createFrameMeter,
  frameIntervals,
  measureTimerResolution,
  percentile,
  refreshRateFromIntervals,
  runScrollTest,
  scrollTestPosition,
  shareUnder,
  summariseFrames,
  type FrameClock,
  type ScrollElement,
} from './frames';

/** A fake clock and requestAnimationFrame: frames run only when the test says. */
function fakeFrames(resolutionMs = 1) {
  let time = 1000;
  let nextHandle = 1;
  const queue = new Map<number, (time: number) => void>();
  const clock: FrameClock = {
    now: () => time,
    resolutionMs,
    requestFrame(callback) {
      const handle = nextHandle++;
      queue.set(handle, callback);
      return handle;
    },
    cancelFrame(handle) {
      queue.delete(handle);
    },
  };
  return {
    clock,
    /** How many frame callbacks are waiting. */
    waiting: () => queue.size,
    /** Runs the next frame `ms` after the last one. */
    frame(ms: number) {
      time += ms;
      const callbacks = [...queue.values()];
      queue.clear();
      for (const callback of callbacks) {
        callback(time);
      }
    },
    frames(count: number, ms: number) {
      for (let index = 0; index < count; index++) {
        this.frame(ms);
      }
    },
  };
}

/** Timestamps of `count` frames `periodMs` apart, rounded down to `resolutionMs` as WebKit does. */
function frameTimes(count: number, periodMs: number, resolutionMs = 1): number[] {
  return Array.from({ length: count }, (_, index) => Math.floor((index * periodMs) / resolutionMs) * resolutionMs);
}

/** Timestamps with the given intervals, starting at 0. */
function timesOf(intervals: readonly number[]): number[] {
  const times = [0];
  for (const interval of intervals) {
    times.push((times[times.length - 1] ?? 0) + interval);
  }
  return times;
}

describe('percentile', () => {
  it('is 0 for no values', () => {
    expect(percentile([], 0.5)).toBe(0);
  });

  it('takes the nearest rank', () => {
    const values = Array.from({ length: 20 }, (_, index) => index + 1);
    expect(percentile(values, 0.5)).toBe(10);
    expect(percentile(values, 0.95)).toBe(19);
    expect(percentile(values, 0.99)).toBe(20);
    expect(percentile(values, 1)).toBe(20);
  });

  it('is always one of the values', () => {
    expect(percentile([6, 6, 7, 7], 0.5)).toBe(6);
    expect(percentile([4], 0.95)).toBe(4);
  });

  it("isn't pushed up a rank by rounding", () => {
    const values = Array.from({ length: 100 }, (_, index) => index + 1);
    expect(percentile(values, 0.07)).toBe(7);
  });
});

describe('shareUnder', () => {
  it('counts the intervals under the budget', () => {
    expect(shareUnder([10, 16, 17, 33], 16.7)).toBe(0.5);
  });

  it('counts an interval within the allowance as under', () => {
    expect(shareUnder([10, 16, 17, 33], 16.7, 1)).toBe(0.75);
  });

  it('is 0 for no intervals', () => {
    expect(shareUnder([], 16.7)).toBe(0);
  });
});

describe('frameIntervals', () => {
  it('is the time between frames, to the microsecond', () => {
    expect(frameIntervals([0, 16.6666666, 33.3333333, 60])).toEqual([16.667, 16.667, 26.667]);
  });

  it('is empty for fewer than two frames', () => {
    expect(frameIntervals([5])).toEqual([]);
  });
});

describe('summariseFrames', () => {
  const intervals = [...Array<number>(96).fill(16), 33, 34, 60, 70];
  const summary = summariseFrames('scroll', timesOf(intervals), { budgetMs: 16.7, timerResolutionMs: 1 });

  it('counts the intervals and measures the recording', () => {
    expect(summary.type).toBe('frames');
    expect(summary.label).toBe('scroll');
    expect(summary.count).toBe(100);
    expect(summary.durationMs).toBe(96 * 16 + 33 + 34 + 60 + 70);
    expect(summary.intervals).toEqual(intervals);
  });

  it('gives the median, p95, p99 and max', () => {
    expect(summary.medianMs).toBe(16);
    expect(summary.p95Ms).toBe(16);
    expect(summary.p99Ms).toBe(60);
    expect(summary.maxMs).toBe(70);
  });

  it('gives the share under the budget', () => {
    expect(summary.budgetMs).toBe(16.7);
    expect(summary.shareUnderBudget).toBe(0.96);
  });

  it('lists the frames over 50 ms and when they ended', () => {
    const before = 96 * 16 + 33 + 34;
    expect(summary.longFrameMs).toBe(50);
    expect(summary.longFrames).toEqual([
      { atMs: before + 60, durationMs: 60 },
      { atMs: before + 60 + 70, durationMs: 70 },
    ]);
  });

  it('allows the clock step, but at least the floor', () => {
    expect(summary.allowanceMs).toBe(1);
    const fine = summariseFrames('scroll', [0, 6.25, 12.5], { budgetMs: 6.25, timerResolutionMs: 0.005 });
    expect(fine.allowanceMs).toBe(FRAME_ALLOWANCE_FLOOR_MS);
  });

  it('gives zeros for a recording without intervals', () => {
    const empty = summariseFrames('scroll', [42], { budgetMs: 16.7 });
    expect(empty).toMatchObject({ count: 0, medianMs: 0, maxMs: 0, durationMs: 0, shareUnderBudget: 0 });
    expect(empty.longFrames).toEqual([]);
  });
});

describe('refreshRateFromIntervals', () => {
  it('measures 160 Hz through a clock that rounds to whole ms', () => {
    const rate = refreshRateFromIntervals(frameIntervals(frameTimes(161, 6.25)));
    expect(rate?.nominalHz).toBe(160);
    expect(rate?.measuredHz).toBeCloseTo(160, 0);
    expect(rate?.frameMs).toBe(6.25);
  });

  it('measures 60 Hz and leaves out dropped frames', () => {
    const intervals = frameIntervals(frameTimes(61, 1000 / 60));
    intervals.push(33, 50, 34);
    const rate = refreshRateFromIntervals(intervals);
    expect(rate?.nominalHz).toBe(60);
    expect(rate?.samples).toBe(60);
  });

  it('tells 165 Hz from 160 Hz', () => {
    expect(refreshRateFromIntervals(frameIntervals(frameTimes(166, 1000 / 165, 0.001)))?.nominalHz).toBe(165);
  });

  it('snaps 59.94 Hz to 60 Hz', () => {
    expect(refreshRateFromIntervals(Array<number>(60).fill(1000 / 59.94))?.nominalHz).toBe(60);
  });

  it("counts WebKit's 16 ms frame timer as 60 Hz", () => {
    const rate = refreshRateFromIntervals(Array<number>(60).fill(16));
    expect(rate?.measuredHz).toBe(62.5);
    expect(rate?.nominalHz).toBe(60);
  });

  it('has no nominal rate far from a common one', () => {
    const rate = refreshRateFromIntervals(Array<number>(60).fill(15));
    expect(rate?.nominalHz).toBeNull();
    expect(rate?.measuredHz).toBe(66.7);
    expect(rate?.frameMs).toBeCloseTo(15, 9);
  });

  it('is null without intervals', () => {
    expect(refreshRateFromIntervals([])).toBeNull();
  });
});

describe('measureTimerResolution', () => {
  it('finds the step of a clock that rounds to whole ms', () => {
    let reads = 0;
    expect(measureTimerResolution(() => Math.floor(reads++ / 7))).toBe(1);
  });

  it('finds a fine step', () => {
    let reads = 0;
    expect(measureTimerResolution(() => reads++ * 0.005)).toBe(0.005);
  });

  it('is 0 for a clock that never moves', () => {
    expect(measureTimerResolution(() => 5)).toBe(0);
  });
});

describe('createFrameMeter', () => {
  it("doesn't run frames until something needs them", () => {
    const fake = fakeFrames();
    createFrameMeter(fake.clock);
    expect(fake.waiting()).toBe(0);
  });

  it('records the intervals between frames from the first frame after starting', () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    meter.startRecording('scroll', { budgetMs: 16.7 });
    expect(meter.isRecording()).toBe(true);
    expect(meter.recordingLabel()).toBe('scroll');

    fake.frames(10, 16);
    fake.frame(40);
    const summary = meter.stopRecording();

    expect(summary?.count).toBe(10);
    expect(summary?.maxMs).toBe(40);
    expect(summary?.durationMs).toBe(9 * 16 + 40);
    expect(summary?.timerResolutionMs).toBe(1);
    expect(meter.isRecording()).toBe(false);
  });

  it('stops asking for frames when nothing needs them', () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    meter.startRecording('scroll');
    fake.frames(3, 16);
    meter.stopRecording();
    expect(fake.waiting()).toBe(0);
  });

  it('gives null when stopped without a recording', () => {
    expect(createFrameMeter(fakeFrames().clock).stopRecording()).toBeNull();
  });

  it('drops a running recording when another starts', () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    meter.startRecording('first');
    fake.frames(5, 16);
    meter.startRecording('second');
    fake.frames(3, 16);
    const summary = meter.stopRecording();
    expect(summary?.label).toBe('second');
    expect(summary?.count).toBe(2);
  });

  it('measures the refresh rate and uses one refresh as the default budget', async () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    const detected = meter.detectRefreshRate(20);
    fake.frames(21, 6.25);
    const rate = await detected;

    expect(rate?.nominalHz).toBe(160);
    expect(meter.refreshRate()).toEqual(rate);
    expect(fake.waiting()).toBe(0);

    meter.startRecording('scroll');
    fake.frames(5, 6.25);
    const summary = meter.stopRecording();
    expect(summary?.budgetMs).toBe(6.25);
    expect(summary?.refreshRate?.nominalHz).toBe(160);
  });

  it('defaults the budget to 16.7 ms before the rate is known', () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    meter.startRecording('scroll');
    fake.frames(3, 16);
    expect(meter.stopRecording()?.budgetMs).toBe(16.7);
  });

  it('gives the live frame rate while watched', () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    expect(meter.liveFps()).toBeNull();

    const stop = meter.watch();
    fake.frames(61, 1000 / 60);
    expect(meter.liveFps()).toBeCloseTo(60, 5);

    stop();
    expect(fake.waiting()).toBe(0);
    expect(meter.liveFps()).toBeNull();
  });

  it("doesn't count a pause in the loop as a frame", () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    const stop = meter.watch();
    fake.frames(3, 16);
    stop();
    fake.frame(5000);

    meter.startRecording('scroll');
    fake.frames(4, 16);
    expect(meter.stopRecording()?.maxMs).toBe(16);
  });

  it('asks for one frame at a time when a listener starts a recording', () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    const stop = meter.onFrame(() => {
      if (!meter.isRecording()) {
        meter.startRecording('scroll');
      }
    });
    fake.frame(16);
    expect(fake.waiting()).toBe(1);
    fake.frames(3, 16);
    stop();
    expect(meter.stopRecording()?.count).toBe(2);
  });

  it('calls frame listeners with each timestamp until they stop', () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    const seen: number[] = [];
    const stop = meter.onFrame((time) => seen.push(time));
    fake.frames(3, 10);
    stop();
    fake.frame(10);
    expect(seen).toEqual([1010, 1020, 1030]);
    expect(fake.waiting()).toBe(0);
  });
});

describe('scrollTestPosition', () => {
  it('goes down and back up a short list at a steady speed', () => {
    // 4,000 px a second over a 2,000 px range: down in half a second, back in another.
    expect(scrollTestPosition(0, 2000, 4000, 10_000)).toBe(0);
    expect(scrollTestPosition(250, 2000, 4000, 10_000)).toBe(1000);
    expect(scrollTestPosition(500, 2000, 4000, 10_000)).toBe(2000);
    expect(scrollTestPosition(750, 2000, 4000, 10_000)).toBe(1000);
    expect(scrollTestPosition(1000, 2000, 4000, 10_000)).toBe(0);
    expect(scrollTestPosition(1250, 2000, 4000, 10_000)).toBe(1000);
  });

  it('turns halfway through the test when the list is longer than the test covers', () => {
    // 50,000 rows of 24 px: the test covers 20,000 px down and 20,000 px back.
    const range = 50_000 * 24;
    expect(scrollTestPosition(2500, range, 4000, 10_000)).toBe(10_000);
    expect(scrollTestPosition(5000, range, 4000, 10_000)).toBe(20_000);
    expect(scrollTestPosition(7500, range, 4000, 10_000)).toBe(10_000);
    expect(scrollTestPosition(10_000, range, 4000, 10_000)).toBe(0);
  });

  it('stays at the top when there is nothing to scroll', () => {
    expect(scrollTestPosition(3000, 0, 4000, 10_000)).toBe(0);
    expect(scrollTestPosition(3000, -10, 4000, 10_000)).toBe(0);
  });
});

describe('runScrollTest', () => {
  function element(scrollTop = 0): ScrollElement & { positions: number[] } {
    const positions: number[] = [];
    let top = scrollTop;
    return {
      positions,
      scrollHeight: 10_000,
      clientHeight: 1000,
      get scrollTop() {
        return top;
      },
      set scrollTop(value: number) {
        top = value;
        positions.push(value);
      },
    };
  }

  it('scrolls for the duration while recording, then puts the element back', async () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    const target = element(300);
    const done = runScrollTest(meter, target, { budgetMs: 16.7, durationMs: 1000 });

    // Two frames to settle after the jump to the top, then 51 frames 20 ms
    // apart for the test's second, and a few more that it should ignore.
    fake.frames(2 + 51 + 3, 20);
    const summary = await done;

    expect(summary.label).toBe('scroll');
    expect(summary.count).toBe(50);
    expect(summary.durationMs).toBe(1000);
    // A second at 4,000 px a second: 2,000 px down and 2,000 px back.
    expect(Math.max(...target.positions)).toBe(2000);
    expect(target.scrollTop).toBe(300);
    expect(meter.isRecording()).toBe(false);
    expect(fake.waiting()).toBe(0);
  });

  it('stops early when aborted and gives what it recorded', async () => {
    const fake = fakeFrames();
    const meter = createFrameMeter(fake.clock);
    const abort = new AbortController();
    const done = runScrollTest(meter, element(), { label: 'scroll-with-job', signal: abort.signal });

    fake.frames(2 + 11, 16);
    abort.abort();
    fake.frame(16);
    const summary = await done;

    expect(summary.label).toBe('scroll-with-job');
    expect(summary.count).toBe(11);
    expect(fake.waiting()).toBe(0);
  });
});
