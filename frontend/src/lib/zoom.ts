export const ZOOM_LEVELS: readonly number[] = [];
export const DEFAULT_ZOOM = 100;

export function nextZoom(level: number, _direction: 1 | -1): number {
  return level;
}

export function readZoom(): number {
  return DEFAULT_ZOOM;
}

export function writeZoom(_level: number): void {}
