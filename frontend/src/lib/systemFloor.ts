import type { SystemVersion } from "../ipc/RepoClient";

/** A release's floor for the running system that the system doesn't meet. */
export interface UnmetSystemFloor {
  os: string;
  required: string;
  current: string;
}

export function minimumSystemVersions(_rawJson: Record<string, unknown>): Record<string, string> {
  throw new Error("not implemented");
}

export function unmetSystemFloor(_floors: Record<string, string>, _system: SystemVersion): UnmetSystemFloor | null {
  throw new Error("not implemented");
}

export function unsupportedSystemMessage(_version: string, _installed: string, _floor: UnmetSystemFloor): string {
  throw new Error("not implemented");
}
