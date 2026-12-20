import type { SystemVersion } from "../ipc/RepoClient";

/**
 * The updater's minimum-system check (#1513). From 1.0.0 on, release.yml writes each release's
 * floors into `latest.json` as `minimumSystemVersions`, by system: the macOS version, Windows'
 * `major.minor.build`, the glibc version on Linux (`crates/tauri-app/minimum-system-versions.json`,
 * see docs/RELEASING.md). A release whose floor this system doesn't meet is not downloaded: its
 * bundle wouldn't start here.
 */

/** A release's floor for the running system that the system doesn't meet. */
export interface UnmetSystemFloor {
  os: string;
  required: string;
  current: string;
}

/** The `minimumSystemVersions` of a parsed `latest.json`; `{}` when it has none. */
export function minimumSystemVersions(rawJson: Record<string, unknown>): Record<string, string> {
  const field = rawJson.minimumSystemVersions;
  if (typeof field !== "object" || field === null || Array.isArray(field)) return {};
  return Object.fromEntries(Object.entries(field).filter((entry): entry is [string, string] => typeof entry[1] === "string"));
}

const DOTTED_VERSION = /^\d+(\.\d+)*$/;

/** -1, 0 or 1 as `a` is older, the same or newer; a missing part counts as 0 (13 = 13.0). */
function compareVersions(a: string, b: string): number {
  const left = a.split(".").map(Number);
  const right = b.split(".").map(Number);
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    const difference = (left[i] ?? 0) - (right[i] ?? 0);
    if (difference !== 0) return Math.sign(difference);
  }
  return 0;
}

/**
 * The floor in `floors` that `system` is below, or `null`. A version that can't be read or
 * compared counts as met: the release is offered, as every release was before #1513.
 */
export function unmetSystemFloor(floors: Record<string, string>, system: SystemVersion): UnmetSystemFloor | null {
  const required = floors[system.os];
  const current = system.version;
  if (required === undefined || current === null) return null;
  if (!DOTTED_VERSION.test(required) || !DOTTED_VERSION.test(current)) return null;
  return compareVersions(current, required) < 0 ? { os: system.os, required, current } : null;
}

/** The notice for a release this system is too old for: the installed version is the last one. */
export function unsupportedSystemMessage(version: string, installed: string | null, floor: UnmetSystemFloor): string {
  const { required, current } = floor;
  const [needs, has] =
    floor.os === "macos"
      ? [`macOS ${required}`, `This Mac has macOS ${current}`]
      : floor.os === "windows"
        ? [`Windows build ${required}`, `This computer has build ${current}`]
        : floor.os === "linux"
          ? [`glibc ${required}`, `This system has glibc ${current}`]
          : [`${floor.os} ${required}`, `This system has ${current}`];
  const last = installed === null ? "the version you have" : `v${installed}`;
  return `Browsitory v${version} needs ${needs} or newer. ${has}, so ${last} is the last version of Browsitory for it.`;
}
