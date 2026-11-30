import { describe, expect, it } from "vitest";
import type { GraphCommit, StashEntry } from "../ipc/RepoClient";
import { withStashRows } from "./graphStashRows";

function commit(id: string, parentIds: string[]): GraphCommit {
  return {
    id,
    shortId: id.slice(0, 7),
    summary: `commit ${id}`,
    authorName: "a",
    authorEmail: "a@b",
    timestamp: 100,
    authorTimestamp: 100,
    parentIds,
    branchRefs: [],
    remoteBranchRefs: [],
    tags: [],
  };
}

function stash(index: number, commitId: string, baseId: string | null): StashEntry {
  return {
    index,
    message: `On main: stash ${index}`,
    commitId,
    baseId,
    branch: "main",
    timestamp: 500 + index,
    fileCount: 1,
    hasStagedChanges: false,
  };
}

const history = [commit("c3", ["c2"]), commit("c2", ["c1"]), commit("c1", [])];

// #1254: a stash is drawn as a row of its own, attached to the commit it was made from.
describe("withStashRows", () => {
  it("puts each stash right above the commit it was made from, as a child of it", () => {
    const { commits, stashes } = withStashRows(history, [stash(0, "s0", "c2")]);

    expect(commits.map((row) => row.id)).toEqual(["c3", "s0", "c2", "c1"]);
    expect(commits[1]).toMatchObject({
      id: "s0",
      summary: "On main: stash 0",
      parentIds: ["c2"],
      timestamp: 500,
      authorTimestamp: 500,
      branchRefs: [],
      remoteBranchRefs: [],
      tags: [],
    });
    expect([...stashes.keys()]).toEqual(["s0"]);
    expect(stashes.get("s0")?.index).toBe(0);
  });

  it("lists several stashes of one commit newest first", () => {
    const { commits } = withStashRows(history, [stash(0, "s0", "c3"), stash(1, "s1", "c1"), stash(2, "s2", "c3")]);

    expect(commits.map((row) => row.id)).toEqual(["s0", "s2", "c3", "c2", "s1", "c1"]);
  });

  it("leaves out a stash whose commit isn't loaded or shown, until it is", () => {
    const stashes = [stash(0, "s0", "older"), stash(1, "s1", null)];

    const first = withStashRows(history, stashes);
    expect(first.commits).toBe(history);
    expect(first.stashes.size).toBe(0);

    const paged = withStashRows([...history, commit("older", [])], stashes);
    expect(paged.commits.map((row) => row.id)).toEqual(["c3", "c2", "c1", "s0", "older"]);
  });

  it("never shows a stash commit as a commit row twice", () => {
    const { commits } = withStashRows([commit("s0", ["c3"]), ...history], [stash(0, "s0", "c3")]);

    expect(commits.map((row) => row.id)).toEqual(["s0", "c3", "c2", "c1"]);
  });
});
