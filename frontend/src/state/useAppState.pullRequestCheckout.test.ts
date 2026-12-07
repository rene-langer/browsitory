import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { RepoError, type PullRequestCheckout, type PullRequestHead } from "../ipc/RepoClient";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

// #1348: Check out pull request and Fetch only.
describe("useAppState pull request checkout", () => {
  const checkout: PullRequestCheckout = {
    provider: "GitHub",
    number: 7,
    sourceBranch: "fix",
    sameRepository: true,
    headRepository: "acme/widget",
  };
  const head: PullRequestHead = {
    commitId: "c".repeat(40),
    refName: "refs/remotes/origin/pr/7",
    upstream: { remoteName: "origin", remoteBranch: "fix" },
  };

  it("fetches the pull request from the remote and answers its head", async () => {
    const fetchPullRequest = vi.fn(async () => head);
    const client = transferClient({ fetchPullRequest });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let answer: PullRequestHead | null = null;
    await act(async () => {
      answer = await result.current.fetchPullRequest("origin", checkout);
    });

    expect(fetchPullRequest).toHaveBeenCalledWith(TEST_REPO_PATH, "origin", checkout);
    expect(answer).toEqual(head);
    expect(result.current.state.pending).toBe(false);
  });

  it("answers null and shows why when the fetch fails", async () => {
    const fetchPullRequest = vi.fn(async () => {
      throw new RepoError("Other", "the remote has no refs/pull/7/head");
    });
    const client = transferClient({ fetchPullRequest });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let answer: PullRequestHead | null = head;
    await act(async () => {
      answer = await result.current.fetchPullRequest("origin", checkout);
    });

    expect(answer).toBeNull();
    expect(result.current.state.error).toContain("the remote has no refs/pull/7/head");
    expect(result.current.state.pending).toBe(false);
  });

  it("makes the branch with its upstream and switches to it", async () => {
    const setPullRequestBranch = vi.fn(async () => ({ name: "pr/7-fix", outcome: "Created" as const }));
    const switchBranch = vi.fn(async () => {});
    const client = transferClient({ setPullRequestBranch, switchBranch });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let answer = null;
    await act(async () => {
      answer = await result.current.checkoutPullRequestBranch(7, "fix", head, false);
    });

    expect(setPullRequestBranch).toHaveBeenCalledWith(
      TEST_REPO_PATH,
      7,
      "fix",
      head.commitId,
      { remoteName: "origin", remoteBranch: "fix" },
      false,
    );
    expect(switchBranch).toHaveBeenCalledWith(TEST_REPO_PATH, "pr/7-fix");
    expect(answer).toEqual({ name: "pr/7-fix", outcome: "Created" });
  });

  it.each(["UpToDate", "FastForwarded", "Reset"] as const)("switches to a branch that is %s", async (outcome) => {
    const setPullRequestBranch = vi.fn(async () => ({ name: "pr/7-fix", outcome }));
    const switchBranch = vi.fn(async () => {});
    const client = transferClient({ setPullRequestBranch, switchBranch });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(async () => {
      await result.current.checkoutPullRequestBranch(7, "fix", head, outcome === "Reset");
    });

    expect(switchBranch).toHaveBeenCalledWith(TEST_REPO_PATH, "pr/7-fix");
  });

  it("leaves a diverged branch for the caller to ask about", async () => {
    const setPullRequestBranch = vi.fn(async () => ({ name: "pr/7-fix", outcome: "Diverged" as const }));
    const switchBranch = vi.fn(async () => {});
    const client = transferClient({ setPullRequestBranch, switchBranch });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let answer = null;
    await act(async () => {
      answer = await result.current.checkoutPullRequestBranch(7, "fix", head, false);
    });

    expect(answer).toEqual({ name: "pr/7-fix", outcome: "Diverged" });
    expect(switchBranch).not.toHaveBeenCalled();
  });

  it("says a checked-out branch stays where it is, and doesn't switch", async () => {
    const setPullRequestBranch = vi.fn(async () => ({ name: "pr/7-fix", outcome: "CheckedOut" as const }));
    const switchBranch = vi.fn(async () => {});
    const client = transferClient({ setPullRequestBranch, switchBranch });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(async () => {
      await result.current.checkoutPullRequestBranch(7, "fix", head, false);
    });

    expect(switchBranch).not.toHaveBeenCalled();
    expect(result.current.state.error).toBe(
      "pr/7-fix is checked out, so it stays where it is. Merge refs/remotes/origin/pr/7 into it to update it.",
    );
  });
});
