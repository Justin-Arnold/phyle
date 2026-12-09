// The approved rendering thresholds as data, and judge(), which checks a
// summary against them and says why it passed or failed.

import { shareUnder, type FrameSummary, type RefreshRate } from './frames';
import type { KnownLatencyKind, LatencyKindSummary } from './latency';
import type { MemoryReading } from './memory';

/** The scrolling thresholds at one refresh rate. A limit left out isn't checked. */
export interface ScrollThreshold {
  readonly name: string;
  readonly refreshHz: number;
  /** One frame at this rate: the budget a recording's shareUnderBudget uses. */
  readonly budgetMs: number;
  /** The share of frames, 0 to 1, that must take less than budgetMs. */
  readonly minShareUnderBudget?: number;
  /** No frame may take longer. */
  readonly maxFrameMs?: number;
  readonly maxMedianMs?: number;
  readonly maxP95Ms?: number;
}

/** The latency threshold for one kind of input or span. */
export interface LatencyThreshold {
  readonly kind: KnownLatencyKind;
  readonly name: string;
  /**
   * Which samples must be under `limitMs`: the 95th percentile, or every one
   * (the slowest). The arrow key was approved at the 95th percentile; the
   * others as plain limits.
   */
  readonly rule: 'p95' | 'max';
  readonly limitMs: number;
}

/**
 * Scrolling a 50,000-item list. The same thresholds apply while a job sends
 * 30 updates a second; those recordings are labelled SCROLL_WITH_JOB_LABEL.
 */
export const scrollThresholds: readonly ScrollThreshold[] = [
  {
    name: 'Scrolling at 60 Hz',
    refreshHz: 60,
    budgetMs: 16.7,
    minShareUnderBudget: 0.95,
    maxFrameMs: 50,
  },
  {
    name: 'Scrolling at 160 Hz',
    refreshHz: 160,
    budgetMs: 6.25,
    maxMedianMs: 6.25,
    maxP95Ms: 12.5,
  },
];

/** Latency to the screen, and opening a folder. */
export const latencyThresholds: readonly LatencyThreshold[] = [
  { kind: 'arrow', name: 'Arrow key to the new highlight', rule: 'p95', limitMs: 50 },
  { kind: 'select-all', name: 'Ctrl+A on 50,000 items', rule: 'max', limitMs: 100 },
  { kind: 'filter', name: 'Filter keystroke to the result', rule: 'max', limitMs: 100 },
  { kind: 'open-folder', name: '50,000-item listing to first paint', rule: 'max', limitMs: 300 },
];

/** Memory has no threshold; it is recorded only. */
export const memoryThreshold = { name: 'Memory', recordedOnly: true } as const;

export const SCROLL_LABEL = 'scroll';
export const SCROLL_WITH_JOB_LABEL = 'scroll-with-job';

/** One line of a verdict: a check that passed or failed, or a note when `passed` is null. */
export interface Reason {
  readonly passed: boolean | null;
  readonly text: string;
}

export interface Verdict {
  /** The threshold judged against. */
  readonly threshold: string;
  /** `unjudged` when no threshold applies or there's nothing to judge yet. */
  readonly status: 'pass' | 'fail' | 'unjudged';
  readonly reasons: readonly Reason[];
}

/** What judge() accepts. */
export type Judgeable = FrameSummary | LatencyKindSummary | MemoryReading;

/** The scrolling thresholds for `rate`, or null when there are none for it. */
export function scrollThresholdFor(rate: RefreshRate | null): ScrollThreshold | null {
  if (rate === null) {
    return null;
  }
  return scrollThresholds.find((threshold) => threshold.refreshHz === rate.nominalHz) ?? null;
}

/** The latency threshold for `kind`, or null when it's recorded only. */
export function latencyThresholdFor(kind: string): LatencyThreshold | null {
  return latencyThresholds.find((threshold) => threshold.kind === kind) ?? null;
}

/** Checks `summary` against its threshold. */
export function judge(summary: Judgeable): Verdict {
  switch (summary.type) {
    case 'frames':
      return judgeFrames(summary);
    case 'latency':
      return judgeLatency(summary);
    case 'memory':
      return judgeMemory(summary);
  }
}

function judgeFrames(summary: FrameSummary): Verdict {
  const rate = summary.refreshRate;
  const threshold = scrollThresholdFor(rate);
  if (threshold === null) {
    const rates = scrollThresholds.map((each) => `${each.refreshHz} Hz`).join(' and ');
    const text =
      rate === null
        ? `The refresh rate wasn't measured, so no scrolling threshold applies; there are thresholds for ${rates}.`
        : `No scrolling threshold for ${rate.nominalHz ?? rate.measuredHz} Hz; there are thresholds for ${rates}.`;
    return { threshold: 'Scrolling', status: 'unjudged', reasons: [{ passed: null, text }] };
  }

  if (summary.count === 0) {
    return { threshold: threshold.name, status: 'fail', reasons: [{ passed: false, text: 'No frames were recorded.' }] };
  }

  // Frame limits allow for the clock's rounding; see FrameSummary.allowanceMs.
  const allowance = summary.allowanceMs;
  const reasons: Reason[] = [];

  if (threshold.minShareUnderBudget !== undefined) {
    const share = shareUnder(summary.intervals, threshold.budgetMs, allowance);
    reasons.push({
      passed: share >= threshold.minShareUnderBudget,
      text: `${percent(share)} of frames under ${ms(threshold.budgetMs)}; needs ${percent(threshold.minShareUnderBudget)}.`,
    });
  }

  if (threshold.maxFrameMs !== undefined) {
    const limit = threshold.maxFrameMs;
    const over = summary.intervals.filter((interval) => interval > limit + allowance).length;
    reasons.push({
      passed: over === 0,
      text:
        over === 0
          ? `No frame over ${ms(limit)}; the longest took ${ms(summary.maxMs)}.`
          : `${over} ${over === 1 ? 'frame' : 'frames'} over ${ms(limit)}; the longest took ${ms(summary.maxMs)}.`,
    });
  }

  if (threshold.maxMedianMs !== undefined) {
    reasons.push({
      passed: summary.medianMs <= threshold.maxMedianMs + allowance,
      text: `Median frame ${ms(summary.medianMs)}; must be under ${ms(threshold.maxMedianMs)}.`,
    });
  }

  if (threshold.maxP95Ms !== undefined) {
    reasons.push({
      passed: summary.p95Ms <= threshold.maxP95Ms + allowance,
      text: `95th percentile ${ms(summary.p95Ms)}; must be under ${ms(threshold.maxP95Ms)}.`,
    });
  }

  reasons.push({
    passed: null,
    text: `Each limit allows ${ms(allowance)} more for the clock (its step is ${ms(summary.timerResolutionMs)}).`,
  });

  return { threshold: threshold.name, status: statusOf(reasons), reasons };
}

function judgeLatency(summary: LatencyKindSummary): Verdict {
  const threshold = latencyThresholdFor(summary.kind);
  if (threshold === null) {
    return {
      threshold: summary.kind,
      status: 'unjudged',
      reasons: [{ passed: null, text: `No threshold for "${summary.kind}"; it is recorded only.` }],
    };
  }

  if (summary.count === 0) {
    return { threshold: threshold.name, status: 'unjudged', reasons: [{ passed: null, text: 'No samples yet.' }] };
  }

  const samples = `${summary.count} ${summary.count === 1 ? 'sample' : 'samples'}`;
  const reasons: Reason[] =
    threshold.rule === 'p95'
      ? [
          {
            passed: summary.p95Ms < threshold.limitMs,
            text: `95th percentile ${ms(summary.p95Ms)} over ${samples}; must be under ${ms(threshold.limitMs)}.`,
          },
        ]
      : [
          {
            passed: summary.maxMs < threshold.limitMs,
            text: `Slowest ${ms(summary.maxMs)} over ${samples}; every one must be under ${ms(threshold.limitMs)}.`,
          },
        ];
  if (threshold.rule === 'p95' && summary.count < 20) {
    reasons.push({ passed: null, text: 'With fewer than 20 samples, the 95th percentile is the slowest one.' });
  }

  return { threshold: threshold.name, status: statusOf(reasons), reasons };
}

function judgeMemory(reading: MemoryReading): Verdict {
  const text = reading.available
    ? `JavaScript heap ${megabytes(reading.usedHeapBytes)} used of ${megabytes(reading.totalHeapBytes)}; recorded only.`
    : `Recorded only. ${reading.reason}`;
  return { threshold: memoryThreshold.name, status: 'unjudged', reasons: [{ passed: null, text }] };
}

function statusOf(reasons: readonly Reason[]): 'pass' | 'fail' {
  return reasons.some((reason) => reason.passed === false) ? 'fail' : 'pass';
}

/** `value` in ms with up to two decimals: 16.7 ms, 6.25 ms, 50 ms. */
export function ms(value: number): string {
  return `${Number(value.toFixed(2))} ms`;
}

/** A share from 0 to 1 as a percentage with one decimal. */
export function percent(share: number): string {
  return `${Number((share * 100).toFixed(1))}%`;
}

function megabytes(bytes: number): string {
  return `${(bytes / 1_048_576).toFixed(1)} MB`;
}
