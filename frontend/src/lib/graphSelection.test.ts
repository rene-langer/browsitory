import { describe, expect, it } from "vitest";
import {
  branchesAt,
  coversEveryBranch,
  hidingBranchesAt,
  showingOnlyBranchesAt,
  withRenamedBranch,
  withoutBranch,
} from "./graphSelection";

describe("withoutBranch", () => {
  it("needs no write when nothing is selected or the branch is not in the selection", () => {
    expect(withoutBranch(null, "a", ["b"])).toBeNull();
    expect(withoutBranch(["b"], "a", ["b"])).toBeNull();
  });
  it("drops the deleted branch", () => {
    expect(withoutBranch(["a", "b"], "a", ["b", "c"])).toEqual(["b"]);
  });
  it("deleting the only selected branch shows all branches again", () => {
    expect(withoutBranch(["a"], "a", ["b", "c"])).toEqual(["b", "c"]);
  });
});

describe("withRenamedBranch", () => {
  it("renames in place and skips unrelated selections", () => {
    expect(withRenamedBranch(["a", "b"], "a", "z")).toEqual(["z", "b"]);
    expect(withRenamedBranch(["b"], "a", "z")).toBeNull();
    expect(withRenamedBranch(null, "a", "z")).toBeNull();
  });
});

describe("coversEveryBranch", () => {
  it("is true when every branch is named, stale names or not", () => {
    expect(coversEveryBranch(["a", "b"], ["b", "a"])).toBe(true);
    expect(coversEveryBranch(["a", "b", "gone"], ["a", "b"])).toBe(true);
  });
  it("is false when a branch is missing", () => {
    expect(coversEveryBranch(["a"], ["a", "b"])).toBe(false);
  });
});

// #1260: "Hide branches at this commit" and "Show only branches at this commit".
describe("branchesAt", () => {
  it("lists the commit's local and remote branches", () => {
    expect(branchesAt({ branchRefs: ["main", "topic"], remoteBranchRefs: ["origin/main"] })).toEqual({
      local: ["main", "topic"],
      remote: ["origin/main"],
    });
  });
});

describe("hidingBranchesAt", () => {
  const allLocal = ["main", "topic", "fix"];
  const remoteInGraph = ["origin/main", "origin/fix"];

  it("hides the commit's local branches from every local branch when nothing is saved", () => {
    expect(
      hidingBranchesAt({ local: null, remote: null }, { local: ["main", "topic"], remote: [] }, allLocal, remoteInGraph),
    ).toEqual({ local: ["fix"], remote: null });
  });

  it("hides them from a saved selection, keeping its order", () => {
    expect(
      hidingBranchesAt({ local: ["fix", "main"], remote: null }, { local: ["main"], remote: [] }, allLocal, remoteInGraph),
    ).toEqual({ local: ["fix"], remote: null });
  });

  it("hides remote branches from those in the graph when no remote selection is saved", () => {
    expect(
      hidingBranchesAt({ local: null, remote: null }, { local: [], remote: ["origin/main"] }, allLocal, remoteInGraph),
    ).toEqual({ local: null, remote: ["origin/fix"] });
  });

  it("hides remote branches from a saved remote selection", () => {
    expect(
      hidingBranchesAt(
        { local: ["main"], remote: ["origin/main", "origin/topic"] },
        { local: ["main"], remote: ["origin/main"] },
        allLocal,
        remoteInGraph,
      ),
    ).toEqual({ local: [], remote: ["origin/topic"] });
  });
});

describe("showingOnlyBranchesAt", () => {
  it("shows only the commit's local and remote branches", () => {
    expect(showingOnlyBranchesAt({ local: null, remote: null }, { local: ["main"], remote: ["origin/main"] })).toEqual({
      local: ["main"],
      remote: ["origin/main"],
    });
  });

  it("keeps a never-saved remote selection when the commit has no remote branch, as Isolate branch does", () => {
    expect(showingOnlyBranchesAt({ local: null, remote: null }, { local: ["main"], remote: [] })).toEqual({
      local: ["main"],
      remote: null,
    });
  });

  it("empties a saved remote selection when the commit has no remote branch, so none joins the walk", () => {
    expect(showingOnlyBranchesAt({ local: null, remote: ["origin/fix"] }, { local: ["main"], remote: [] })).toEqual({
      local: ["main"],
      remote: [],
    });
  });

  it("shows no local branch when the commit has only remote ones", () => {
    expect(showingOnlyBranchesAt({ local: ["main"], remote: null }, { local: [], remote: ["origin/fix"] })).toEqual({
      local: [],
      remote: ["origin/fix"],
    });
  });
});
