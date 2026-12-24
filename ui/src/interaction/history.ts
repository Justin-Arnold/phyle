/** Browser mouse buttons, including the MouseEvents Wry sends on Linux. */
export function isHistoryButton(event: MouseEvent): boolean {
  return event.button === 3 || event.button === 4;
}

/** Wry falls back to window.history on release, even outside the panes. */
export function preventWebHistory(event: MouseEvent): void {
  if (isHistoryButton(event)) {
    event.preventDefault();
  }
}
