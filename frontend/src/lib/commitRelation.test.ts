import { describe, expect, it } from "vitest";
import type { GraphCommit, UpstreamInfo } from "../ipc/RepoClient";
import { commitRelations } from "./commitRelation";

function commit(id: string, parentIds: string[], refs: Partial<GraphCommit> = {}): GraphCommit {
  return {
    id,
    shortId: id,
    summary: id,
    authorName: "A",
    authorEmail: "a@x",
    timestamp: 0,
    parentIds,
    branchRefs: [],
    remoteBranchRefs: [],
    ...refs,
  };
}

const upstream: UpstreamInfo = { localBranch: "main", remoteName: "origin", remoteBranch: "main", trackingName: "origin/main" };

// c3 (HEAD, main) → c2 → c1 (origin/main) → c0; s1 (side) → c1.
const graph = [
  commit("c3", ["c2"], { branchRefs: ["main"] }),
  commit("s1", ["c1"], { branchRefs: ["side"] }),
  commit("c2", ["c1"]),
  commit("c1", ["c0"], { remoteBranchRefs: ["origin/main"] }),
  commit("c0", []),
];

describe("commitRelations (#1393, #1398)", () => {
  it("lists the commits HEAD has, and of those the ones its upstream doesn't", () => {
    const relations = commitRelations(graph, "c3", upstream);
    expect([...relations.onHead].sort()).toEqual(["c0", "c1", "c2", "c3"]);
    expect([...(relations.unpushed ?? [])].sort()).toEqual(["c2", "c3"]);
  });

  it("finds a local upstream (remote .) among the local branches", () => {
    const local = commitRelations(
      [commit("c3", ["c2"]), commit("c2", ["c1"], { branchRefs: ["base"] }), commit("c1", [])],
      "c3",
      { localBranch: "main", remoteName: ".", remoteBranch: "base", trackingName: "base" },
    );
    expect([...(local.unpushed ?? [])]).toEqual(["c3"]);
  });

  it("knows no unpushed commits without an upstream or when its tip isn't in the graph", () => {
    expect(commitRelations(graph, "c3", null).unpushed).toBeNull();
    const gone = { ...upstream, trackingName: "origin/gone", remoteBranch: "gone" };
    expect(commitRelations(graph, "c3", gone).unpushed).toBeNull();
  });

  it("has nothing on HEAD without a HEAD commit", () => {
    expect(commitRelations(graph, null, upstream).onHead.size).toBe(0);
  });
});
