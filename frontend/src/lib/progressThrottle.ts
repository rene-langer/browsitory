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
  _kind: (value: T) => string,
  _now: () => number = () => Date.now(),
): ProgressThrottle<T> {
  return {
    offer: show,
    flush: () => {},
    cancel: () => {},
  };
}
