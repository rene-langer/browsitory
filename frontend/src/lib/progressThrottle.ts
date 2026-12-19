/**
 * Progress shown at a bounded rate (#1496). Each transfer progress event arrives as its own IPC
 * task, so React renders once per event; within one kind (a transfer's phase) at most one value
 * is shown per interval, the latest, while a value of a new kind is shown at once.
 */

/** How often progress of one kind is shown at most. */
export const PROGRESS_INTERVAL_MS = 100;

export interface ProgressThrottle<T> {
  /** Shows `value` now, or the latest value once the interval is up. */
  offer(value: T): void;
  /** Shows the value held back, if any, now. */
  flush(): void;
  /** Drops the value held back. */
  cancel(): void;
}

export function progressThrottle<T>(
  show: (value: T) => void,
  kind: (value: T) => string,
  now: () => number = () => Date.now(),
): ProgressThrottle<T> {
  let shownAt: number | null = null;
  let lastKind: string | null = null;
  let held: { value: T } | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const cancel = () => {
    held = null;
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
  const showNow = (value: T) => {
    cancel();
    shownAt = now();
    show(value);
  };
  const flush = () => {
    if (held !== null) showNow(held.value);
  };

  return {
    offer(value) {
      const valueKind = kind(value);
      const newKind = valueKind !== lastKind;
      lastKind = valueKind;
      if (newKind) {
        flush();
        showNow(value);
        return;
      }
      const wait = shownAt === null ? 0 : shownAt + PROGRESS_INTERVAL_MS - now();
      if (wait <= 0) {
        showNow(value);
        return;
      }
      held = { value };
      timer ??= setTimeout(flush, wait);
    },
    flush,
    cancel,
  };
}
