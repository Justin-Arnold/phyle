import { defineStore } from 'pinia';
import { shallowRef } from 'vue';

export interface Notice {
  readonly text: string;
  readonly action?: { label: string; run: () => void };
  /** An error shows in the danger colour, and stays longer. */
  readonly tone: 'info' | 'error';
}

const INFO_MS = 5_000;
const ERROR_MS = 10_000;

/** One line of news at a time, such as what a drop did or why a rename failed. */
export const useNotices = defineStore('notices', () => {
  const current = shallowRef<Notice | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;

  function pause(): void {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function resume(): void {
    pause();
    if (current.value) {
      timer = setTimeout(clear, current.value.tone === 'error' ? ERROR_MS : INFO_MS);
    }
  }

  function show(text: string, tone: Notice['tone'] = 'info', action?: Notice['action']): void {
    current.value = { text, tone, action };
    resume();
  }

  /** Shows why something failed: "Couldn't rename: …". */
  function failed(what: string, failure: unknown): void {
    const reason = failure instanceof Error ? failure.message : String(failure);
    show(`${what}: ${reason}`, 'error');
  }

  function clear(): void {
    pause();
    current.value = null;
  }

  return { current, show, failed, clear, pause, resume };
});
