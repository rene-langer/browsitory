import { describe, expect, it, vi } from "vitest";
import type { Rerun } from "../ipc/RepoClient";
import { rerunBlockedReason, runRerun, type RerunActions } from "./rerun";
import { mergeTargetName } from "./shortRefName";
import { transferFailureMessage } from "./transferSession";
import { transferTitle, transferToast } from "./transferCopy";

describe("what Sync, Push commit and Push notes say (#1392, #1398, #1377)", () => {
  it("names the sync's two steps while they run", () => {
    expect(transferTitle({ kind: "pull", target: "origin/main", sync: "main" })).toBe("Syncing main: pulling from origin/main");
    expect(
      transferTitle({ kind: "push", localBranch: "main", target: "origin/main", ahead: 1, setUpstream: false, force: false, sync: "Pulled origin/main" }),
    ).toBe("Syncing main: pushing to origin/main");
  });

  it("ends a sync with one notification for both steps", () => {
    const subject = {
      kind: "push" as const,
      localBranch: "main",
      target: "origin/main",
      ahead: 2,
      setUpstream: false,
      force: false,
      sync: "Rebased onto origin/main",
    };
    expect(transferToast(subject, null)?.message).toBe("Rebased onto origin/main, then pushed 2 commits to origin/main.");
  });

  it("names a pushed commit and pushed notes", () => {
    expect(transferTitle({ kind: "pushCommit", commit: "abc1234", target: "origin/main" })).toBe("Pushing abc1234 to origin/main");
    expect(transferToast({ kind: "pushCommit", commit: "abc1234", target: "origin/main" }, null)?.message).toBe(
      "Pushed origin/main up to abc1234.",
    );
    expect(transferTitle({ kind: "pushNotes", remoteName: "origin" })).toBe("Pushing notes to origin");
    expect(transferToast({ kind: "pushNotes", remoteName: "origin" }, null)?.message).toBe("Pushed notes to origin.");
  });

  it("names them when they fail", () => {
    expect(transferFailureMessage("PushCommit", "TransferFailed", "origin/main", { kind: "pushCommit", commit: "abc1234", target: "origin/main" })).toMatch(
      /^Couldn't push abc1234 to origin\/main/,
    );
    expect(transferFailureMessage("PushNotes", "TransferFailed", "origin/main", { kind: "pushNotes", remoteName: "origin" })).toMatch(
      /^Couldn't push notes to origin/,
    );
  });
});

describe("Run again for Push commit and Push notes", () => {
  const pushCommit: Rerun = { kind: "PushCommit", remoteName: "origin", commitId: "abc1234def", remoteBranch: "review", noVerify: true };
  const pushNotes: Rerun = { kind: "PushNotes", remoteName: "origin", noVerify: false };

  it("runs each again with its parameters", () => {
    const run: RerunActions = {
      fetchRemote: vi.fn(),
      fetchAllRemotes: vi.fn(),
      pullCurrentUpstream: vi.fn(),
      pushCurrentBranch: vi.fn(),
      pushBranch: vi.fn(),
      pushTags: vi.fn(),
      pushCommit: vi.fn(),
      pushNotes: vi.fn(),
    };
    runRerun(pushCommit, run);
    expect(run.pushCommit).toHaveBeenCalledWith("origin", "abc1234def", "review", true);
    runRerun(pushNotes, run);
    expect(run.pushNotes).toHaveBeenCalledWith("origin", false);
  });

  it("is blocked once the remote is gone", () => {
    const state = { remotes: ["backup"], branches: ["main"] };
    expect(rerunBlockedReason(pushCommit, state)).not.toBeNull();
    expect(rerunBlockedReason(pushNotes, state)).not.toBeNull();
    expect(rerunBlockedReason(pushNotes, { remotes: ["origin"], branches: [] })).toBeNull();
  });
});

describe("mergeTargetName (#1393)", () => {
  it("names a merge target as the dialog and messages show it", () => {
    expect(mergeTargetName("feature")).toBe("feature");
    expect(mergeTargetName("refs/remotes/origin/feature")).toBe("origin/feature");
    expect(mergeTargetName("refs/tags/v1")).toBe("v1");
    expect(mergeTargetName("abc1234def5678abc1234def5678abc1234def56")).toBe("abc1234");
  });
});
