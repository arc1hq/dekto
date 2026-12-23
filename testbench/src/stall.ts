/** Busy-waits on the JS thread only; the window must stay live meanwhile. */
export function blockJs(milliseconds: number): void {
  const end = performance.now() + milliseconds;
  while (performance.now() < end) {
    /* Deliberately occupy only the JS thread. */
  }
}
