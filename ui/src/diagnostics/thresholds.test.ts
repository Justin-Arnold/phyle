import { describe, expect, it } from 'vitest';
import { summariseFrames, type FrameSummary, type RefreshRate } from './frames';
import { summariseLatency, type LatencySample } from './latency';
import { MEMORY_UNAVAILABLE } from './memory';
import {
  judge,
  latencyThresholdFor,
  latencyThresholds,
  ms,
  percent,
  scrollThresholdFor,
  scrollThresholds,
} from './thresholds';

function rate(hz: number, nominalHz: number | null = hz): RefreshRate {
  return { measuredHz: hz, nominalHz, frameMs: 1000 / (nominalHz ?? hz), samples: 60 };
}

/** Timestamps of `count` frames `periodMs` apart, rounded down to whole ms as WebKit does. */
function steadyTimes(count: number, periodMs: number): number[] {
  return Array.from({ length: count }, (_, index) => Math.floor(index * periodMs));
}

/** Timestamps with the given intervals, starting at 0. */
function timesOf(intervals: readonly number[]): number[] {
  const times = [0];
  for (const interval of intervals) {
    times.push((times[times.length - 1] ?? 0) + interval);
  }
  return times;
}

function recording(times: number[], refreshRate: RefreshRate | null, timerResolutionMs = 1): FrameSummary {
  const budgetMs = scrollThresholdFor(refreshRate)?.budgetMs ?? 16.7;
  return summariseFrames('scroll', times, { budgetMs, refreshRate, timerResolutionMs });
}

function latency(kind: string, durations: readonly number[]) {
  const samples: LatencySample[] = durations.map((durationMs) => ({ kind, startedAt: 0, paintedAt: durationMs, durationMs }));
  return summariseLatency(kind, samples);
}

function failing(summary: Parameters<typeof judge>[0]): string[] {
  return judge(summary)
    .reasons.filter((reason) => reason.passed === false)
    .map((reason) => reason.text);
}

describe('the thresholds', () => {
  it('are the approved ones', () => {
    expect(scrollThresholds).toEqual([
      { name: 'Scrolling at 60 Hz', refreshHz: 60, budgetMs: 16.7, minShareUnderBudget: 0.95, maxFrameMs: 50 },
      { name: 'Scrolling at 160 Hz', refreshHz: 160, budgetMs: 6.25, maxMedianMs: 6.25, maxP95Ms: 12.5 },
    ]);
    expect(latencyThresholds.map((each) => [each.kind, each.rule, each.limitMs])).toEqual([
      ['arrow', 'p95', 50],
      ['select-all', 'max', 100],
      ['filter', 'max', 100],
      ['open-folder', 'max', 300],
    ]);
  });

  it('are found by refresh rate and by kind', () => {
    expect(scrollThresholdFor(rate(59.9, 60))?.refreshHz).toBe(60);
    expect(scrollThresholdFor(rate(160))?.refreshHz).toBe(160);
    expect(scrollThresholdFor(rate(144))).toBeNull();
    expect(scrollThresholdFor(rate(62.5, null))).toBeNull();
    expect(scrollThresholdFor(null)).toBeNull();
    expect(latencyThresholdFor('select-all')?.limitMs).toBe(100);
    expect(latencyThresholdFor('sort')).toBeNull();
  });
});

describe('judge at 60 Hz', () => {
  it('passes a smooth run measured on a clock that rounds to whole ms', () => {
    const verdict = judge(recording(steadyTimes(601, 1000 / 60), rate(60)));
    expect(verdict.threshold).toBe('Scrolling at 60 Hz');
    expect(verdict.status).toBe('pass');
    expect(verdict.reasons.filter((reason) => reason.passed !== null)).toHaveLength(2);
  });

  it('fails when more than 5% of frames miss the budget', () => {
    const intervals = [...Array<number>(94).fill(17), ...Array<number>(6).fill(33)];
    const verdict = judge(recording(timesOf(intervals), rate(60)));
    expect(verdict.status).toBe('fail');
    expect(failing(recording(timesOf(intervals), rate(60)))).toEqual(['94% of frames under 16.7 ms; needs 95%.']);
  });

  it('passes with exactly 95% of frames under the budget', () => {
    const intervals = [...Array<number>(95).fill(17), ...Array<number>(5).fill(33)];
    expect(judge(recording(timesOf(intervals), rate(60))).status).toBe('pass');
  });

  it('fails a frame over 50 ms', () => {
    const intervals = [...Array<number>(99).fill(17), 67];
    expect(failing(recording(timesOf(intervals), rate(60)))).toEqual([
      '1 frame over 50 ms; the longest took 67 ms.',
    ]);
  });

  it('allows a frame of three refreshes, which is 50 ms', () => {
    const intervals = [...Array<number>(99).fill(17), 50];
    expect(judge(recording(timesOf(intervals), rate(60))).status).toBe('pass');
  });

  it('fails a recording without frames', () => {
    expect(judge(recording([0], rate(60)))).toEqual({
      threshold: 'Scrolling at 60 Hz',
      status: 'fail',
      reasons: [{ passed: false, text: 'No frames were recorded.' }],
    });
  });
});

describe('judge at 160 Hz', () => {
  it('passes a smooth run measured on a clock that rounds to whole ms', () => {
    expect(judge(recording(steadyTimes(1601, 6.25), rate(160))).status).toBe('pass');
  });

  it('passes a smooth run whose timestamps wobble around one refresh on a fine clock', () => {
    // Most frames a little over 6.25 ms and the rest a little under, so the median is over.
    const intervals = [...Array<number>(60).fill(6.3), ...Array<number>(40).fill(6.175)];
    const summary = recording(timesOf(intervals), rate(160), 0.001);
    expect(summary.medianMs).toBe(6.3);
    expect(judge(summary).status).toBe('pass');
  });

  it('passes with some single dropped frames, which take two refreshes', () => {
    const intervals = [...Array<number>(90).fill(6.25), ...Array<number>(10).fill(12.5)];
    expect(judge(recording(timesOf(intervals), rate(160), 0.001)).status).toBe('pass');
  });

  it('fails when more than 5% of frames take three refreshes or more', () => {
    const intervals = [...Array<number>(90).fill(6.25), ...Array<number>(10).fill(18.75)];
    expect(failing(recording(timesOf(intervals), rate(160), 0.001))).toEqual([
      '95th percentile 18.75 ms; must be under 12.5 ms.',
    ]);
  });

  it('fails when most frames are dropped', () => {
    const intervals = [...Array<number>(40).fill(6.25), ...Array<number>(60).fill(12.5)];
    expect(failing(recording(timesOf(intervals), rate(160), 0.001))).toEqual([
      'Median frame 12.5 ms; must be under 6.25 ms.',
    ]);
  });

  it('notes the allowance for the clock', () => {
    const notes = judge(recording(steadyTimes(161, 6.25), rate(160))).reasons.filter((reason) => reason.passed === null);
    expect(notes.map((note) => note.text)).toEqual(['Each limit allows 1 ms more for the clock (its step is 1 ms).']);
  });
});

describe('judge at other refresh rates', () => {
  it("doesn't judge a rate without thresholds", () => {
    const verdict = judge(recording(steadyTimes(145, 1000 / 144), rate(144)));
    expect(verdict.status).toBe('unjudged');
    expect(verdict.reasons).toEqual([
      { passed: null, text: 'No scrolling threshold for 144 Hz; there are thresholds for 60 Hz and 160 Hz.' },
    ]);
  });

  it("doesn't judge a recording made before the rate was measured", () => {
    expect(judge(recording(steadyTimes(61, 1000 / 60), null)).status).toBe('unjudged');
  });
});

describe('judge latency', () => {
  it('passes arrow keys with a p95 under 50 ms', () => {
    const verdict = judge(latency('arrow', Array.from({ length: 40 }, (_, index) => 10 + index)));
    expect(verdict).toEqual({
      threshold: 'Arrow key to the new highlight',
      status: 'pass',
      reasons: [{ passed: true, text: '95th percentile 47 ms over 40 samples; must be under 50 ms.' }],
    });
  });

  it('fails arrow keys with a p95 of 50 ms or more', () => {
    expect(judge(latency('arrow', Array<number>(20).fill(50))).status).toBe('fail');
  });

  it('judges Ctrl+A, filtering and opening a folder', () => {
    expect(judge(latency('select-all', [80, 90, 99])).status).toBe('pass');
    expect(judge(latency('select-all', [80, 90, 140])).status).toBe('fail');
    expect(judge(latency('filter', [60, 120])).status).toBe('fail');
    expect(judge(latency('open-folder', [250])).status).toBe('pass');
    expect(judge(latency('open-folder', [310])).status).toBe('fail');
  });

  it('notes that a few arrow samples are judged by the slowest', () => {
    const notes = judge(latency('arrow', [25])).reasons.filter((reason) => reason.passed === null);
    expect(notes).toHaveLength(1);
  });

  it('judges Ctrl+A, the filter and opening a folder by their slowest sample', () => {
    const fast = Array.from({ length: 40 }, () => 20);
    expect(judge(latency('select-all', [...fast, 120])).status).toBe('fail');
    expect(judge(latency('filter', [...fast, 99])).status).toBe('pass');
    expect(judge(latency('open-folder', [...fast, 301])).status).toBe('fail');
    expect(judge(latency('arrow', [...fast, 120])).status).toBe('pass');
  });

  it("doesn't judge a kind without a threshold, or a kind without samples", () => {
    expect(judge(latency('sort', [500])).status).toBe('unjudged');
    expect(judge(latency('arrow', [])).status).toBe('unjudged');
  });
});

describe('judge memory', () => {
  it('records it without judging', () => {
    const available = judge({
      type: 'memory',
      available: true,
      at: 0,
      usedHeapBytes: 50 * 1_048_576,
      totalHeapBytes: 64 * 1_048_576,
      heapLimitBytes: 4096 * 1_048_576,
    });
    expect(available.status).toBe('unjudged');
    expect(available.reasons[0]?.text).toBe('JavaScript heap 50.0 MB used of 64.0 MB; recorded only.');

    const unavailable = judge({ type: 'memory', available: false, reason: MEMORY_UNAVAILABLE });
    expect(unavailable.status).toBe('unjudged');
    expect(unavailable.reasons[0]?.text).toContain('Rust side');
  });
});

describe('ms and percent', () => {
  it('format with up to two and one decimals', () => {
    expect(ms(16.7)).toBe('16.7 ms');
    expect(ms(1000 / 60)).toBe('16.67 ms');
    expect(ms(50)).toBe('50 ms');
    expect(percent(0.95)).toBe('95%');
    expect(percent(0.9567)).toBe('95.7%');
  });
});
