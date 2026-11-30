import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { GraphCommit, StashEntry } from "../ipc/RepoClient";
import { writeShowGraphStashes } from "../lib/graphPreferences";
import { useGraphStashRows } from "./useGraphStashRows";

afterEach(() => localStorage.clear());

const base: GraphCommit = {
  id: "base",
  shortId: "base",
  summary: "base",
  authorName: "a",
  authorEmail: "a@b",
  timestamp: 0,
  parentIds: [],
  branchRefs: [],
  remoteBranchRefs: [],
};
const stash: StashEntry = {
  index: 0,
  message: "WIP on main: base",
  commitId: "stash",
  baseId: "base",
  branch: "main",
  timestamp: 1,
  fileCount: 1,
  hasStagedChanges: false,
};
const commits = [base];
const stashes = [stash];

// #1254: Preferences → Graph → Show stashes in the graph, on by default.
describe("useGraphStashRows", () => {
  it("draws the stashes by default and drops them when the preference is off", () => {
    const { result } = renderHook(() => useGraphStashRows(commits, stashes));
    expect(result.current.commits.map((row) => row.id)).toEqual(["stash", "base"]);
    expect([...result.current.stashes.keys()]).toEqual(["stash"]);

    act(() => writeShowGraphStashes(false));

    expect(result.current.commits).toBe(commits);
    expect(result.current.stashes.size).toBe(0);
  });

  it("keeps its result while neither the rows nor the stashes change", () => {
    const { result, rerender } = renderHook(() => useGraphStashRows(commits, stashes));
    const first = result.current;

    rerender();

    expect(result.current).toBe(first);
  });
});
