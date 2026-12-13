// The webview's JavaScript heap, from performance.memory where the engine
// has it. WebKit doesn't, so in Phyle's window this reports that it's
// unavailable; the process's resident memory is read on the Rust side.

/** The non-standard performance.memory that Chromium-based engines have. */
interface HeapMemory {
  readonly usedJSHeapSize: number;
  readonly totalJSHeapSize: number;
  readonly jsHeapSizeLimit: number;
}

export type MemoryReading =
  | {
      readonly type: 'memory';
      readonly available: true;
      /** When it was read, on the performance.now() clock. */
      readonly at: number;
      readonly usedHeapBytes: number;
      readonly totalHeapBytes: number;
      readonly heapLimitBytes: number;
    }
  | {
      readonly type: 'memory';
      readonly available: false;
      readonly reason: string;
    };

export const MEMORY_UNAVAILABLE =
  "This webview doesn't report its JavaScript heap (performance.memory). " +
  "The process's resident memory (RSS) is read separately on the Rust side.";

function isHeapMemory(value: unknown): value is HeapMemory {
  if (typeof value !== 'object' || value === null) {
    return false;
  }
  const memory = value as Record<string, unknown>;
  return (
    typeof memory.usedJSHeapSize === 'number' &&
    typeof memory.totalJSHeapSize === 'number' &&
    typeof memory.jsHeapSizeLimit === 'number'
  );
}

/** Reads the heap from `source`, the page's `performance` unless another is given. */
export function readMemory(source: Performance | undefined = globalThis.performance): MemoryReading {
  const memory: unknown = source === undefined ? undefined : (source as Performance & { memory?: unknown }).memory;
  if (source === undefined || !isHeapMemory(memory)) {
    return { type: 'memory', available: false, reason: MEMORY_UNAVAILABLE };
  }
  return {
    type: 'memory',
    available: true,
    at: source.now(),
    usedHeapBytes: memory.usedJSHeapSize,
    totalHeapBytes: memory.totalJSHeapSize,
    heapLimitBytes: memory.jsHeapSizeLimit,
  };
}
