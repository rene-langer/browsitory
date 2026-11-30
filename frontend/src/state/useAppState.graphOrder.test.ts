import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { GraphCommit, GraphSelection } from "../ipc/RepoClient";
import { writeGraphOrder } from "../lib/graphPreferences";
import { graphPage } from "../test/fakeRepoClient";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

afterEach(() => localStorage.clear());

function commit(id: string): GraphCommit {
  return {
    id,
    shortId: id.slice(0, 7),
    summary: id,
    authorName: "a",
    authorEmail: "a@b",
    timestamp: 0,
    parentIds: [],
    branchRefs: [],
    remoteBranchRefs: [],
  };
}

/** A graph whose rows come in the order the selection asks for. */
function orderingClient() {
  const selections: GraphSelection[] = [];
  const client = transferClient({
    getCommitGraph: async (_repoPath, _limit, selection) => {
      selections.push(selection);
      return graphPage(selection.order === "AuthorDate" ? [commit("by-author"), commit("other")] : [commit("other"), commit("by-author")]);
    },
  });
  return { client, selections };
}

// #1255: Preferences → Graph → Commit order.
describe("useAppState graph order", () => {
  it("sends no order for the default one", async () => {
    const { client, selections } = orderingClient();
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(() => result.current.refresh());

    expect(selections.at(-1)).toEqual({ local: null, remote: [] });
  });

  it("reads the graph again in the order chosen", async () => {
    const { client, selections } = orderingClient();
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const reads = selections.length;

    act(() => writeGraphOrder("AuthorDate"));

    await waitFor(() => expect(selections.length).toBeGreaterThan(reads));
    expect(selections.at(-1)).toEqual({ local: null, remote: [], order: "AuthorDate" });
    await waitFor(() => expect(result.current.state.commits.map((row) => row.id)).toEqual(["by-author", "other"]));
  });
});
