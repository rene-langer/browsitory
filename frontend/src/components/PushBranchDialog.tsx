import { useState, useId } from "react";
import type { RemoteInfo } from "../ipc/RepoClient";
import { branchNameProblem } from "../lib/refName";
import { Field } from "./primitives/Field";
import { describedBy } from "../lib/ariaDescribedBy";
import { BlockedReason } from "./primitives/BlockedReason";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";
import styles from "./PushBranchDialog.module.css";

/** The branch's upstream remote, else `origin` if it exists, else the first remote. */
function defaultRemote(remotes: RemoteInfo[], branchUpstream: string | null | undefined): string {
  const upstreamRemote =
    branchUpstream == null ? undefined : remotes.find((remote) => branchUpstream.startsWith(`${remote.name}/`));
  if (upstreamRemote !== undefined) return upstreamRemote.name;
  if (remotes.some((remote) => remote.name === "origin")) return "origin";
  return remotes[0]?.name ?? "";
}

/** `branchNameProblem` plus the names the backend refuses as a push target. */
// Mirrors git-core's `validate_branch_name` (HEAD, @, a leading refs/, - or +).
function remoteBranchProblem(name: string): string | null {
  if (name === "HEAD") return "Branch name can't be HEAD.";
  if (name === "@") return "Branch name can't be just @.";
  if (name.startsWith("refs/")) return "Give the branch name without refs/.";
  if (name.startsWith("+")) return "Branch names can't start with +.";
  return branchNameProblem(name);
}

/**
 * "Push to…": any local branch to any remote branch, optionally becoming its upstream.
 * `blockedReason` (`operationBlockers`) disables Push while it applies: the repository can become
 * busy after the dialog opened (#514).
 */
export function PushBranchDialog({
  localBranch,
  remotes,
  branchUpstream,
  onPush,
  commit = null,
  onPushCommit,
  onCancel,
  blockedReason = null,
}: {
  localBranch: string;
  remotes: RemoteInfo[];
  /** `BranchInfo.upstream` of `localBranch` ("origin/main"), or null/undefined without one. */
  branchUpstream: string | null | undefined;
  onPush: (remoteName: string, remoteBranch: string, setUpstream: boolean) => void;
  /**
   * What to push (#1398): with a commit (the one selected in the graph), the dialog offers it
   * besides the branch tip; pushing it calls `onPushCommit` and sets no upstream.
   */
  commit?: { id: string; shortId: string } | null;
  onPushCommit?: (remoteName: string, remoteBranch: string, commitId: string) => void;
  onCancel: () => void;
  /** Why repository operations are blocked now, or `null`. */
  blockedReason?: string | null;
}) {
  // The visible reason the submit button is disabled is its description (#664).
  const reasonId = useId();
  const [remoteName, setRemoteName] = useState(() => defaultRemote(remotes, branchUpstream));
  const [remoteBranch, setRemoteBranch] = useState(localBranch);
  // Publishing a branch without an upstream is the common case; one that already tracks
  // something keeps it unless the user opts in.
  const [setUpstream, setSetUpstream] = useState(branchUpstream == null);
  const [what, setWhat] = useState<"tip" | "commit">("tip");
  const pushesCommit = what === "commit" && commit !== null && onPushCommit !== undefined;
  const trimmed = remoteBranch.trim();
  const problem = remoteBranchProblem(trimmed);
  const blocked = trimmed === "" || problem !== null || remoteName === "" || blockedReason !== null;

  return (
    <FormDialog title={`Push ${localBranch}`} onCancel={onCancel}>
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (blocked) return;
          if (pushesCommit) onPushCommit(remoteName, trimmed, commit.id);
          else onPush(remoteName, trimmed, setUpstream);
        }}
      >
        {commit !== null && onPushCommit !== undefined && (
          <Field label="What to push">
            {(props) => (
              <select {...props} value={what} onChange={(event) => setWhat(event.target.value === "commit" ? "commit" : "tip")}>
                <option value="tip">{`Branch tip (${localBranch})`}</option>
                <option value="commit">{`Commit ${commit.shortId}`}</option>
              </select>
            )}
          </Field>
        )}
        <Field label="Remote">
          {(props) => (
            <select {...props} value={remoteName} onChange={(event) => setRemoteName(event.target.value)}>
              {remotes.map((remote) => (
                <option key={remote.name} value={remote.name}>
                  {remote.name}
                </option>
              ))}
            </select>
          )}
        </Field>
        <Field label="Remote branch" error={problem}>
          {(props) => (
            <input
              {...props}
              value={remoteBranch}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setRemoteBranch(event.target.value)}
            />
          )}
        </Field>
        <label className={styles.checkbox}>
          <input
            type="checkbox"
            checked={setUpstream && !pushesCommit}
            disabled={pushesCommit}
            onChange={(event) => setSetUpstream(event.target.checked)}
          />
          Set as upstream
        </label>
        <BlockedReason id={reasonId} reason={blockedReason} />
        <DialogActions>
          <button
            type="submit"
            data-tone="primary"
            disabled={blocked}
            title={blockedReason ?? undefined}
            aria-describedby={describedBy(reasonId, blockedReason)}
          >
            Push
          </button>
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
        </DialogActions>
      </form>
    </FormDialog>
  );
}
