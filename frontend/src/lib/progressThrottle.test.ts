import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PROGRESS_INTERVAL_MS, progressThrottle } from "./progressThrottle";

interface Step {
  phase: string;
  current: number;
}

describe("progressThrottle", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  function throttle() {
    const shown: Step[] = [];
    const t = progressThrottle<Step>((step) => shown.push(step), (step) => step.phase);
    return { shown, t };
  }

  it("shows the first value at once and only the latest of a burst once the interval is up", () => {
    const { shown, t } = throttle();

    for (let current = 1; current <= 1000; current++) t.offer({ phase: "Receiving", current });

    expect(shown).toEqual([{ phase: "Receiving", current: 1 }]);
    vi.advanceTimersByTime(PROGRESS_INTERVAL_MS);
    expect(shown).toEqual([
      { phase: "Receiving", current: 1 },
      { phase: "Receiving", current: 1000 },
    ]);
    vi.advanceTimersByTime(10 * PROGRESS_INTERVAL_MS);
    expect(shown).toHaveLength(2);
  });

  it("shows a value of another kind at once, after the one held back", () => {
    const { shown, t } = throttle();

    t.offer({ phase: "Receiving", current: 1 });
    t.offer({ phase: "Receiving", current: 2 });
    t.offer({ phase: "Receiving", current: 3 });
    t.offer({ phase: "Updating", current: 0 });

    expect(shown.map((step) => step.current)).toEqual([1, 3, 0]);
    vi.advanceTimersByTime(10 * PROGRESS_INTERVAL_MS);
    expect(shown).toHaveLength(3);
  });

  it("shows a value at once when the interval passed since the last one shown", () => {
    const { shown, t } = throttle();

    t.offer({ phase: "Receiving", current: 1 });
    vi.advanceTimersByTime(PROGRESS_INTERVAL_MS);
    t.offer({ phase: "Receiving", current: 2 });

    expect(shown.map((step) => step.current)).toEqual([1, 2]);
  });

  it("flushes the value held back now and cancels it for good", () => {
    const { shown, t } = throttle();

    t.offer({ phase: "Receiving", current: 1 });
    t.offer({ phase: "Receiving", current: 2 });
    t.flush();
    expect(shown.map((step) => step.current)).toEqual([1, 2]);

    vi.advanceTimersByTime(PROGRESS_INTERVAL_MS);
    t.offer({ phase: "Receiving", current: 3 });
    t.offer({ phase: "Receiving", current: 4 });
    t.cancel();
    vi.advanceTimersByTime(10 * PROGRESS_INTERVAL_MS);
    expect(shown.map((step) => step.current)).toEqual([1, 2, 3]);
  });
});
