import { describe, expect, it } from 'vitest';
import {
  SAMPLES_PER_KIND,
  createLatencyRecorder,
  summariseLatency,
  type LatencyClock,
  type LatencySample,
} from './latency';

/** A fake clock, requestAnimationFrame and task queue: frames and tasks run only when the test says. */
function fakeScreen() {
  let time = 0;
  let frameCallbacks: (() => void)[] = [];
  let tasks: (() => void)[] = [];
  const clock: LatencyClock = {
    now: () => time,
    requestFrame(callback) {
      frameCallbacks.push(callback);
    },
    postTask(callback) {
      tasks.push(callback);
    },
  };
  return {
    clock,
    at(now: number) {
      time = now;
    },
    /** Runs the frame callbacks waiting, at `at`. */
    frame(at: number) {
      time = at;
      const frames = frameCallbacks;
      frameCallbacks = [];
      frames.forEach((callback) => callback());
    },
    /** Runs the tasks waiting, at `at`. */
    tasks(at: number) {
      time = at;
      const posted = tasks;
      tasks = [];
      posted.forEach((callback) => callback());
    },
    /** Runs the next frame at `frameAt` and the tasks after it at `paintedAt`. */
    paint(frameAt: number, paintedAt: number) {
      this.frame(frameAt);
      this.tasks(paintedAt);
    },
    waiting: () => frameCallbacks.length + tasks.length,
  };
}

function sample(kind: string, durationMs: number): LatencySample {
  return { kind, startedAt: 0, paintedAt: durationMs, durationMs };
}

describe('markInput and markPainted', () => {
  it('measure from the event to the task after the next frame', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);

    screen.at(105);
    recorder.markInput('arrow', { timeStamp: 100 });
    screen.at(108);
    const painted = recorder.markPainted('arrow');
    screen.paint(116, 121);

    expect(await painted).toEqual({ kind: 'arrow', startedAt: 100, paintedAt: 121, durationMs: 21 });
    expect(recorder.latencySamples('arrow')).toHaveLength(1);
  });

  it('wait for the task after the frame, not the frame itself', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    recorder.markInput('arrow');
    const painted = recorder.markPainted('arrow');
    let settled = false;
    void painted.then(() => {
      settled = true;
    });

    screen.frame(16);
    await Promise.resolve();
    expect(settled).toBe(false);

    screen.tasks(19);
    expect((await painted)?.paintedAt).toBe(19);
    expect(screen.waiting()).toBe(0);
  });

  it('use now when there is no event', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    screen.at(40);
    recorder.markInput('select-all');
    const painted = recorder.markPainted('select-all');
    screen.paint(50, 52);
    expect((await painted)?.durationMs).toBe(12);
  });

  it("use now when the event's timeStamp isn't on the page's clock", async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    screen.at(40);
    // A timestamp since 1970, as old engines gave, and a synthetic event's 0.
    recorder.markInput('arrow', { timeStamp: 1_765_000_000_000 });
    const first = recorder.markPainted('arrow');
    screen.paint(50, 52);
    expect((await first)?.startedAt).toBe(40);

    recorder.markInput('arrow', { timeStamp: 0 });
    const second = recorder.markPainted('arrow');
    screen.paint(60, 61);
    expect((await second)?.startedAt).toBe(52);
  });

  it('give null and record nothing when no input is waiting', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    expect(await recorder.markPainted('arrow')).toBeNull();
    expect(screen.waiting()).toBe(0);
    expect(recorder.latencySummary()).toEqual([]);
  });

  it('measure from the latest input when several came before the change', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    recorder.markInput('filter', { timeStamp: 10 });
    screen.at(30);
    recorder.markInput('filter', { timeStamp: 30 });
    const painted = recorder.markPainted('filter');
    screen.paint(40, 45);
    expect((await painted)?.durationMs).toBe(15);
  });

  it('take the input when called, so the next input waits for its own paint', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    screen.at(10);
    recorder.markInput('arrow', { timeStamp: 10 });
    const first = recorder.markPainted('arrow');
    screen.at(12);
    recorder.markInput('arrow', { timeStamp: 12 });
    const second = recorder.markPainted('arrow');
    screen.paint(16, 18);
    expect((await first)?.durationMs).toBe(8);
    expect((await second)?.durationMs).toBe(6);
  });

  it('forget a cancelled input', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    recorder.markInput('arrow');
    recorder.cancelInput('arrow');
    expect(await recorder.markPainted('arrow')).toBeNull();
  });
});

describe('measureSpan', () => {
  it('measures from the start given to the paint after it', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    screen.at(1000);
    const span = recorder.measureSpan('open-folder', 1000);
    screen.paint(1180, 1184);
    expect(await span).toEqual({ kind: 'open-folder', startedAt: 1000, paintedAt: 1184, durationMs: 184 });
  });
});

describe('summariseLatency', () => {
  it('gives p50, p95 and max', () => {
    const samples = Array.from({ length: 20 }, (_, index) => sample('arrow', (index + 1) * 5));
    expect(summariseLatency('arrow', samples)).toEqual({
      type: 'latency',
      kind: 'arrow',
      count: 20,
      p50Ms: 50,
      p95Ms: 95,
      maxMs: 100,
    });
  });

  it("doesn't depend on the samples' order", () => {
    const samples = [30, 10, 20].map((duration) => sample('filter', duration));
    expect(summariseLatency('filter', samples)).toMatchObject({ p50Ms: 20, maxMs: 30 });
  });

  it('gives zeros for no samples', () => {
    expect(summariseLatency('arrow', [])).toMatchObject({ count: 0, p50Ms: 0, p95Ms: 0, maxMs: 0 });
  });
});

describe('latencySummary', () => {
  it('summarises each kind in the order first seen', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    const spans = [
      recorder.measureSpan('filter', 0),
      recorder.measureSpan('arrow', 10),
      recorder.measureSpan('filter', 5),
    ];
    screen.paint(20, 25);
    await Promise.all(spans);

    const summary = recorder.latencySummary();
    expect(summary.map((each) => [each.kind, each.count])).toEqual([
      ['filter', 2],
      ['arrow', 1],
    ]);
    expect(summary[0]).toMatchObject({ p50Ms: 20, maxMs: 25 });
  });

  it('keeps only the latest samples of each kind', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    const spans = Array.from({ length: SAMPLES_PER_KIND + 1 }, (_, index) =>
      recorder.measureSpan('arrow', index === 0 ? -1000 : 0),
    );
    screen.paint(10, 10);
    await Promise.all(spans);

    const [arrow] = recorder.latencySummary();
    expect(arrow?.count).toBe(SAMPLES_PER_KIND);
    expect(arrow?.maxMs).toBe(10);
  });

  it('is empty after clearing', async () => {
    const screen = fakeScreen();
    const recorder = createLatencyRecorder(screen.clock);
    const span = recorder.measureSpan('arrow', 0);
    screen.paint(10, 12);
    await span;
    recorder.markInput('filter');
    recorder.clearLatency();

    expect(recorder.latencySummary()).toEqual([]);
    expect(recorder.latencySamples()).toEqual([]);
    expect(await recorder.markPainted('filter')).toBeNull();
  });
});
