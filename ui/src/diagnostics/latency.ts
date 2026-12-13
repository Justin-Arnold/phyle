// Input-to-paint latency: the time from an input, such as a key press, to the
// paint of the frame that shows its result, and spans such as a listing
// arriving to its first paint. Samples are kept per kind and summarised.
//
// "Painted" is approximated as a task posted from the next frame's
// requestAnimationFrame callback, which runs once that frame's rendering
// update is done. The compositor shows the frame at the following refresh,
// which this can't see.

import { percentile } from './frames';

/** The kinds the approved thresholds judge. Any other name is recorded too. */
export type KnownLatencyKind = 'arrow' | 'select-all' | 'filter' | 'open-folder';

// `string & {}` keeps the known names suggested while allowing others.
export type LatencyKind = KnownLatencyKind | (string & {});

/** The clock and frame scheduler latency is measured on. */
export interface LatencyClock {
  now(): number;
  /** Calls back at the start of the next frame. */
  requestFrame(callback: () => void): void;
  /** Calls back in a new task, after the current one and its rendering. */
  postTask(callback: () => void): void;
}

export interface LatencySample {
  readonly kind: LatencyKind;
  /** When the input happened or the span started, on the performance.now() clock. */
  readonly startedAt: number;
  /** When the frame after the change had been painted. */
  readonly paintedAt: number;
  readonly durationMs: number;
}

export interface LatencyKindSummary {
  readonly type: 'latency';
  readonly kind: LatencyKind;
  readonly count: number;
  readonly p50Ms: number;
  readonly p95Ms: number;
  readonly maxMs: number;
}

export interface LatencyRecorder {
  /**
   * Notes an input of `kind`: at the event's timeStamp when an event is
   * given, otherwise now. A later input of the same kind replaces one that
   * hasn't been painted yet.
   */
  markInput(kind: LatencyKind, event?: { readonly timeStamp: number }): void;
  /** Forgets an input of `kind` that changed nothing, so no later paint is matched to it. */
  cancelInput(kind: LatencyKind): void;
  /**
   * Called by the code that applied the change for an input of `kind`, once
   * it has. Takes the input noted by markInput, waits for the next paint and
   * records the sample; null when no input of that kind was waiting.
   */
  markPainted(kind: LatencyKind): Promise<LatencySample | null>;
  /** Waits for the next paint and records the time since `start`, a performance.now() timestamp. */
  measureSpan(kind: LatencyKind, start: number): Promise<LatencySample>;
  /** p50, p95 and max for each kind with samples, in the order the kinds were first seen. */
  latencySummary(): LatencyKindSummary[];
  /** The samples of `kind`, or of every kind, oldest first. */
  latencySamples(kind?: LatencyKind): LatencySample[];
  /** Forgets every sample and every input waiting to be painted. */
  clearLatency(): void;
}

/** The samples kept for each kind; the oldest go first. */
export const SAMPLES_PER_KIND = 5000;

/** Summarises the samples of one kind. */
export function summariseLatency(kind: LatencyKind, samples: readonly LatencySample[]): LatencyKindSummary {
  const sorted = samples.map((sample) => sample.durationMs).sort((a, b) => a - b);
  return {
    type: 'latency',
    kind,
    count: sorted.length,
    p50Ms: percentile(sorted, 0.5),
    p95Ms: percentile(sorted, 0.95),
    maxMs: sorted[sorted.length - 1] ?? 0,
  };
}

/**
 * The time an event happened, when its timeStamp is on the performance.now()
 * clock: positive and not after now. Otherwise null, and now is used.
 */
function eventTime(event: { readonly timeStamp: number } | undefined, now: number): number | null {
  const stamp = event?.timeStamp;
  if (stamp === undefined || !Number.isFinite(stamp) || stamp <= 0 || stamp > now + 1) {
    return null;
  }
  return stamp;
}

/** A latency recorder on `clock`. */
export function createLatencyRecorder(clock: LatencyClock): LatencyRecorder {
  const pending = new Map<LatencyKind, number>();
  const samples = new Map<LatencyKind, LatencySample[]>();

  function afterNextPaint(): Promise<number> {
    return new Promise((resolve) => {
      clock.requestFrame(() => {
        clock.postTask(() => resolve(clock.now()));
      });
    });
  }

  function record(kind: LatencyKind, startedAt: number, paintedAt: number): LatencySample {
    const sample: LatencySample = {
      kind,
      startedAt,
      paintedAt,
      durationMs: Math.round((paintedAt - startedAt) * 1000) / 1000,
    };
    let list = samples.get(kind);
    if (list === undefined) {
      list = [];
      samples.set(kind, list);
    }
    list.push(sample);
    if (list.length > SAMPLES_PER_KIND) {
      list.splice(0, list.length - SAMPLES_PER_KIND);
    }
    return sample;
  }

  return {
    markInput(kind, event) {
      const now = clock.now();
      pending.set(kind, eventTime(event, now) ?? now);
    },

    cancelInput(kind) {
      pending.delete(kind);
    },

    async markPainted(kind) {
      // The input is taken now, so a later input waits for its own paint.
      const startedAt = pending.get(kind);
      if (startedAt === undefined) {
        return null;
      }
      pending.delete(kind);
      const paintedAt = await afterNextPaint();
      return record(kind, startedAt, paintedAt);
    },

    async measureSpan(kind, start) {
      const paintedAt = await afterNextPaint();
      return record(kind, start, paintedAt);
    },

    latencySummary() {
      return [...samples].map(([kind, list]) => summariseLatency(kind, list));
    },

    latencySamples(kind) {
      if (kind !== undefined) {
        return [...(samples.get(kind) ?? [])];
      }
      return [...samples.values()].flat();
    },

    clearLatency() {
      pending.clear();
      samples.clear();
    },
  };
}

/**
 * Runs `callback` in a new task. A MessageChannel post runs as soon as the
 * current task and its rendering are done; setTimeout(0) is the fallback.
 */
function postBrowserTask(callback: () => void): void {
  if (typeof MessageChannel === 'undefined') {
    setTimeout(callback, 0);
    return;
  }
  const channel = new MessageChannel();
  channel.port1.onmessage = () => {
    channel.port1.close();
    callback();
  };
  channel.port2.postMessage(null);
}

let sharedRecorder: LatencyRecorder | null = null;

/** The app's latency recorder, on the window's clock and requestAnimationFrame. */
export function latencyRecorder(): LatencyRecorder {
  sharedRecorder ??= createLatencyRecorder({
    now: () => performance.now(),
    requestFrame: (callback) => {
      requestAnimationFrame(() => callback());
    },
    postTask: postBrowserTask,
  });
  return sharedRecorder;
}

/** Notes an input on the app's recorder; see LatencyRecorder.markInput. */
export function markInput(kind: LatencyKind, event?: { readonly timeStamp: number }): void {
  latencyRecorder().markInput(kind, event);
}

/** Forgets a waiting input on the app's recorder; see LatencyRecorder.cancelInput. */
export function cancelInput(kind: LatencyKind): void {
  latencyRecorder().cancelInput(kind);
}

/** Records the input's latency on the app's recorder; see LatencyRecorder.markPainted. */
export function markPainted(kind: LatencyKind): Promise<LatencySample | null> {
  return latencyRecorder().markPainted(kind);
}

/** Records a span on the app's recorder; see LatencyRecorder.measureSpan. */
export function measureSpan(kind: LatencyKind, start: number): Promise<LatencySample> {
  return latencyRecorder().measureSpan(kind, start);
}

/** The app's latency per kind; see LatencyRecorder.latencySummary. */
export function latencySummary(): LatencyKindSummary[] {
  return latencyRecorder().latencySummary();
}

/** The app's latency samples; see LatencyRecorder.latencySamples. */
export function latencySamples(kind?: LatencyKind): LatencySample[] {
  return latencyRecorder().latencySamples(kind);
}

/** Forgets the app's latency samples; see LatencyRecorder.clearLatency. */
export function clearLatency(): void {
  latencyRecorder().clearLatency();
}
