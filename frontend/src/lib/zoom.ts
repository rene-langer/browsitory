import { useSyncExternalStore } from "react";
import { preference } from "./graphPreferences";

/**
 * The desktop window's zoom (#1459), in percent: the whole page, icons and graph included, as a
 * browser zooms. Up to 300 %, past the 200 % text size WCAG 1.4.4 asks for. A per-machine
 * preference kept like the other view choices; VSCode zooms its own window.
 */
export const ZOOM_LEVELS: readonly number[] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
export const DEFAULT_ZOOM = 100;

const stored = preference<string>(
  "zoom",
  ZOOM_LEVELS.map((level) => String(level)),
  String(DEFAULT_ZOOM),
);

/** The next level up (1) or down (-1) from `level`; the last one at either end. */
export function nextZoom(level: number, direction: 1 | -1): number {
  const levels = direction === 1 ? ZOOM_LEVELS : [...ZOOM_LEVELS].reverse();
  return levels.find((candidate) => (direction === 1 ? candidate > level : candidate < level)) ?? levels[levels.length - 1]!;
}

export function readZoom(): number {
  return Number(stored.read());
}

export function writeZoom(level: number): void {
  stored.write(String(level));
}

export function useZoom(): number {
  return Number(useSyncExternalStore(stored.subscribe, stored.read));
}
