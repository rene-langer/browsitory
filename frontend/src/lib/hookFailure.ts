// What a failed git hook leaves behind for the UI: the hook's output, and the exact request to
// replay with `noVerify: true` ("Commit without hooks" / "Push without hooks" / "Continue without
// hooks" / "Rebase without hooks").

/** A push the UI started, recorded so a `pre-push` failure can be retried as-is. */
export type PushRequest =
  | { operation: "PushBranch"; remoteName: string }
  | { operation: "ForcePushBranch"; remoteName: string; leases: ForcePushLease[] }
  | { operation: "PushTags"; remoteName: string; names: string[] }
  | { operation: "PushCommit"; remoteName: string; commitId: string; remoteBranch: string | null }
  | { operation: "PushNotes"; remoteName: string }
  | { operation: "PushBranchTo"; remoteName: string; localBranch: string; remoteBranch: string; setUpstream: boolean }
  | { operation: "DeleteRemoteBranch"; remoteName: string; branchName: string }
  | { operation: "DeleteRemoteTag"; remoteName: string; tagName: string; deleteLocal: boolean };

import type { AmendOptions, ForcePushLease, RebasePlanEntry, Trailer } from "../ipc/RepoClient";
import type { HistoryEditRequest } from "./historyEdits";
import type { CommitMode } from "./commitOptions";

/** A rebase the UI started, recorded so a `pre-rebase` refusal can be retried as-is (#1360). */
export type RebaseRequest =
  | { kind: "start"; onto: string; plan: RebasePlanEntry[] }
  | { kind: "historyEdit"; commitId: string; onto: string; edit: HistoryEditRequest }
  | { kind: "pull"; upstreamRef: string; keepMerges: boolean }
  | { kind: "fold"; commitId: string };

export type HookRetry =
  /** `mode`: Commit all or a commit with no changes (#1349), absent for an ordinary commit. */
  | { kind: "commit"; message: string; trailers: Trailer[]; mode?: CommitMode }
  | { kind: "amend"; message: string; options: AmendOptions }
  /** The Reword dialog on HEAD (#981): its message only, retried as it was sent. */
  | { kind: "reword"; commitId: string; message: string }
  | { kind: "push"; push: PushRequest }
  /** A rebase `pre-rebase` refused (#1360). */
  | { kind: "rebase"; request: RebaseRequest }
  /** A paused cherry-pick/revert sequence's Continue (the step it commits runs the hooks). */
  | { kind: "continueSequence" }
  /**
   * A single cherry-pick/revert whose `prepare-commit-msg` failed (#183). Never retried:
   * `--no-verify` can't skip that hook; the commit box finishes the staged pick instead.
   */
  | { kind: "pick" }
  /**
   * "Apply as commits" rejected by `applypatch-msg` or `pre-applypatch` (#747). Never retried:
   * the whole patch file was taken back; apply it again once the hook accepts it.
   */
  | { kind: "applyPatch" };

export interface HookFailure {
  hook: string;
  output: string;
  retry: HookRetry;
  /** False once the dialog was closed; the error banner's "Show hook output…" reopens it. */
  dialogOpen: boolean;
}

/** What `--no-verify` skips; mirrors `git_core::hooks::SKIPPABLE_HOOKS`. */
export const SKIPPABLE_HOOKS: ReadonlySet<string> = new Set(["pre-commit", "pre-merge-commit", "commit-msg", "pre-push", "pre-rebase"]);

export function hookFailedMessage(hook: string): string {
  return `The ${hook} hook failed.`;
}

/** The status line while a hook runs; `"signing"` is the signing program (not a hook), reported
 * the same way so the commit box offers the same Cancel button. */
export function runningHookLabel(hook: string): string {
  if (hook === "signing") return "Waiting for the signing program…";
  return `Running ${hook} hook…`;
}

/** The dialog's retry button; `null` for a hook `--no-verify` cannot skip (it would fail again). */
export function retryLabel(failure: HookFailure): string | null {
  if (!SKIPPABLE_HOOKS.has(failure.hook) || failure.retry.kind === "pick" || failure.retry.kind === "applyPatch") {
    return null;
  }
  if (failure.retry.kind === "commit") return "Commit without hooks";
  if (failure.retry.kind === "amend") return "Amend without hooks";
  if (failure.retry.kind === "reword") return "Reword without hooks";
  if (failure.retry.kind === "continueSequence") return "Continue without hooks";
  if (failure.retry.kind === "rebase") return "Rebase without hooks";
  return "Push without hooks";
}

/**
 * The toast after a successful commit or amend retry: the same one the original action announces.
 * A Continue's toast comes from its outcome (`sequenceToast`), a push's from its transfer
 * (`transferToast`), so they are not listed here.
 */
export function retrySuccessLabel(
  retry: Extract<HookRetry, { kind: "commit" } | { kind: "amend" } | { kind: "reword" }>,
): string {
  if (retry.kind === "reword") return `Reworded ${retry.commitId.slice(0, 7)}`;
  return retry.kind === "commit" ? "Committed" : "Amended commit";
}
