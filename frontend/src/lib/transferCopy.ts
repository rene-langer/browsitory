// What a fetch, pull or push says while it runs and once it is done (#659, #661). The subject is
// fixed when the user starts the transfer (`useRemoteTransferActions`), so the running title and
// the closing toast name the same remote, branch or tags.

import type { UpstreamInfo } from "../ipc/RepoClient";
import { upstreamName } from "./upstream";

/** What one transfer the user started works on. */
export type TransferSubject =
  | { kind: "fetch"; remoteName: string }
  | { kind: "fetchAll"; remoteCount: number }
  /** `sync`: the pull is Sync's first step (#1392), for this branch. */
  | { kind: "pull"; target: string; sync?: string }
  /**
   * `target` is `<remote>/<branch>`, or the remote alone when `push.default` picks the branch.
   * `ahead`: the commits to push, when the push goes to the branch's upstream (else `null`).
   * `sync`: the push is Sync's second step (#1392), after the pull this says ("Pulled origin/main").
   */
  | {
      kind: "push";
      localBranch: string;
      target: string;
      ahead: number | null;
      setUpstream: boolean;
      force: boolean;
      sync?: string;
    }
  /** `names` empty: every tag. */
  | { kind: "pushTags"; remoteName: string; names: string[] }
  /** Push up to a commit (#1398): `commit` (short id) to `target` (`<remote>/<branch>`). */
  | { kind: "pushCommit"; commit: string; target: string }
  /** Push notes (#1377). */
  | { kind: "pushNotes"; remoteName: string }
  | { kind: "deleteRemoteBranch"; remoteName: string; branchName: string }
  | { kind: "deleteRemoteTag"; remoteName: string; tagName: string; deleteLocal: boolean };

function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

export function tagsLabel(names: string[]): string {
  if (names.length === 0) return "all tags";
  if (names.length === 1) return `tag ${names[0]}`;
  return plural(names.length, "tag");
}

/** The running transfer's title: "Pushing main to origin/main". */
export function transferTitle(subject: TransferSubject): string {
  switch (subject.kind) {
    case "fetch":
      return `Fetching from ${subject.remoteName}`;
    case "fetchAll":
      return subject.remoteCount === 1 ? "Fetching from the remote" : "Fetching from all remotes";
    case "pull":
      if (subject.sync !== undefined) return `Syncing ${subject.sync}: pulling from ${subject.target}`;
      return `Pulling from ${subject.target}`;
    case "push":
      if (subject.sync !== undefined) return `Syncing ${subject.localBranch}: pushing to ${subject.target}`;
      return `${subject.force ? "Force pushing" : "Pushing"} ${subject.localBranch} to ${subject.target}`;
    case "pushTags":
      return `Pushing ${tagsLabel(subject.names)} to ${subject.remoteName}`;
    case "pushCommit":
      return `Pushing ${subject.commit} to ${subject.target}`;
    case "pushNotes":
      return `Pushing notes to ${subject.remoteName}`;
    case "deleteRemoteBranch":
      return `Deleting ${subject.remoteName}/${subject.branchName}`;
    case "deleteRemoteTag":
      return `Deleting tag ${subject.tagName} from ${subject.remoteName}`;
  }
}

/** Why repository actions wait while a transfer runs (`busyReason`). */
export function transferBusyReason(subject: TransferSubject): string {
  return `${transferTitle(subject)}. Wait for it to finish, or cancel it.`;
}

export interface TransferToast {
  message: string;
  tone: "success" | "info";
  /** The toast offers Pull: a fetch left the current branch behind its upstream. */
  offerPull: boolean;
  /** The toast offers Push: a fetch left the current branch only ahead of its upstream (#999). */
  offerPush?: true;
}

/**
 * The toast once a transfer completed. `upstream` is the current branch's after the refresh that
 * followed, so a fetch can say how far behind it left the branch. `null` for a pull: its outcome
 * says whether anything moved (`pullToast`).
 */
export function transferToast(subject: TransferSubject, upstream: UpstreamInfo | null): TransferToast | null {
  const done = (message: string, tone: TransferToast["tone"] = "success"): TransferToast => ({
    message,
    tone,
    offerPull: false,
  });
  switch (subject.kind) {
    case "fetch":
    case "fetchAll": {
      const fetched =
        subject.kind === "fetch"
          ? `Fetched from ${subject.remoteName}.`
          : `Fetched from ${plural(subject.remoteCount, "remote")}.`;
      const covers = upstream !== null && (subject.kind === "fetchAll" || upstream.remoteName === subject.remoteName);
      if (!covers || upstream.behind == null) return done(fetched);
      const tracking = upstreamName(upstream);
      const { localBranch, behind } = upstream;
      const ahead = upstream.ahead ?? 0;
      // Ahead and behind: a pull has to merge or rebase, which its dialog asks (#999).
      if (behind > 0 && ahead > 0) {
        return {
          message: `${fetched} ${localBranch} and ${tracking} have diverged: ${plural(ahead, "commit")} ahead, ${behind} behind.`,
          tone: "success",
          offerPull: true,
        };
      }
      if (behind > 0) {
        return { message: `${fetched} ${localBranch} is ${plural(behind, "commit")} behind ${tracking}.`, tone: "success", offerPull: true };
      }
      if (ahead > 0) {
        return {
          message: `${fetched} ${localBranch} is ${plural(ahead, "commit")} ahead of ${tracking}.`,
          tone: "success",
          offerPull: false,
          offerPush: true,
        };
      }
      return done(`${fetched} ${localBranch} is up to date with ${tracking}.`);
    }
    case "pull":
      return null;
    case "push": {
      if (subject.force) return done(`Force pushed ${subject.localBranch} to ${subject.target}.`);
      if (subject.ahead === 0) return done(`Nothing to push: ${subject.target} already has ${subject.localBranch}.`, "info");
      const what = subject.ahead === null ? subject.localBranch : plural(subject.ahead, "commit");
      if (subject.sync !== undefined) return done(`${subject.sync}, then pushed ${what} to ${subject.target}.`);
      return done(`Pushed ${what} to ${subject.target}${subject.setUpstream ? " and set it as the upstream" : ""}.`);
    }
    case "pushTags":
      return done(`Pushed ${tagsLabel(subject.names)} to ${subject.remoteName}.`);
    case "pushCommit":
      return done(`Pushed ${subject.target} up to ${subject.commit}.`);
    case "pushNotes":
      return done(`Pushed notes to ${subject.remoteName}.`);
    case "deleteRemoteBranch":
      return done(`Deleted ${subject.remoteName}/${subject.branchName}.`);
    case "deleteRemoteTag":
      return done(`Deleted tag ${subject.tagName} from ${subject.remoteName}${subject.deleteLocal ? " and locally" : ""}.`);
  }
}

/**
 * The toast for a pull that didn't stop to ask (a diverged pull asks first). `upstreamRef` is the
 * outcome's (`refs/remotes/origin/main`), `upstream` the branch's tracking info after the pull.
 */
export function pullToast(
  outcome: { kind: "UpToDate" } | { kind: "FastForwarded"; upstreamRef: string },
  upstream: UpstreamInfo | null,
): TransferToast {
  const tracking = upstream === null ? null : upstreamName(upstream);
  if (outcome.kind === "UpToDate") {
    return {
      message: upstream === null ? "Already up to date." : `${upstream.localBranch} is already up to date with ${tracking}.`,
      tone: "info",
      offerPull: false,
    };
  }
  const from = outcome.upstreamRef.replace(/^refs\/(remotes|heads)\//, "");
  return {
    message: upstream === null ? `Pulled ${from}.` : `Fast-forwarded ${upstream.localBranch} to ${from}.`,
    tone: "success",
    offerPull: false,
  };
}
