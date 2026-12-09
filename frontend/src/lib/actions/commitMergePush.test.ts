import { describe, expect, it } from "vitest";
import type { GraphCommit } from "../../ipc/RepoClient";
import { commitMergePushActions } from "./commitActions";

const commit: GraphCommit = {
  id: "abc1234def5678abc1234def5678abc1234def56",
  shortId: "abc1234",
  summary: "s",
  authorName: "A",
  authorEmail: "a@x",
  timestamp: 0,
  parentIds: ["p"],
  branchRefs: [],
  remoteBranchRefs: [],
};
const free = { blocked: false, reason: null };
const busy = { blocked: true, reason: "A push is running." };

describe("commitMergePushActions (#1393, #1398)", () => {
  it("merges a commit the current branch doesn't have into it", () => {
    const { mergeInto } = commitMergePushActions(
      { blockers: free, currentBranch: "main", onCurrentBranch: false, pushTarget: null },
      commit,
    );
    expect(mergeInto).toMatchObject({
      label: "Merge into main…",
      paletteLabel: "Merge abc1234 into main…",
      enabled: true,
    });
  });

  it("refuses to merge a commit the current branch already has, saying so", () => {
    const { mergeInto } = commitMergePushActions(
      { blockers: free, currentBranch: "main", onCurrentBranch: true, pushTarget: null },
      commit,
    );
    expect(mergeInto).toMatchObject({ enabled: false, reason: "Already part of main." });
  });

  it("refuses to merge on a detached HEAD and while busy", () => {
    const detached = commitMergePushActions(
      { blockers: free, currentBranch: null, onCurrentBranch: false, pushTarget: null },
      commit,
    );
    expect(detached.mergeInto).toMatchObject({ enabled: false, reason: "Check out a branch first." });
    const blocked = commitMergePushActions(
      { blockers: busy, currentBranch: "main", onCurrentBranch: false, pushTarget: null },
      commit,
    );
    expect(blocked.mergeInto).toMatchObject({ enabled: false, reason: "A push is running." });
  });

  it("offers Push up to here only for an unpushed commit, naming where it goes", () => {
    const unpushed = commitMergePushActions(
      { blockers: free, currentBranch: "main", onCurrentBranch: true, pushTarget: "origin/main" },
      commit,
    );
    expect(unpushed.pushUpToHere).toMatchObject({
      label: "Push up to here to origin/main",
      paletteLabel: "Push up to abc1234 to origin/main",
      enabled: true,
    });
    const other = commitMergePushActions(
      { blockers: free, currentBranch: "main", onCurrentBranch: true, pushTarget: null },
      commit,
    );
    expect(other.pushUpToHere).toBeNull();
    const blocked = commitMergePushActions(
      { blockers: busy, currentBranch: "main", onCurrentBranch: true, pushTarget: "origin/main" },
      commit,
    );
    expect(blocked.pushUpToHere).toMatchObject({ enabled: false, reason: "A push is running." });
  });
});
