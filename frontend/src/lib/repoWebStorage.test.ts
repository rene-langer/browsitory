import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  canonicalizeRepoWebStorage,
  forgetRepoWebStorage,
  forgetRepoWebStorageExcept,
  moveRepoWebStorage,
} from "./repoWebStorage";
import { NOTHING, SOMETHING, rememberRepo, remembered } from "../test/rememberRepo";
import { writeAutoFetchOverride } from "./autoFetch";
import { readCommitDraft, writeCommitDraft } from "./commitDraftStorage";
import { RECORDED_MESSAGE_LIMIT, readCommitMessages, recordCommitMessage } from "./commitMessageHistory";
import { writeFetchPrune } from "./fetchPrune";
import { recordRecentBranch } from "./recentBranches";
import { RECENT_SEARCH_LIMIT, readRecentSearches, writeRecentSearches } from "./recentSearches";

describe("repository web storage (#1096)", () => {
  beforeEach(() => localStorage.clear());

  it("forgets everything one repository keeps, and only that", () => {
    rememberRepo("/repo/a");
    rememberRepo("/repo/a/b");
    rememberRepo("/repo/ab");
    localStorage.setItem("sidebar-width", "300");

    forgetRepoWebStorage("/repo/a");

    expect(remembered("/repo/a")).toEqual(NOTHING);
    expect(remembered("/repo/a/b")).toEqual(SOMETHING);
    expect(remembered("/repo/ab")).toEqual(SOMETHING);
    expect(localStorage.getItem("sidebar-width")).toBe("300");
  });

  it("forgets the repositories not kept, and leaves the rest of web storage alone", () => {
    rememberRepo("/repo/kept");
    rememberRepo("/repo/gone");
    rememberRepo("C:\\work\\gone");
    rememberRepo("C:\\work\\kept");
    localStorage.setItem("sidebar-width", "300");
    localStorage.setItem("forge-account.GitHub", "rene");
    localStorage.setItem("branchtree.folder.feature", "closed");

    forgetRepoWebStorageExcept(["/repo/kept", "C:\\work\\kept"]);

    expect(remembered("/repo/kept")).toEqual(SOMETHING);
    expect(remembered("C:\\work\\kept")).toEqual(SOMETHING);
    expect(remembered("/repo/gone")).toEqual(NOTHING);
    expect(remembered("C:\\work\\gone")).toEqual(NOTHING);
    expect(localStorage.length).toBe(3 + 2 * 7);
    expect(localStorage.getItem("sidebar-width")).toBe("300");
    expect(localStorage.getItem("forge-account.GitHub")).toBe("rene");
    expect(localStorage.getItem("branchtree.folder.feature")).toBe("closed");
  });

  it("forgets every repository when none is kept", () => {
    rememberRepo("/repo/a");
    rememberRepo("/repo/b");

    forgetRepoWebStorageExcept([]);

    expect(remembered("/repo/a")).toEqual(NOTHING);
    expect(remembered("/repo/b")).toEqual(NOTHING);
    expect(localStorage.length).toBe(0);
  });
});

// #230: what web storage keeps under one spelling of a repository moves to its canonical path.
describe("one identity per repository in web storage (#230)", () => {
  beforeEach(() => localStorage.clear());

  it("moves a spelling's entries to the repository's path", () => {
    rememberRepo("/link/app");
    localStorage.setItem("sidebar-width", "300");

    moveRepoWebStorage("/link/app", "/repos/app");

    expect(remembered("/repos/app")).toEqual(SOMETHING);
    expect(remembered("/link/app")).toEqual(NOTHING);
    expect(localStorage.getItem("sidebar-width")).toBe("300");
  });

  it("keeps the repository's own choices and draft, and adds the spelling's history after its own", () => {
    writeRecentSearches("/repos/app", ["own", "both"]);
    recordCommitMessage("/repos/app", "Own message");
    recordRecentBranch("/repos/app", "own-branch");
    writeFetchPrune("/repos/app", false);
    writeCommitDraft("/repos/app", { message: "own draft", lastSeeded: "" });
    writeRecentSearches("/link/app", ["both", "moved"]);
    recordCommitMessage("/link/app", "Moved message");
    recordRecentBranch("/link/app", "moved-branch");
    writeFetchPrune("/link/app", true);
    writeAutoFetchOverride("/link/app", 30);
    writeCommitDraft("/link/app", { message: "moved draft", lastSeeded: "" });

    moveRepoWebStorage("/link/app", "/repos/app");

    expect(remembered("/repos/app")).toEqual({
      searches: ["own", "both", "moved"],
      messages: ["Own message", "Moved message"],
      branches: ["own-branch", "moved-branch"],
      prune: false,
      autoFetch: 30,
      draft: "own draft",
      tagOrder: null,
    });
    expect(remembered("/link/app")).toEqual(NOTHING);
  });

  it("keeps each history within its limit", () => {
    const searches = (prefix: string) => Array.from({ length: RECENT_SEARCH_LIMIT }, (_, i) => `${prefix}${i}`);
    writeRecentSearches("/repos/app", searches("own"));
    writeRecentSearches("/link/app", searches("moved"));
    for (let i = 0; i < RECORDED_MESSAGE_LIMIT; i++) {
      recordCommitMessage("/repos/app", `own ${i}`);
      recordCommitMessage("/link/app", `moved ${i}`);
    }

    moveRepoWebStorage("/link/app", "/repos/app");

    expect(readRecentSearches("/repos/app")).toEqual(searches("own"));
    expect(readCommitMessages("/repos/app")).toHaveLength(RECORDED_MESSAGE_LIMIT);
    expect(readCommitMessages("/repos/app")[0]).toBe(`own ${RECORDED_MESSAGE_LIMIT - 1}`);
  });

  it("moving a path to itself changes nothing", () => {
    rememberRepo("/repos/app");

    moveRepoWebStorage("/repos/app", "/repos/app");

    expect(remembered("/repos/app")).toEqual(SOMETHING);
  });

  it("moves every saved spelling to its repository's path once, in sorted order", async () => {
    writeCommitDraft("/repos/app/", { message: "slash draft", lastSeeded: "" });
    writeCommitDraft("/link/app", { message: "link draft", lastSeeded: "" });
    writeRecentSearches("/repos/app/", ["slash"]);
    writeRecentSearches("/link/app", ["link"]);
    rememberRepo("/gone");
    rememberRepo("/repos/b");
    const canonicalRepoPaths = vi.fn(async (paths: string[]) =>
      paths.map((path) => (path === "/gone" ? null : path.startsWith("/repos/b") ? "/repos/b" : "/repos/app")),
    );

    await canonicalizeRepoWebStorage({ canonicalRepoPaths });

    expect([...canonicalRepoPaths.mock.calls[0][0]].sort()).toEqual(["/gone", "/link/app", "/repos/app/", "/repos/b"]);
    // "/link/app" sorts before "/repos/app/", so its draft wins and its searches come first.
    expect(readCommitDraft("/repos/app")?.message).toBe("link draft");
    expect(readRecentSearches("/repos/app")).toEqual(["link", "slash"]);
    expect(readCommitDraft("/link/app")).toBeUndefined();
    expect(readCommitDraft("/repos/app/")).toBeUndefined();
    expect(remembered("/gone")).toEqual(SOMETHING);
    expect(remembered("/repos/b")).toEqual(SOMETHING);

    rememberRepo("/link/later");
    await canonicalizeRepoWebStorage({ canonicalRepoPaths });

    expect(canonicalRepoPaths).toHaveBeenCalledOnce();
    expect(remembered("/link/later")).toEqual(SOMETHING);
  });

  it("asks nothing when web storage keeps nothing for any repository", async () => {
    localStorage.setItem("sidebar-width", "300");
    const canonicalRepoPaths = vi.fn(async (paths: string[]) => paths);

    await canonicalizeRepoWebStorage({ canonicalRepoPaths });

    expect(canonicalRepoPaths).not.toHaveBeenCalled();
  });

  it("leaves everything as it is when the paths can't be resolved, and tries again next time", async () => {
    rememberRepo("/link/app");
    const failing = vi.fn(async (): Promise<(string | null)[]> => {
      throw new Error("sidecar stopped");
    });

    await expect(canonicalizeRepoWebStorage({ canonicalRepoPaths: failing })).rejects.toThrow("sidecar stopped");
    expect(remembered("/link/app")).toEqual(SOMETHING);

    const canonicalRepoPaths = vi.fn(async (paths: string[]) => paths.map(() => "/repos/app"));
    await canonicalizeRepoWebStorage({ canonicalRepoPaths });

    expect(remembered("/repos/app")).toEqual(SOMETHING);
    expect(remembered("/link/app")).toEqual(NOTHING);
  });
});
