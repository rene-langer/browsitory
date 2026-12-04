import { errorKind, type RepoErrorKind } from "../ipc/RepoClient";

/**
 * Maps a raw thrown error to a plain-language `hint` while preserving the original message
 * verbatim, per `docs/CONTENT_GUIDELINES.md`: "keep raw backend text as the message and add a
 * plain-language hint." Every `InlineError` call site that surfaces a caught fetch/mutation error
 * (DiffPane's diff/blame/commit-files fetches, App's transport banner) should run its caught
 * value through this before rendering, instead of showing `String(err)` unexplained. The hint
 * follows the error's kind (#496), never its text.
 */
export interface DescribedError {
  message: string;
  hint?: string;
}

// One per kind that has a next step (#663). `WorkerStopped` and `CredentialStoreFailure` have
// none: their message is already the remediation (`credentialFailureMessage`). `Other` is the
// backend's own text, whatever failed.
const HINTS: Partial<Record<RepoErrorKind, string>> = {
  TransportLost: "The connection to the backend was lost. Retry, or reopen the repository.",
  PermissionDenied: "File permissions blocked this. Check that you can read and write the file or folder.",
  DirtyWorktree: "Commit or stash your changes, then try again.",
  PullFailed: "Check the remote and your connection, then pull again.",
  Cancelled: "It was cancelled before it finished. Run it again when you are ready.",
  AddDeleteConflict: "One side deleted the file: keep it or delete it to resolve the conflict.",
  InvalidSearchQuery: "Check the search for a typo, or a branch, tag or path that doesn't exist.",
  LocalChanges: "Commit or stash the changes to those files first, or use Stash and switch.",
  MissingIdentity: "Set your name and email for commits, then commit again.",
  LockHeld:
    "Another Git program is using the repository. Wait until it finishes, then try again. If none is running, delete the leftover lock file: index.lock in the .git folder, or the one the message names.",
  NotFastForward: "The branches have diverged. Merge again without Fast-forward only, or rebase onto the branch first.",
  MissingCredential:
    "Save a token for that server with Manage credentials… on a remote there, or add the submodule with a token, then try again.",
};

export function describeError(err: unknown): DescribedError {
  const message = err instanceof Error ? err.message : String(err);
  const hint = HINTS[errorKind(err)];
  return hint === undefined ? { message } : { message, hint };
}

/** The plain-language next step for an error kind, if it has one (the operation log, #1022). */
export function hintForKind(kind: RepoErrorKind): string | null {
  return HINTS[kind] ?? null;
}

// libgit2 appends its error class and code to every message: "…; class=Os (2); code=NotFound
// (-3)". Either part can be missing.
const LIBGIT2_CODES = /;\s*(?:class|code)=\w+ \(-?\d+\)/g;

/**
 * `message` without libgit2's class and code (#997). Banners show this; "Copy details" and the
 * operation log keep the full text for bug reports.
 */
export function withoutLibgit2Codes(message: string): string {
  return message.replace(LIBGIT2_CODES, "");
}

/** What to do about a credential failure a transfer reported (`TransferProgress.errorKind`). */
export function credentialRemediation(kind: "MissingCredential" | "CredentialStoreFailure" | "SshAgentFailure"): string {
  switch (kind) {
    case "MissingCredential":
      return "Save an HTTPS token for this remote before retrying.";
    case "CredentialStoreFailure":
      return "The operating-system credential store is unavailable. Unlock it and try again.";
    case "SshAgentFailure":
      return "Load a key into your SSH agent and try again.";
  }
}
