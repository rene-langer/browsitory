import { useLayoutEffect, useState } from "react";

/**
 * How far below the threshold a split diff may narrow before Auto turns it unified, in px
 * (#1256). Without it a width at the threshold could flip back and forth: the layout changes the
 * diff's height, which can add or remove the pane's scrollbar and so change the width.
 */
export const AUTO_SPLIT_SLACK = 64;

/**
 * Auto's layout for a diff `width` px wide: split from `threshold` on; once split, unified only
 * below `threshold - AUTO_SPLIT_SLACK`. No width (a hidden tab, #642) keeps `previous`; `null`
 * is not measured yet.
 */
export function nextAutoSplit(previous: boolean | null, width: number, threshold: number): boolean | null {
  if (width <= 0) return previous;
  return width >= (previous === true ? threshold - AUTO_SPLIT_SLACK : threshold);
}

/**
 * Whether Auto shows `element` (a diff) split (#1256), from its width: measured once before the
 * first paint, then on every resize (`ResizeObserver`). While `enabled` is off (Split or Unified
 * picked) nothing is measured. Unmeasured, or without `ResizeObserver`'s updates, it is unified.
 */
export function useAutoSplit(element: HTMLElement | null, threshold: number, enabled: boolean): boolean {
  const [split, setSplit] = useState<boolean | null>(null);
  useLayoutEffect(() => {
    if (!enabled || element === null) return;
    const measure = (width: number) => setSplit((previous) => nextAutoSplit(previous, width, threshold));
    measure(element.getBoundingClientRect().width);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[entries.length - 1];
      if (entry !== undefined) measure(entry.contentRect.width);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [element, threshold, enabled]);
  return split === true;
}
