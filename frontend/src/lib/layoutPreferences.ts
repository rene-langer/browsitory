import { useSyncExternalStore } from "react";
import { preference } from "./graphPreferences";

/**
 * The layout preferences (#1263): the commit details beside the commit list or below it, and the
 * commit box below the working-tree changes or above them. Per-machine UI preferences, like the
 * graph's (`graphPreferences.ts`), so a narrow VS Code panel and a wide desktop window each keep
 * their own; every open repository tab follows one choice. Preferences → Appearance → Layout
 * sets them.
 */
export type DetailsPosition = "beside" | "below";
export type CommitBoxPosition = "bottom" | "top";

export const DETAILS_POSITIONS: readonly DetailsPosition[] = ["beside", "below"];
export const COMMIT_BOX_POSITIONS: readonly CommitBoxPosition[] = ["bottom", "top"];

const details = preference<DetailsPosition>("layout-details", DETAILS_POSITIONS, "beside");
const commitBox = preference<CommitBoxPosition>("layout-commit-box", COMMIT_BOX_POSITIONS, "bottom");

export const readDetailsPosition = details.read;
export const writeDetailsPosition = details.write;

export function useDetailsPosition(): DetailsPosition {
  return useSyncExternalStore(details.subscribe, details.read);
}

export const readCommitBoxPosition = commitBox.read;
export const writeCommitBoxPosition = commitBox.write;

export function useCommitBoxPosition(): CommitBoxPosition {
  return useSyncExternalStore(commitBox.subscribe, commitBox.read);
}
