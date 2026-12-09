import { describe, expect, it, vi } from "vitest";
import type { BranchInfo } from "../ipc/RepoClient";
import type { OperationBlockers } from "../lib/operationStatus";
import { remoteBranchMenuItems } from "./branchMenuItems";
import { tagMenuItems } from "./tagMenuItems";

const free = { blocked: false, reason: null };
const busy = { blocked: true, reason: "A push is running." };
const graphFilter = { active: false, onShowAll: vi.fn() };

function remoteItems(branches: BranchInfo[], onMergeBranch = vi.fn(), blockers: OperationBlockers = free) {
  const items = remoteBranchMenuItems({
    remoteName: "origin",
    branchName: "feature/x",
    branches,
    blockers,
    onCheckout: vi.fn(),
    onSetUpstream: vi.fn(async () => {}),
    onRebaseOnto: vi.fn(),
    onMergeBranch,
    onIsolateGraphBranch: vi.fn(),
    shownInGraph: true,
    onToggleShownInGraph: vi.fn(),
    graphFilter,
    onCopy: vi.fn(),
    onOpenDeleteRemoteBranch: vi.fn(),
  });
  return { items, onMergeBranch };
}

describe("merging a remote branch from its menu (#1393)", () => {
  it("offers Merge into the current branch, by the remote-tracking ref", () => {
    const { items, onMergeBranch } = remoteItems([{ name: "main", isCurrent: true }]);
    const merge = items.find((item) => item.label === "Merge origin/feature/x into main…");
    expect(merge).toMatchObject({ disabled: false, group: "merge" });
    merge?.onSelect();
    expect(onMergeBranch).toHaveBeenCalledWith("refs/remotes/origin/feature/x");
    // Before the rebase, as for a local branch.
    const labels = items.map((item) => item.label);
    expect(labels.indexOf("Merge origin/feature/x into main…")).toBeLessThan(
      labels.indexOf("Rebase current branch onto origin/feature/x…"),
    );
  });

  it("refuses the merge on a detached HEAD and while busy", () => {
    const detached = remoteItems([{ name: "main", isCurrent: false }]).items;
    expect(detached.find((item) => item.label.startsWith("Merge origin/feature/x"))).toMatchObject({
      disabled: true,
      title: "Check out a branch first.",
    });
    const blocked = remoteItems([{ name: "main", isCurrent: true }], vi.fn(), busy).items;
    expect(blocked.find((item) => item.label.startsWith("Merge origin/feature/x"))).toMatchObject({
      disabled: true,
      title: "A push is running.",
    });
  });
});

describe("merging a tag from its menu (#1393)", () => {
  function items(currentBranch: string | null, disabled = false) {
    const onMergeTag = vi.fn();
    const list = tagMenuItems({
      tag: "v1",
      commitId: "c1",
      remotes: [],
      disabled,
      disabledReason: disabled ? "A push is running." : null,
      currentBranch,
      onMergeTag,
    });
    return { list, onMergeTag };
  }

  it("offers Merge into the current branch, by the tag's ref", () => {
    const { list, onMergeTag } = items("main");
    const merge = list.find((item) => item.label === "Merge v1 into main…");
    expect(merge).toMatchObject({ disabled: false });
    merge?.onSelect();
    expect(onMergeTag).toHaveBeenCalledWith("refs/tags/v1");
  });

  it("refuses the merge on a detached HEAD and while busy", () => {
    expect(items(null).list.find((item) => item.label.startsWith("Merge v1"))).toMatchObject({
      disabled: true,
      title: "Check out a branch first.",
    });
    expect(items("main", true).list.find((item) => item.label.startsWith("Merge v1"))).toMatchObject({
      disabled: true,
      title: "A push is running.",
    });
  });

  it("leaves Merge out for a tag of a tree or blob", () => {
    const list = tagMenuItems({ tag: "t", commitId: null, remotes: [], disabled: false, currentBranch: "main", onMergeTag: vi.fn() });
    expect(list.some((item) => item.label.startsWith("Merge"))).toBe(false);
  });
});
