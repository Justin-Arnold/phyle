<script setup vapor lang="ts">
// A small panel, toggled with Ctrl+Shift+D, that measures rendering inside
// Phyle's window: the live frame rate, frame recordings judged against the
// approved thresholds, input-to-paint latency and memory. Its own display
// stays still while a recording runs, so it doesn't add work to what it
// measures.
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue';
import {
  SCROLL_TEST_DURATION_MS,
  frameMeter,
  runScrollTest,
  type FrameSummary,
  type RefreshRate,
} from './frames';
import { clearLatency, latencySamples, latencySummary, type LatencyKindSummary } from './latency';
import { readMemory, type MemoryReading } from './memory';
import {
  SCROLL_LABEL,
  SCROLL_WITH_JOB_LABEL,
  judge,
  ms,
  percent,
  scrollThresholdFor,
  type Verdict,
} from './thresholds';

const props = defineProps<{
  /** The element the scroll test scrolls. */
  scrollTarget?: HTMLElement | null;
  /** Called when the scroll test starts, for the element to scroll; wins over scrollTarget. */
  getScrollTarget?: () => HTMLElement | null | undefined;
}>();

const meter = frameMeter();

const open = ref(false);
const fps = ref<number | null>(null);
const refreshRate = shallowRef<RefreshRate | null>(meter.refreshRate());
const detecting = ref(false);
/** What is recording: a recording started by hand, the scroll test, or nothing. */
const running = ref<'recording' | 'test' | null>(meter.isRecording() ? 'recording' : null);
const withJob = ref(false);
const recordings = shallowRef<FrameSummary[]>([]);
const latency = shallowRef<LatencyKindSummary[]>([]);
const memory = shallowRef<MemoryReading>(readMemory());
const notice = ref<string | null>(null);
const fallbackJson = ref<string | null>(null);

let stopWatching: (() => void) | null = null;
let poll: ReturnType<typeof setInterval> | null = null;
let detection: Promise<void> | null = null;
let testAbort: AbortController | null = null;

const label = computed(() => (withJob.value ? SCROLL_WITH_JOB_LABEL : SCROLL_LABEL));

const fpsText = computed(() => (fps.value === null ? '– fps' : `${Math.round(fps.value)} fps`));

const rateText = computed(() => {
  if (detecting.value) {
    return 'measuring Hz';
  }
  const rate = refreshRate.value;
  if (rate === null) {
    return '? Hz';
  }
  // The measurement shows too when it is more than 1% off the nominal rate.
  const off = rate.nominalHz !== null && Math.abs(rate.measuredHz - rate.nominalHz) > rate.nominalHz * 0.01;
  const hz = rate.nominalHz === null ? `${rate.measuredHz} Hz` : `${rate.nominalHz} Hz${off ? ` (${rate.measuredHz})` : ''}`;
  return scrollThresholdFor(rate) === null ? `${hz}, no threshold` : hz;
});

/** The last recording, its figures and its verdict. */
const lastResult = computed(() => {
  const summary = recordings.value.at(-1);
  if (summary === undefined) {
    return null;
  }
  const stats = [
    { name: 'frames', value: String(summary.count) },
    { name: 'median', value: ms(summary.medianMs) },
    { name: 'p95', value: ms(summary.p95Ms) },
    { name: 'p99', value: ms(summary.p99Ms) },
    { name: 'max', value: ms(summary.maxMs) },
    { name: `< ${ms(summary.budgetMs)}`, value: percent(summary.shareUnderBudget) },
    { name: `> ${ms(summary.longFrameMs)}`, value: String(summary.longFrames.length) },
    { name: 'length', value: `${(summary.durationMs / 1000).toFixed(1)} s` },
  ];
  return { summary, stats, verdict: judge(summary) };
});

const latencyRows = computed(() =>
  latency.value.map((summary) => ({
    summary,
    verdict: judge(summary),
  })),
);

const memoryText = computed(() =>
  memory.value.available
    ? `JS heap ${(memory.value.usedHeapBytes / 1_048_576).toFixed(1)} MB of ${(memory.value.totalHeapBytes / 1_048_576).toFixed(1)} MB`
    : memory.value.reason,
);

function reasonsText(verdict: Verdict): string {
  return verdict.reasons.map((reason) => reason.text).join('\n');
}

/** Reads the live figures, except while recording. */
function refresh(): void {
  if (meter.isRecording()) {
    return;
  }
  fps.value = meter.liveFps();
  latency.value = latencySummary();
  memory.value = readMemory();
}

/** Measures the refresh rate over idle frames; a measurement under way is shared. */
function detect(): Promise<void> {
  if (detection !== null) {
    return detection;
  }
  if (meter.isRecording()) {
    return Promise.resolve();
  }
  detecting.value = true;
  detection = meter
    .detectRefreshRate()
    .then((rate) => {
      refreshRate.value = rate ?? meter.refreshRate();
    })
    .finally(() => {
      detecting.value = false;
      detection = null;
    });
  return detection;
}

function show(): void {
  open.value = true;
  stopWatching ??= meter.watch();
  poll ??= setInterval(refresh, 500);
  refresh();
  void detect();
}

function hide(): void {
  open.value = false;
  stopWatching?.();
  stopWatching = null;
  if (poll !== null) {
    clearInterval(poll);
    poll = null;
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (event.ctrlKey && event.shiftKey && !event.altKey && !event.metaKey && event.key.toLowerCase() === 'd') {
    event.preventDefault();
    event.stopPropagation();
    if (open.value) {
      hide();
    } else {
      show();
    }
  }
}

/** The frame budget of the thresholds for the measured refresh rate. */
function budget(): number | undefined {
  return scrollThresholdFor(meter.refreshRate())?.budgetMs;
}

function keep(summary: FrameSummary): void {
  recordings.value = [...recordings.value, summary];
  refresh();
}

function toggleRecording(): void {
  if (running.value === 'recording') {
    const summary = meter.stopRecording();
    running.value = null;
    if (summary !== null) {
      keep(summary);
    }
    return;
  }
  if (running.value !== null) {
    return;
  }
  notice.value = null;
  meter.startRecording(label.value, { budgetMs: budget() });
  running.value = 'recording';
}

function scrollElement(): HTMLElement | null {
  return props.getScrollTarget?.() ?? props.scrollTarget ?? null;
}

async function toggleTest(): Promise<void> {
  if (running.value === 'test') {
    testAbort?.abort();
    return;
  }
  if (running.value !== null) {
    return;
  }

  const element = scrollElement();
  if (element === null) {
    notice.value = 'No element to scroll: give the overlay scrollTarget or getScrollTarget.';
    return;
  }
  if (element.scrollHeight <= element.clientHeight) {
    notice.value = "The element to scroll doesn't scroll: its content fits.";
    return;
  }

  notice.value = null;
  running.value = 'test';
  const abort = new AbortController();
  testAbort = abort;
  try {
    // Measured again, as the window may have moved to another display.
    await detect();
    if (!abort.signal.aborted) {
      keep(await runScrollTest(meter, element, { label: label.value, budgetMs: budget(), signal: abort.signal }));
    }
  } finally {
    running.value = null;
    testAbort = null;
  }
}

function results(): unknown {
  const reading = readMemory();
  return {
    copiedAt: new Date().toISOString(),
    userAgent: navigator.userAgent,
    refreshRate: meter.refreshRate(),
    timerResolutionMs: meter.timerResolution(),
    recordings: recordings.value.map((summary) => ({ summary, verdict: judge(summary) })),
    latency: latencySummary().map((summary) => ({ summary, verdict: judge(summary) })),
    latencySamples: latencySamples(),
    memory: { reading, verdict: judge(reading) },
  };
}

async function copy(): Promise<void> {
  const json = JSON.stringify(results(), null, 2);
  try {
    await navigator.clipboard.writeText(json);
    fallbackJson.value = null;
    notice.value = 'Copied the results as JSON.';
  } catch {
    fallbackJson.value = json;
    notice.value = "Couldn't copy to the clipboard; the JSON is below.";
  }
}

function clear(): void {
  recordings.value = [];
  clearLatency();
  fallbackJson.value = null;
  notice.value = null;
  refresh();
}

onMounted(() => {
  // In the capture phase, so a pane that stops the key press can't hide it.
  window.addEventListener('keydown', onKeydown, { capture: true });
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown, { capture: true });
  testAbort?.abort();
  if (running.value === 'recording') {
    meter.stopRecording();
  }
  hide();
});

const testSeconds = SCROLL_TEST_DURATION_MS / 1000;
</script>

<template>
  <div
    v-if="open"
    class="pointer-events-none fixed inset-3 z-(--layer-toast) flex items-end justify-end"
  >
    <aside
      class="pointer-events-auto flex max-h-full w-80 flex-col gap-3 overflow-auto rounded-lg border border-line bg-overlay p-3 text-xs text-fg shadow-overlay"
      aria-label="Timing"
    >
      <header class="flex items-center gap-2">
        <span class="text-sm font-semibold">Timing</span>
        <span class="flex-1 font-mono text-fg-muted tabular-nums">{{ fpsText }}</span>
        <button
          type="button"
          class="rounded-sm px-1 font-mono text-fg-muted tabular-nums hover:bg-elevated hover:text-fg disabled:opacity-50"
          title="Measure the refresh rate again"
          :disabled="running !== null || detecting"
          @click="detect"
        >
          {{ rateText }}
        </button>
        <button
          type="button"
          class="rounded-sm px-1 text-fg-muted hover:bg-elevated hover:text-fg"
          aria-label="Close"
          title="Close (Ctrl+Shift+D)"
          @click="hide"
        >
          ×
        </button>
      </header>

      <div class="flex flex-wrap gap-2">
        <button
          type="button"
          class="rounded-md bg-accent px-2 py-1 font-medium text-on-accent disabled:opacity-50"
          :disabled="running === 'test'"
          @click="toggleRecording"
        >
          {{ running === 'recording' ? 'Stop recording' : 'Record scroll' }}
        </button>
        <button
          type="button"
          class="rounded-md border border-line bg-surface px-2 py-1 hover:bg-elevated disabled:opacity-50"
          :disabled="running === 'recording'"
          @click="toggleTest"
        >
          {{ running === 'test' ? 'Stop test' : `Scroll test (${testSeconds} s)` }}
        </button>
        <button
          type="button"
          class="rounded-md border border-line bg-surface px-2 py-1 hover:bg-elevated"
          @click="copy"
        >
          Copy JSON
        </button>
        <button
          type="button"
          class="rounded-md border border-line bg-surface px-2 py-1 hover:bg-elevated disabled:opacity-50"
          :disabled="running !== null"
          @click="clear"
        >
          Clear
        </button>
      </div>

      <label class="flex items-center gap-2 text-fg-muted">
        <input
          v-model="withJob"
          type="checkbox"
          :disabled="running !== null"
        >
        A job is sending 30 updates a second
      </label>

      <p
        v-if="running !== null"
        class="text-info"
      >
        {{ running === 'test' ? 'Scrolling.' : 'Recording.' }} The results show when it stops.
      </p>

      <section
        v-if="lastResult !== null"
        class="flex flex-col gap-2"
      >
        <div class="flex items-center justify-between gap-2">
          <span class="font-medium">{{ lastResult.summary.label }} · {{ lastResult.verdict.threshold }}</span>
          <span
            class="font-semibold uppercase"
            :class="{
              'text-success': lastResult.verdict.status === 'pass',
              'text-danger': lastResult.verdict.status === 'fail',
              'text-fg-muted': lastResult.verdict.status === 'unjudged',
            }"
          >
            {{ lastResult.verdict.status }}
          </span>
        </div>
        <dl class="grid grid-cols-4 gap-2">
          <div
            v-for="stat in lastResult.stats"
            :key="stat.name"
            class="flex flex-col"
          >
            <dt class="text-fg-faint">
              {{ stat.name }}
            </dt>
            <dd class="font-mono tabular-nums">
              {{ stat.value }}
            </dd>
          </div>
        </dl>
        <ul class="flex flex-col gap-1">
          <li
            v-for="(reason, index) in lastResult.verdict.reasons"
            :key="index"
            :class="{
              'text-success': reason.passed === true,
              'text-danger': reason.passed === false,
              'text-fg-faint': reason.passed === null,
            }"
          >
            {{ reason.text }}
          </li>
        </ul>
      </section>

      <section class="flex flex-col gap-1">
        <h3 class="font-medium">
          Latency (ms)
        </h3>
        <p
          v-if="latencyRows.length === 0"
          class="text-fg-faint"
        >
          No samples yet.
        </p>
        <table
          v-else
          class="w-full font-mono tabular-nums"
        >
          <thead class="text-fg-faint">
            <tr>
              <th class="text-left font-normal">
                kind
              </th>
              <th class="text-right font-normal">
                n
              </th>
              <th class="text-right font-normal">
                p50
              </th>
              <th class="text-right font-normal">
                p95
              </th>
              <th class="text-right font-normal">
                max
              </th>
              <th />
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="row in latencyRows"
              :key="row.summary.kind"
              :title="reasonsText(row.verdict)"
            >
              <td class="text-left">
                {{ row.summary.kind }}
              </td>
              <td class="text-right">
                {{ row.summary.count }}
              </td>
              <td class="text-right">
                {{ row.summary.p50Ms.toFixed(1) }}
              </td>
              <td class="text-right">
                {{ row.summary.p95Ms.toFixed(1) }}
              </td>
              <td class="text-right">
                {{ row.summary.maxMs.toFixed(1) }}
              </td>
              <td
                class="pl-2 text-right"
                :class="{
                  'text-success': row.verdict.status === 'pass',
                  'text-danger': row.verdict.status === 'fail',
                  'text-fg-faint': row.verdict.status === 'unjudged',
                }"
              >
                {{ row.verdict.status === 'unjudged' ? '–' : row.verdict.status }}
              </td>
            </tr>
          </tbody>
        </table>
      </section>

      <section class="flex flex-col gap-1">
        <h3 class="font-medium">
          Memory
        </h3>
        <p class="text-fg-muted">
          {{ memoryText }}
        </p>
      </section>

      <p
        v-if="notice !== null"
        class="text-fg-muted"
      >
        {{ notice }}
      </p>
      <pre
        v-if="fallbackJson !== null"
        class="max-h-48 overflow-auto rounded-md bg-bg p-2 font-mono break-all whitespace-pre-wrap select-text"
      >{{ fallbackJson }}</pre>
    </aside>
  </div>
</template>
