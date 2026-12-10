// git's rerere (#1404): a conflicted file it resolved with a resolution recorded earlier.

import type { StatusEntry } from "../ipc/RepoClient";

/** What a conflicted file rerere resolved holds, and how to keep it. */
export const reusedResolutionReason =
  "This conflict was resolved with a resolution recorded earlier (git's rerere): the file on disk " +
  "holds it, with no conflict markers left. Check it, then mark it resolved to keep it.";

/** A file `rerere.autoUpdate` resolved and staged (#1421), as git's "Staged 'f' using previous resolution.". */
export const stagedResolutionReason =
  "This file was staged with a resolution recorded earlier (git's rerere, rerere.autoUpdate). Check it " +
  "before you commit; if it is wrong, use Forget recorded resolution, fix the file and stage it again.";

/** A conflict rerere recorded (#1420): what `git rerere status` lists. */
export const recordingResolutionReason =
  "git's rerere records how you resolve this conflict when you commit, and resolves the same " +
  "conflict that way the next time it comes up.";

/** The reused resolution's explanation for `entry`: a staged file's, or a conflict's. */
export function reusedResolutionNote(entry: Pick<StatusEntry, "staged">): string {
  return entry.staged ? stagedResolutionReason : reusedResolutionReason;
}
