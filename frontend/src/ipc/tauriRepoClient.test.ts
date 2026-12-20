import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { error as logError } from "@tauri-apps/plugin-log";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { tauriRepoClient } from "./tauriRepoClient";
import { RepoError, type HeadInfo, type RebaseAbort, type RepoErrorKind } from "./RepoClient";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(),
  emit: vi.fn(async () => {}),
}));

vi.mock("@tauri-apps/plugin-log", () => ({
  error: vi.fn(async () => {}),
}));

// The webview's drag and drop events (#649): the handler `onDragDropEvent` was given.
const dragDrop = vi.hoisted(() => ({
  handler: null as null | ((event: { payload: unknown }) => void),
  unlisten: vi.fn(),
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (handler: (event: { payload: unknown }) => void) => {
      dragDrop.handler = handler;
      return dragDrop.unlisten;
    },
  }),
}));

const TEST_REPO_PATH = "/repo";

describe("tauriRepoClient remote URL validation", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockClear();
  });

  it.each([
    [
      "fetch URL passed to addRemote",
      () =>
        tauriRepoClient.addRemote(
          TEST_REPO_PATH,
          "origin",
          "https://user:secret@example.com/repo.git",
          null,
        ),
    ],
    [
      "push URL passed to updateRemoteUrls",
      () =>
        tauriRepoClient.updateRemoteUrls(
          TEST_REPO_PATH,
          "origin",
          "https://example.com/repo.git",
          "HTTPS://user@example.com/repo.git",
        ),
    ],
  ])("rejects HTTP(S) userinfo in the %s before invoking Tauri", async (_description, operation) => {
    await expect(async () => operation()).rejects.toThrow(
      "Remote URLs must not contain embedded credentials",
    );
    expect(invoke).not.toHaveBeenCalled();
  });
});

describe("tauriRepoClient failure logging", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(logError).mockClear();
  });

  it("writes logFrontendError calls into the Tauri plugin-log sink", async () => {
    await tauriRepoClient.logFrontendError("Uncaught error", new Error("boom"));

    expect(logError).toHaveBeenCalledWith("Uncaught error: Error: boom");
  });

  it("logs a failed invoke through the same sink and still rejects", async () => {
    vi.mocked(invoke).mockRejectedValue(new Error("backend exploded"));

    await expect(tauriRepoClient.getStatus(TEST_REPO_PATH)).rejects.toThrow("backend exploded");

    expect(logError).toHaveBeenCalledWith("IPC get_status failed: Error: backend exploded");
  });

  // #496: commands answer `{ kind, message }`; every method rejects with a `RepoError` whose
  // string is the message alone, as when commands answered a bare string.
  it("rejects with the command's error kind and message, and logs the payload", async () => {
    vi.mocked(invoke).mockRejectedValue({ kind: "WorkerStopped", message: "worker thread stopped" });

    const error: unknown = await tauriRepoClient.getStatus(TEST_REPO_PATH).catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(RepoError);
    expect((error as RepoError).kind).toBe("WorkerStopped");
    expect(String(error)).toBe("worker thread stopped");
    expect(logError).toHaveBeenCalledWith('IPC get_status failed: {"kind":"WorkerStopped","message":"worker thread stopped"}');
  });

  // #1056: a libgit2 error can name a credential-bearing URL (a remote added outside the app).
  it("redacts credentials from a failed invoke before logging it, and still rejects with them", async () => {
    const message = "failed to fetch 'https://ghp_secret@example.test/o/r.git'\nAuthorization: Bearer tok123";
    vi.mocked(invoke).mockRejectedValue({ kind: "Other", message });

    const error: unknown = await tauriRepoClient.getStatus(TEST_REPO_PATH).catch((caught: unknown) => caught);

    expect(String(error)).toBe(message);
    expect(logError).toHaveBeenCalledWith(
      `IPC get_status failed: {"kind":"Other","message":"failed to fetch 'https://***@example.test/o/r.git'\\nAuthorization: ***"}`,
    );
  });

  it("redacts credentials from logFrontendError calls", async () => {
    await tauriRepoClient.logFrontendError("Uncaught error", new Error("push to https://alice:pw@example.test/r failed"));

    expect(logError).toHaveBeenCalledWith("Uncaught error: Error: push to https://***@example.test/r failed");
  });

  it("reads a refused blame as BlameUnavailable (#1158)", async () => {
    const message = "This file is binary, so it has no line-by-line blame.";
    vi.mocked(invoke).mockRejectedValueOnce({ kind: "BlameUnavailable", message });

    const error: unknown = await tauriRepoClient.getBlame(TEST_REPO_PATH, "HEAD", "a.bin").catch((caught: unknown) => caught);

    expect((error as RepoError).kind).toBe("BlameUnavailable");
    expect(String(error)).toBe(message);
  });

  it.each(["LockHeld", "NotFastForward", "MissingObject"] as const)("reads a rejection of kind %s as that kind (#1033, #1472)", async (kind) => {
    vi.mocked(invoke).mockRejectedValueOnce({ kind, message: "raw" });

    const error: unknown = await tauriRepoClient.stageFile(TEST_REPO_PATH, "a.txt").catch((caught: unknown) => caught);

    expect(error).toEqual(new RepoError(kind, "raw"));
  });

  it("reads a refusing pre-rebase as HookFailed, its output as the message, and sends noVerify (#1360)", async () => {
    vi.mocked(invoke).mockRejectedValueOnce({ kind: "HookFailed", message: "published\n" });

    const error: unknown = await tauriRepoClient.startRebase(TEST_REPO_PATH, "main", []).catch((caught: unknown) => caught);

    expect(error).toEqual(new RepoError("HookFailed" as RepoErrorKind, "published\n"));
    vi.mocked(invoke).mockResolvedValue({ kind: "Done" });
    await tauriRepoClient.startRebase(TEST_REPO_PATH, "main", [], null, true);
    expect(invoke).toHaveBeenLastCalledWith("start_rebase", {
      repoPath: TEST_REPO_PATH,
      onto: "main",
      plan: [],
      edit: null,
      noVerify: true,
    });
    await tauriRepoClient.pullRebase(TEST_REPO_PATH, "refs/remotes/origin/main", false, true);
    expect(invoke).toHaveBeenLastCalledWith("pull_rebase", {
      repoPath: TEST_REPO_PATH,
      upstreamRef: "refs/remotes/origin/main",
      keepMerges: false,
      noVerify: true,
    });
    await tauriRepoClient.foldStagedInto(TEST_REPO_PATH, "c1", true);
    expect(invoke).toHaveBeenLastCalledWith("fold_staged_into", { repoPath: TEST_REPO_PATH, commitId: "c1", noVerify: true });
  });

  it("reads a bare string rejection, and a kind it doesn't know, as Other", async () => {
    vi.mocked(invoke).mockRejectedValueOnce("invalid args `repoPath` for command `get_status`");
    const bare: unknown = await tauriRepoClient.getStatus(TEST_REPO_PATH).catch((caught: unknown) => caught);
    expect(bare).toEqual(new RepoError("Other", "invalid args `repoPath` for command `get_status`"));
    expect((bare as RepoError).kind).toBe("Other");

    vi.mocked(invoke).mockRejectedValueOnce({ kind: "SomethingNew", message: "later backend" });
    const unknownKind: unknown = await tauriRepoClient.getStatus(TEST_REPO_PATH).catch((caught: unknown) => caught);
    expect((unknownKind as RepoError).kind).toBe("Other");
    expect(String(unknownKind)).toBe("later backend");
  });
});

describe("tauriRepoClient credentials", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("sends a token only as the direct save command argument", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);

    await tauriRepoClient.saveHttpsCredential(TEST_REPO_PATH, "origin", "rene", "token-123");

    expect(invoke).toHaveBeenCalledWith("save_https_credential", {
      repoPath: TEST_REPO_PATH,
      remoteName: "origin",
      username: "rene",
      token: "token-123",
    });
  });
});

describe("tauriRepoClient worktrees", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("maps worktree operations to their Tauri commands", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);

    await tauriRepoClient.listWorktrees(TEST_REPO_PATH);
    await tauriRepoClient.createWorktree(
      TEST_REPO_PATH,
      "feature-tree",
      "/repos/project-feature",
      "feature",
      null,
    );
    await tauriRepoClient.removeWorktree(TEST_REPO_PATH, "feature-tree");
    await tauriRepoClient.pruneWorktrees(TEST_REPO_PATH);

    expect(invoke).toHaveBeenNthCalledWith(1, "list_worktrees", { repoPath: TEST_REPO_PATH });
    expect(invoke).toHaveBeenNthCalledWith(2, "create_worktree", {
      repoPath: TEST_REPO_PATH,
      name: "feature-tree",
      path: "/repos/project-feature",
      branch: "feature",
      startPoint: null,
    });
    expect(invoke).toHaveBeenNthCalledWith(3, "remove_worktree", {
      repoPath: TEST_REPO_PATH,
      name: "feature-tree",
    });
    expect(invoke).toHaveBeenNthCalledWith(4, "prune_worktrees", { repoPath: TEST_REPO_PATH });
  });
});

describe("tauriRepoClient submodules", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("maps submodule operations to their Tauri commands", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);

    await tauriRepoClient.listSubmodules(TEST_REPO_PATH);
    await tauriRepoClient.initSubmodule(TEST_REPO_PATH, "deps/child");
    await tauriRepoClient.updateSubmodule(TEST_REPO_PATH, "deps/child", true);

    expect(invoke).toHaveBeenNthCalledWith(1, "list_submodules", { repoPath: TEST_REPO_PATH });
    expect(invoke).toHaveBeenNthCalledWith(2, "init_submodule", {
      repoPath: TEST_REPO_PATH,
      path: "deps/child",
    });
    expect(invoke).toHaveBeenNthCalledWith(3, "update_submodule", {
      repoPath: TEST_REPO_PATH,
      path: "deps/child",
      recursive: true,
    });
  });

  it("maps Add submodule and the section's actions to their Tauri commands (#1258, #1262)", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);

    await tauriRepoClient.addSubmodule(TEST_REPO_PATH, "https://example.test/lib.git", "libs/lib", "dev", {
      username: "alice",
      token: "tok",
    });
    await tauriRepoClient.syncSubmodules(TEST_REPO_PATH, true);
    await tauriRepoClient.initAllSubmodules(TEST_REPO_PATH, false);
    await tauriRepoClient.updateAllSubmodules(TEST_REPO_PATH, true);

    expect(invoke).toHaveBeenNthCalledWith(1, "add_submodule", {
      repoPath: TEST_REPO_PATH,
      url: "https://example.test/lib.git",
      path: "libs/lib",
      branch: "dev",
      https: { username: "alice", token: "tok" },
    });
    expect(invoke).toHaveBeenNthCalledWith(2, "sync_submodules", { repoPath: TEST_REPO_PATH, recursive: true });
    expect(invoke).toHaveBeenNthCalledWith(3, "init_all_submodules", { repoPath: TEST_REPO_PATH, recursive: false });
    expect(invoke).toHaveBeenNthCalledWith(4, "update_all_submodules", { repoPath: TEST_REPO_PATH, recursive: true });
  });
});

describe("tauriRepoClient reflog", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("maps reflog operations to their Tauri commands", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);

    await tauriRepoClient.listReflogRefs(TEST_REPO_PATH);
    await tauriRepoClient.getReflog(TEST_REPO_PATH, "HEAD", 201);
    await tauriRepoClient.restoreReflogEntry(TEST_REPO_PATH, "HEAD", "0123456789abcdef");

    expect(invoke).toHaveBeenNthCalledWith(1, "list_reflog_refs", { repoPath: TEST_REPO_PATH });
    expect(invoke).toHaveBeenNthCalledWith(2, "get_reflog", {
      repoPath: TEST_REPO_PATH,
      reference: "HEAD",
      limit: 201,
    });
    expect(invoke).toHaveBeenNthCalledWith(3, "restore_reflog_entry", {
      repoPath: TEST_REPO_PATH,
      reference: "HEAD",
      newId: "0123456789abcdef",
    });
  });
});

describe("tauriRepoClient merge and stash options", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("invokes the merge and stash option commands", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);
    const options = { fastForward: "Never", squash: false } as const;
    vi.mocked(invoke).mockResolvedValueOnce({ kind: "Merged" });
    await expect(tauriRepoClient.mergeBranch("/repo", "feature", options)).resolves.toEqual({ kind: "Merged" });
    expect(invoke).toHaveBeenLastCalledWith("start_merge", { repoPath: "/repo", branchName: "feature", options });

    vi.mocked(invoke).mockResolvedValueOnce(options);
    await expect(tauriRepoClient.getMergeOptions("/repo")).resolves.toEqual(options);
    expect(invoke).toHaveBeenLastCalledWith("get_merge_options", { repoPath: "/repo" });
    await tauriRepoClient.setMergeOptions("/repo", options);
    expect(invoke).toHaveBeenLastCalledWith("set_merge_options", { repoPath: "/repo", options });

    const stash = { message: "m", keepIndex: false, includeUntracked: true, paths: ["a.txt"] };
    await tauriRepoClient.saveStash("/repo", stash);
    expect(invoke).toHaveBeenLastCalledWith("save_stash", { repoPath: "/repo", options: stash });
    await tauriRepoClient.applyStash("/repo", 1, "s1", true);
    expect(invoke).toHaveBeenLastCalledWith("apply_stash", { repoPath: "/repo", index: 1, commitId: "s1", restoreIndex: true });
    await tauriRepoClient.popStash("/repo", 0, "s0", false);
    expect(invoke).toHaveBeenLastCalledWith("pop_stash", { repoPath: "/repo", index: 0, commitId: "s0", restoreIndex: false });
    await tauriRepoClient.dropStash("/repo", 2, "s2");
    expect(invoke).toHaveBeenLastCalledWith("drop_stash", { repoPath: "/repo", index: 2, commitId: "s2" });
    await tauriRepoClient.getStashFiles("/repo", "abc");
    expect(invoke).toHaveBeenLastCalledWith("get_stash_files", { repoPath: "/repo", commitId: "abc" });
  });
});

describe("tauriRepoClient transfer progress subscription", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(listen).mockReset();
  });

  it("waits for both transfer listeners before invoking a fetch", async () => {
    let resolveProgress!: (unlisten: () => void) => void;
    let resolveCompleted!: (unlisten: () => void) => void;
    vi.mocked(listen).mockImplementation((event) =>
      new Promise((resolve) => {
        if (event === "transfer-progress") resolveProgress = resolve;
        if (event === "transfer-complete") resolveCompleted = resolve;
      }),
    );
    vi.mocked(invoke).mockResolvedValue("fetch-42");

    tauriRepoClient.subscribeTransferProgress(() => {});
    const fetch = tauriRepoClient.fetchRemote(TEST_REPO_PATH, "origin", null);
    await Promise.resolve();
    expect(invoke).not.toHaveBeenCalled();

    resolveProgress(() => {});
    await Promise.resolve();
    expect(invoke).not.toHaveBeenCalled();

    resolveCompleted(() => {});
    await expect(fetch).resolves.toBe("fetch-42");
    expect(invoke).toHaveBeenCalledWith("fetch_remote", {
      repoPath: TEST_REPO_PATH,
      remoteName: "origin",
      prune: null,
    });
  });

  it("invokes the new transfer commands with camelCase arguments once the listeners are ready", async () => {
    vi.mocked(listen).mockResolvedValue(() => {});
    vi.mocked(invoke).mockResolvedValue("op-1");
    tauriRepoClient.subscribeTransferProgress(() => {});

    await tauriRepoClient.fetchRemote(TEST_REPO_PATH, "origin", false);
    expect(invoke).toHaveBeenLastCalledWith("fetch_remote", { repoPath: TEST_REPO_PATH, remoteName: "origin", prune: false });
    await tauriRepoClient.fetchAllRemotes(TEST_REPO_PATH, true);
    expect(invoke).toHaveBeenLastCalledWith("fetch_all_remotes", { repoPath: TEST_REPO_PATH, prune: true });
    await tauriRepoClient.backgroundFetch(TEST_REPO_PATH, null, 10);
    expect(invoke).toHaveBeenLastCalledWith("background_fetch", { repoPath: TEST_REPO_PATH, prune: null, intervalMinutes: 10 });
    await tauriRepoClient.pushBranch(TEST_REPO_PATH, "origin", "topic", "published", true, false);
    expect(invoke).toHaveBeenLastCalledWith("push_branch", {
      repoPath: TEST_REPO_PATH,
      remoteName: "origin",
      localBranch: "topic",
      remoteBranch: "published",
      setUpstream: true,
      noVerify: false,
    });
    await tauriRepoClient.deleteRemoteBranch(TEST_REPO_PATH, "origin", "topic", true);
    expect(invoke).toHaveBeenLastCalledWith("delete_remote_branch", {
      repoPath: TEST_REPO_PATH,
      remoteName: "origin",
      branchName: "topic",
      noVerify: true,
    });
    await tauriRepoClient.deleteRemoteTag(TEST_REPO_PATH, "origin", "v1", false);
    expect(invoke).toHaveBeenLastCalledWith("delete_remote_tag", {
      repoPath: TEST_REPO_PATH,
      remoteName: "origin",
      tagName: "v1",
      noVerify: false,
    });
    await tauriRepoClient.pushTags(TEST_REPO_PATH, "origin", ["v1"], true);
    expect(invoke).toHaveBeenLastCalledWith("push_tags", {
      repoPath: TEST_REPO_PATH,
      remoteName: "origin",
      names: ["v1"],
      noVerify: true,
    });
    await tauriRepoClient.pushCurrentBranch(TEST_REPO_PATH, "origin", false);
    expect(invoke).toHaveBeenLastCalledWith("push_current_branch", {
      repoPath: TEST_REPO_PATH,
      remoteName: "origin",
      noVerify: false,
    });
  });

  it("commits with noVerify and returns the outcome", async () => {
    vi.mocked(invoke).mockResolvedValue({ kind: "HookFailed", hook: "pre-commit", output: "no\n" });

    await expect(tauriRepoClient.commit(TEST_REPO_PATH, "msg", true)).resolves.toEqual({
      kind: "HookFailed",
      hook: "pre-commit",
      output: "no\n",
    });
    expect(invoke).toHaveBeenCalledWith("commit", { repoPath: TEST_REPO_PATH, message: "msg", noVerify: true, trailers: [] });
  });

  it("passes commit trailers and amend options through, with explicit defaults", async () => {
    vi.mocked(invoke).mockResolvedValue({ kind: "Committed", commitId: "c" });
    const trailers = [{ key: "Co-authored-by", value: "Ada <ada@x.org>" }];
    await tauriRepoClient.commit("/r", "m", false, trailers);
    expect(invoke).toHaveBeenLastCalledWith("commit", { repoPath: "/r", message: "m", noVerify: false, trailers });
    await tauriRepoClient.amendCommit("/r", "m", true, { author: { name: "Ada", email: "ada@x.org" }, trailers });
    expect(invoke).toHaveBeenLastCalledWith("amend_commit", {
      repoPath: "/r",
      message: "m",
      noVerify: true,
      author: { name: "Ada", email: "ada@x.org" },
      trailers,
    });
  });

  // Reword… on HEAD (#981): `messageOnly` goes on the wire only when set.
  it("sends amendCommit's messageOnly only when it is set", async () => {
    vi.mocked(invoke).mockResolvedValue({ kind: "Committed", commitId: "c" });
    await tauriRepoClient.amendCommit("/r", "m", false, { author: null, trailers: [], messageOnly: true });
    expect(invoke).toHaveBeenLastCalledWith("amend_commit", {
      repoPath: "/r",
      message: "m",
      noVerify: false,
      author: null,
      trailers: [],
      messageOnly: true,
    });
    await tauriRepoClient.amendCommit("/r", "m", false, { author: null, trailers: [], messageOnly: false });
    expect(invoke).toHaveBeenLastCalledWith("amend_commit", {
      repoPath: "/r",
      message: "m",
      noVerify: false,
      author: null,
      trailers: [],
    });
  });

  // Sign off (#1299): `signOff` goes on the wire only when set, for commit and amend.
  it("sends signOff only when it is set", async () => {
    vi.mocked(invoke).mockResolvedValue({ kind: "Committed", commitId: "c" });
    await tauriRepoClient.commit("/r", "m", false, [], true);
    expect(invoke).toHaveBeenLastCalledWith("commit", { repoPath: "/r", message: "m", noVerify: false, trailers: [], signOff: true });
    await tauriRepoClient.commit("/r", "m", false, [], false);
    expect(invoke).toHaveBeenLastCalledWith("commit", { repoPath: "/r", message: "m", noVerify: false, trailers: [] });
    await tauriRepoClient.amendCommit("/r", "m", false, { author: null, trailers: [], signOff: true });
    expect(invoke).toHaveBeenLastCalledWith("amend_commit", {
      repoPath: "/r",
      message: "m",
      noVerify: false,
      author: null,
      trailers: [],
      signOff: true,
    });
  });

  // Commit all and a commit with no changes (#1349): sent only when set.
  it("sends all and allowEmpty only when they are set", async () => {
    vi.mocked(invoke).mockResolvedValue({ kind: "Committed", commitId: "c" });
    await tauriRepoClient.commit("/r", "m", false, [], false, { all: true });
    expect(invoke).toHaveBeenLastCalledWith("commit", { repoPath: "/r", message: "m", noVerify: false, trailers: [], all: true });
    await tauriRepoClient.commit("/r", "m", false, [], true, { allowEmpty: true });
    expect(invoke).toHaveBeenLastCalledWith("commit", {
      repoPath: "/r",
      message: "m",
      noVerify: false,
      trailers: [],
      signOff: true,
      allowEmpty: true,
    });
    await tauriRepoClient.commit("/r", "m", false, [], false, {});
    expect(invoke).toHaveBeenLastCalledWith("commit", { repoPath: "/r", message: "m", noVerify: false, trailers: [] });
  });

  // Record origin and apply without committing (#1350).
  it("sends recordOrigin only when set, and invokes apply_without_commit", async () => {
    vi.mocked(invoke).mockResolvedValue({ kind: "Committed", commitId: "c" });
    await tauriRepoClient.cherryPick("/r", "a", null, true);
    expect(invoke).toHaveBeenLastCalledWith("cherry_pick", { repoPath: "/r", commitId: "a", mainline: null, recordOrigin: true });
    await tauriRepoClient.cherryPick("/r", "a", 1);
    expect(invoke).toHaveBeenLastCalledWith("cherry_pick", { repoPath: "/r", commitId: "a", mainline: 1 });
    await tauriRepoClient.cherryPickMany("/r", ["a", "b"], true);
    expect(invoke).toHaveBeenLastCalledWith("cherry_pick_many", { repoPath: "/r", commitIds: ["a", "b"], recordOrigin: true });
    vi.mocked(invoke).mockResolvedValue({ kind: "Staged" });
    await expect(tauriRepoClient.applyWithoutCommit("/r", "Revert", ["a", "b"], null, false)).resolves.toEqual({
      kind: "Staged",
    });
    expect(invoke).toHaveBeenLastCalledWith("apply_without_commit", {
      repoPath: "/r",
      kind: "Revert",
      commitIds: ["a", "b"],
      mainline: null,
      recordOrigin: false,
    });
  });

  // Branch from stash (#1300).
  it("invokes branch_from_stash with the name, index and the stash's commit", async () => {
    vi.mocked(invoke).mockResolvedValue({ kind: "Applied" });
    await expect(tauriRepoClient.branchFromStash("/r", "topic", 1, "s1")).resolves.toEqual({ kind: "Applied" });
    expect(invoke).toHaveBeenLastCalledWith("branch_from_stash", { repoPath: "/r", name: "topic", index: 1, commitId: "s1" });
  });

  it("invokes the file sides, recent authors and commit message settings commands", async () => {
    vi.mocked(invoke).mockResolvedValue(null);
    await tauriRepoClient.getFileSides("/r", "a.png", { kind: "Unstaged" });
    expect(invoke).toHaveBeenLastCalledWith("get_file_sides", { repoPath: "/r", path: "a.png", source: { kind: "Unstaged" } });
    await tauriRepoClient.getCommitTree("/r", "c", "", "main");
    expect(invoke).toHaveBeenLastCalledWith("get_commit_tree", { repoPath: "/r", commitId: "c", dir: "", filter: "main" });
    await tauriRepoClient.getFileAtCommit("/r", "c", "a.txt");
    expect(invoke).toHaveBeenLastCalledWith("get_file_at_commit", { repoPath: "/r", commitId: "c", path: "a.txt" });
    await tauriRepoClient.saveFileVersion("/r", "c", "a.txt");
    expect(invoke).toHaveBeenLastCalledWith("save_file_version", { repoPath: "/r", commitId: "c", path: "a.txt" });
    await tauriRepoClient.restoreFileVersion("/r", "c", "a.txt");
    expect(invoke).toHaveBeenLastCalledWith("restore_file_version", { repoPath: "/r", commitId: "c", path: "a.txt" });
    await tauriRepoClient.listRecentAuthors("/r");
    expect(invoke).toHaveBeenLastCalledWith("list_recent_authors", { repoPath: "/r" });
    await tauriRepoClient.listRepoAliases();
    expect(invoke).toHaveBeenLastCalledWith("list_repo_aliases", undefined);
    await tauriRepoClient.setRepoAlias("/r", null);
    expect(invoke).toHaveBeenLastCalledWith("set_repo_alias", { repoPath: "/r", alias: null });
    await tauriRepoClient.getCommitMessageSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_commit_message_settings", undefined);
    await tauriRepoClient.getFetchSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_fetch_settings", undefined);
    await tauriRepoClient.setFetchSettings({ autoFetchMinutes: 30 });
    expect(invoke).toHaveBeenLastCalledWith("set_fetch_settings", { settings: { autoFetchMinutes: 30 } });
    // #898: the keyboard shortcuts in config.toml.
    await tauriRepoClient.getKeybindingSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_keybinding_settings", undefined);
    await tauriRepoClient.setKeybindingSettings({ overrides: { refresh: ["F4"] } });
    expect(invoke).toHaveBeenLastCalledWith("set_keybinding_settings", { settings: { overrides: { refresh: ["F4"] } } });
    await tauriRepoClient.getAppearanceSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_appearance_settings", undefined);
    await tauriRepoClient.setAppearanceSettings({ codeFont: "Mono", codeFontSize: 14, uiSize: "Large", tabSize: 2, dateFormat: "System" });
    expect(invoke).toHaveBeenLastCalledWith("set_appearance_settings", {
      settings: { codeFont: "Mono", codeFontSize: 14, uiSize: "Large", tabSize: 2, dateFormat: "System" },
    });
    await tauriRepoClient.listFontFamilies();
    expect(invoke).toHaveBeenLastCalledWith("list_font_families", undefined);
    await tauriRepoClient.getUpdateSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_update_settings", undefined);
    await tauriRepoClient.setUpdateSettings({ checkAutomatically: false });
    expect(invoke).toHaveBeenLastCalledWith("set_update_settings", { settings: { checkAutomatically: false } });
    await tauriRepoClient.setCommitMessageSettings({ summaryLimit: 60, bodyRulers: [80], showRuler: false, spellCheck: true });
    expect(invoke).toHaveBeenLastCalledWith("set_commit_message_settings", {
      settings: { summaryLimit: 60, bodyRulers: [80], showRuler: false, spellCheck: true },
    });
  });

  it("forwards hook-progress events and unregisters", async () => {
    const unlisten = vi.fn();
    let hookListener: ((event: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, listener) => {
      if (event === "hook-progress") hookListener = listener as typeof hookListener;
      return unlisten;
    });
    const received = vi.fn();

    const unsubscribe = tauriRepoClient.subscribeHookProgress(received);
    await vi.waitFor(() => expect(hookListener).toBeDefined());
    const payload = { repoPath: "/r", operationId: "commit-1", hook: "pre-commit", phase: "Started", source: "Commit" };
    hookListener?.({ payload });
    expect(received).toHaveBeenCalledWith(payload);

    await vi.waitFor(() => {
      unsubscribe();
      expect(unlisten).toHaveBeenCalled();
    });
  });

  it("forwards repo-watch events and unregisters (#756)", async () => {
    const unlisten = vi.fn();
    let watchListener: ((event: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, listener) => {
      if (event === "repo-watch") watchListener = listener as typeof watchListener;
      return unlisten;
    });
    const received = vi.fn();

    const unsubscribe = tauriRepoClient.subscribeRepoWatch(received);
    await vi.waitFor(() => expect(watchListener).toBeDefined());
    const payload = { repoPath: "/r", kind: "Stopped" };
    watchListener?.({ payload });
    expect(received).toHaveBeenCalledWith(payload);

    await vi.waitFor(() => {
      unsubscribe();
      expect(unlisten).toHaveBeenCalled();
    });
  });

  it("lists the operation log, a page before an id (#888)", async () => {
    vi.mocked(invoke).mockResolvedValue({ repo: "/r", entries: [], hasMore: false });

    await tauriRepoClient.listOperations("/r", null, 50);
    expect(invoke).toHaveBeenLastCalledWith("list_operations", { repoPath: "/r", before: null, limit: 50 });
    await tauriRepoClient.listOperations("/r", 42, 10);
    expect(invoke).toHaveBeenLastCalledWith("list_operations", { repoPath: "/r", before: 42, limit: 10 });
  });

  it("forwards operation-log events and unregisters (#888)", async () => {
    const unlisten = vi.fn();
    let logListener: ((event: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, listener) => {
      if (event === "operation-log") logListener = listener as typeof logListener;
      return unlisten;
    });
    const received = vi.fn();

    const unsubscribe = tauriRepoClient.subscribeOperationLog(received);
    await vi.waitFor(() => expect(logListener).toBeDefined());
    const payload = { repo: "/r", entryId: 7 };
    logListener?.({ payload });
    expect(received).toHaveBeenCalledWith(payload);

    await vi.waitFor(() => {
      unsubscribe();
      expect(unlisten).toHaveBeenCalled();
    });
  });

  it("forwards archive-progress events and unregisters (#1303)", async () => {
    const unlisten = vi.fn();
    let progressListener: ((event: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, listener) => {
      if (event === "archive-progress") progressListener = listener as typeof progressListener;
      return unlisten;
    });
    const received = vi.fn();

    const unsubscribe = tauriRepoClient.subscribeArchiveProgress(received);
    await vi.waitFor(() => expect(progressListener).toBeDefined());
    const payload = { operationId: "export-1", done: 3, total: 10 };
    progressListener?.({ payload });
    expect(received).toHaveBeenCalledWith(payload);

    await vi.waitFor(() => {
      unsubscribe();
      expect(unlisten).toHaveBeenCalled();
    });
  });

  it("invokes cancel_transfer without waiting for the transfer listeners", async () => {
    // Unlike fetch/push/pull this starts no transfer, so it must not be gated on the listener
    // handshake — a cancel that waited for listeners that never resolve could never be sent.
    vi.mocked(listen).mockImplementation(() => new Promise(() => {}));
    vi.mocked(invoke).mockResolvedValue(null);

    tauriRepoClient.subscribeTransferProgress(() => {});
    await expect(
      tauriRepoClient.cancelTransfer(TEST_REPO_PATH, "fetch-42"),
    ).resolves.toBeNull();

    expect(invoke).toHaveBeenCalledWith("cancel_transfer", {
      repoPath: TEST_REPO_PATH,
      operationId: "fetch-42",
    });
  });

  // #504: the force push emits transfer events and these commands emit hook events, like the
  // fetches and commit, but didn't wait for the listeners.
  it.each([
    ["forcePushCurrentBranch", "subscribeTransferProgress", () => tauriRepoClient.forcePushCurrentBranch("/r", "origin", false, [])],
    ["switchBranch", "subscribeHookProgress", () => tauriRepoClient.switchBranch("/r", "topic")],
    ["checkoutCommit", "subscribeHookProgress", () => tauriRepoClient.checkoutCommit("/r", "abc")],
    ["bisectStart", "subscribeHookProgress", () => tauriRepoClient.bisectStart("/r", "abc", null)],
    ["bisectMark", "subscribeHookProgress", () => tauriRepoClient.bisectMark("/r", "Good", "abc")],
    ["bisectReset", "subscribeHookProgress", () => tauriRepoClient.bisectReset("/r")],
    ["mergeBranch", "subscribeHookProgress", () => tauriRepoClient.mergeBranch("/r", "topic", { fastForward: "Allow", squash: false })],
    ["cherryPick", "subscribeHookProgress", () => tauriRepoClient.cherryPick("/r", "abc")],
    ["revertCommit", "subscribeHookProgress", () => tauriRepoClient.revertCommit("/r", "abc")],
    ["cherryPickMany", "subscribeHookProgress", () => tauriRepoClient.cherryPickMany("/r", ["abc"])],
    ["revertMany", "subscribeHookProgress", () => tauriRepoClient.revertMany("/r", ["abc"])],
    ["continueSequence", "subscribeHookProgress", () => tauriRepoClient.continueSequence("/r")],
  ] as const)("%s waits for the %s listeners", async (_method, subscribe, send) => {
    const registrations: Array<(unlisten: () => void) => void> = [];
    vi.mocked(listen).mockImplementation(() => new Promise((resolve) => registrations.push(resolve)));
    vi.mocked(invoke).mockResolvedValue(null);

    tauriRepoClient[subscribe](() => {});
    const call = send();
    await Promise.resolve();
    expect(invoke).not.toHaveBeenCalled();

    for (const register of registrations) register(() => {});
    await call;
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("normalizes progress events and unregisters its listeners", async () => {
    const unlisten = vi.fn();
    let progressListener: ((event: { payload: unknown }) => void) | undefined;
    let completedListener: ((event: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, listener) => {
      if (event === "transfer-progress") progressListener = listener as typeof progressListener;
      if (event === "transfer-complete") completedListener = listener as typeof completedListener;
      return unlisten;
    });
    const received = vi.fn();

    const unsubscribe = tauriRepoClient.subscribeTransferProgress(received);
    await vi.waitFor(() => expect(progressListener).toBeDefined());
    await vi.waitFor(() => expect(completedListener).toBeDefined());
    progressListener?.({
      payload: {
        operationId: "fetch-42",
        operation: "Fetch",
        phase: "Receiving",
        errorKind: null,
        current: 2,
        total: 4,
        receivedBytes: 1024,
        message: null,
        hookOutput: null,
      },
    });
    completedListener?.({
      payload: {
        operationId: "fetch-42",
        operation: "Fetch",
        phase: "Completed",
        errorKind: null,
        current: 4,
        total: 4,
        receivedBytes: 1024,
        message: null,
        hookOutput: null,
      },
    });

    expect(received).toHaveBeenNthCalledWith(1, {
      operationId: "fetch-42",
      operation: "Fetch",
      phase: "Receiving",
      errorKind: null,
      current: 2,
      total: 4,
      receivedBytes: 1024,
      message: null,
      hookOutput: null,
    });
    expect(received).toHaveBeenNthCalledWith(2, {
      operationId: "fetch-42",
      operation: "Fetch",
      phase: "Completed",
      errorKind: null,
      current: 4,
      total: 4,
      receivedBytes: 1024,
      message: null,
      hookOutput: null,
    });

    unsubscribe();
    expect(unlisten).toHaveBeenCalledTimes(2);
  });

  it("sends mainline and the sequence and whole-file methods", async () => {
    vi.mocked(invoke).mockResolvedValue({ kind: "Committed", commitId: "c" });
    await tauriRepoClient.revertCommit("/r", "m", 2);
    expect(invoke).toHaveBeenLastCalledWith("revert_commit", { repoPath: "/r", commitId: "m", mainline: 2 });
    await tauriRepoClient.cherryPick("/r", "m", 1);
    expect(invoke).toHaveBeenLastCalledWith("cherry_pick", { repoPath: "/r", commitId: "m", mainline: 1 });

    vi.mocked(invoke).mockResolvedValue({ kind: "Completed", applied: 2, skipped: [] });
    await expect(tauriRepoClient.cherryPickMany("/r", ["a", "b"])).resolves.toEqual({
      kind: "Completed",
      applied: 2,
      skipped: [],
    });
    expect(invoke).toHaveBeenLastCalledWith("cherry_pick_many", { repoPath: "/r", commitIds: ["a", "b"] });
    await tauriRepoClient.revertMany("/r", ["a"]);
    expect(invoke).toHaveBeenLastCalledWith("revert_many", { repoPath: "/r", commitIds: ["a"] });
    await tauriRepoClient.continueSequence("/r");
    expect(invoke).toHaveBeenLastCalledWith("continue_sequence", { repoPath: "/r", noVerify: false });
    await tauriRepoClient.continueSequence("/r", true);
    expect(invoke).toHaveBeenLastCalledWith("continue_sequence", { repoPath: "/r", noVerify: true });
    vi.mocked(invoke).mockResolvedValue({ rewound: true });
    await expect(tauriRepoClient.abortSequence("/r")).resolves.toEqual({ rewound: true });
    expect(invoke).toHaveBeenLastCalledWith("abort_sequence", { repoPath: "/r", confirmed: null });
    const confirmed = { headId: "h", startedAt: "s", rewinds: true, commitsToRemove: 2, pausedOnConflict: false };
    await tauriRepoClient.abortSequence("/r", confirmed);
    expect(invoke).toHaveBeenLastCalledWith("abort_sequence", { repoPath: "/r", confirmed });

    vi.mocked(invoke).mockResolvedValue(null);
    await tauriRepoClient.resolveWholeFile("/r", "a.txt", "Ours");
    expect(invoke).toHaveBeenLastCalledWith("resolve_whole_file", { repoPath: "/r", path: "a.txt", side: "Ours" });
    vi.mocked(invoke).mockResolvedValueOnce({ leftOut: ["link"] });
    await expect(tauriRepoClient.resolveWholeFiles("/r", ["a.txt", "link"], "Theirs")).resolves.toEqual({ leftOut: ["link"] });
    expect(invoke).toHaveBeenLastCalledWith("resolve_whole_files", { repoPath: "/r", paths: ["a.txt", "link"], side: "Theirs" });
  });

  it("invokes the history-rewrite commands with camelCase args", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);
    await tauriRepoClient.cherryPick("/repo", "abc");
    expect(invoke).toHaveBeenLastCalledWith("cherry_pick", { repoPath: "/repo", commitId: "abc", mainline: null });
    await tauriRepoClient.revertCommit("/repo", "abc");
    expect(invoke).toHaveBeenLastCalledWith("revert_commit", { repoPath: "/repo", commitId: "abc", mainline: null });
    await tauriRepoClient.resetToCommit("/repo", "abc", "hard");
    expect(invoke).toHaveBeenLastCalledWith("reset_to_commit", { repoPath: "/repo", commitId: "abc", mode: "hard" });
    await tauriRepoClient.checkoutCommit("/repo", "abc");
    expect(invoke).toHaveBeenLastCalledWith("checkout_commit", { repoPath: "/repo", commitId: "abc" });
    await tauriRepoClient.bisectStart("/repo", "bad1", "good1");
    expect(invoke).toHaveBeenLastCalledWith("bisect_start", { repoPath: "/repo", bad: "bad1", good: "good1" });
    await tauriRepoClient.bisectStart("/repo", "bad1", null);
    expect(invoke).toHaveBeenLastCalledWith("bisect_start", { repoPath: "/repo", bad: "bad1", good: null });
    await tauriRepoClient.bisectMark("/repo", "Skip", "abc");
    expect(invoke).toHaveBeenLastCalledWith("bisect_mark", { repoPath: "/repo", mark: "Skip", commitId: "abc" });
    await tauriRepoClient.bisectReset("/repo");
    expect(invoke).toHaveBeenLastCalledWith("bisect_reset", { repoPath: "/repo" });
    await tauriRepoClient.amendCommit("/repo", "msg", false);
    expect(invoke).toHaveBeenLastCalledWith("amend_commit", { repoPath: "/repo", message: "msg", noVerify: false, author: null, trailers: [] });
    await tauriRepoClient.getCommitSignature("/repo", "abc");
    expect(invoke).toHaveBeenLastCalledWith("get_commit_signature", { repoPath: "/repo", commitId: "abc" });
    await tauriRepoClient.getUndoState("/repo");
    expect(invoke).toHaveBeenLastCalledWith("get_undo_state", { repoPath: "/repo" });
    await tauriRepoClient.undo("/repo");
    expect(invoke).toHaveBeenLastCalledWith("undo_last", { repoPath: "/repo" });
    // #1490: the step the Undo is meant for.
    await tauriRepoClient.undo("/repo", "c1");
    expect(invoke).toHaveBeenLastCalledWith("undo_last", { repoPath: "/repo", expected: "c1" });
    await tauriRepoClient.redo("/repo");
    expect(invoke).toHaveBeenLastCalledWith("redo_last", { repoPath: "/repo" });
    await tauriRepoClient.getHeadInfo("/repo");
    expect(invoke).toHaveBeenLastCalledWith("get_head_info", { repoPath: "/repo" });
    await tauriRepoClient.forcePushCurrentBranch("/repo", "origin", true, [{ destination: "refs/heads/main", tip: "abc" }]);
    expect(invoke).toHaveBeenLastCalledWith("force_push_current_branch", { repoPath: "/repo", remoteName: "origin", noVerify: true, leases: [{ destination: "refs/heads/main", tip: "abc" }] });
  });
});

describe("tauriRepoClient rebase wiring", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("abortRebase resolves to the restored flag", async () => {
    const abort: RebaseAbort = { restored: false };
    vi.mocked(invoke).mockResolvedValue(abort);
    await expect(tauriRepoClient.abortRebase("/r")).resolves.toEqual({ restored: false });
    expect(invoke).toHaveBeenLastCalledWith("abort_rebase", { repoPath: "/r" });
  });

  it("getHeadInfo passes rebase through, including a diverged reason", async () => {
    const head: HeadInfo = {
      headId: "abc",
      detachedAt: "abc",
      headPushed: false,
      operation: "CherryPick",
      operationLeftover: false,
      squashMessage: null,
      commitHooks: [],
      sequence: null,
      rebase: {
        branch: "main",
        onto: "def",
        currentStep: 1,
        totalSteps: 2,
        editing: null, splitParts: 0,
        health: { kind: "Diverged", reason: "BranchMissing" },
      },
      bisect: { startedFrom: "main", termBad: "bad", termGood: "good", bad: null, good: [], skipped: [], firstBad: null, possibleFirstBad: [], progress: null, terminalOnly: false },
      terminalSequence: {
        kind: "CherryPick",
        pausedOnConflict: false,
        startedAt: "abc",
        startedAtSummary: "X",
        rewinds: true,
        commitsToRemove: 1,
      },
      terminalRebase: { kind: "Rebase", branch: "topic", onto: "def", currentStep: 2, totalSteps: 3 },
    };
    vi.mocked(invoke).mockResolvedValue(head);
    await expect(tauriRepoClient.getHeadInfo("/r")).resolves.toEqual(head);
  });
});

describe("tauriRepoClient diff pane commands", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockResolvedValue(undefined);
  });

  it("invokes the diff-pane commands with camelCase args", async () => {
    const opts = { ignoreWhitespace: true, contextLines: 5, algorithm: "Patience" as const };
    await tauriRepoClient.getWorkingDiff("/repo", "f.txt", false, opts);
    expect(invoke).toHaveBeenLastCalledWith("get_working_diff", { repoPath: "/repo", path: "f.txt", staged: false, opts, oldPath: null });
    await tauriRepoClient.getWorkingDiff("/repo", "new.txt", true, opts, "old.txt");
    expect(invoke).toHaveBeenLastCalledWith("get_working_diff", { repoPath: "/repo", path: "new.txt", staged: true, opts, oldPath: "old.txt" });
    await tauriRepoClient.getCommitDiff("/repo", "abc", "f.txt", opts);
    expect(invoke).toHaveBeenLastCalledWith("get_commit_diff", { repoPath: "/repo", commitId: "abc", path: "f.txt", opts });
    await tauriRepoClient.stageHunk("/repo", "f.txt", 1, 2, { contextLines: 5, algorithm: "Patience" }, ["x\n"]);
    expect(invoke).toHaveBeenLastCalledWith("stage_hunk", { repoPath: "/repo", path: "f.txt", oldStart: 1, newStart: 2, contextLines: 5, algorithm: "Patience", expectedLines: ["x\n"] });
    await tauriRepoClient.unstageHunk("/repo", "f.txt", 1, 2, { contextLines: 5, algorithm: "Patience" }, ["x\n"]);
    expect(invoke).toHaveBeenLastCalledWith("unstage_hunk", { repoPath: "/repo", path: "f.txt", oldStart: 1, newStart: 2, contextLines: 5, algorithm: "Patience", expectedLines: ["x\n"] });
    await tauriRepoClient.readStagedText("/repo", "f.txt");
    expect(invoke).toHaveBeenLastCalledWith("read_staged_text", { repoPath: "/repo", path: "f.txt" });
    await tauriRepoClient.writeStagedText("/repo", "f.txt", "old\n", "new\n");
    expect(invoke).toHaveBeenLastCalledWith("write_staged_text", { repoPath: "/repo", path: "f.txt", expected: "old\n", text: "new\n" });
    await tauriRepoClient.discardHunk("/repo", "f.txt", 1, 2, { contextLines: 5, algorithm: "Patience" }, ["x\n"]);
    expect(invoke).toHaveBeenLastCalledWith("discard_hunk", { repoPath: "/repo", path: "f.txt", oldStart: 1, newStart: 2, contextLines: 5, algorithm: "Patience", expectedLines: ["x\n"] });
    await tauriRepoClient.stageLines("/repo", "f.txt", 1, 2, { contextLines: 5, algorithm: "Patience" }, [3, 4], ["a\n", "+b\n"]);
    expect(invoke).toHaveBeenLastCalledWith("stage_lines", { repoPath: "/repo", path: "f.txt", oldStart: 1, newStart: 2, contextLines: 5, algorithm: "Patience", lineIndices: [3, 4], expectedLines: ["a\n", "+b\n"] });
    await tauriRepoClient.unstageLines("/repo", "f.txt", 1, 2, { contextLines: 5, algorithm: "Patience" }, [3], ["x\n"]);
    expect(invoke).toHaveBeenLastCalledWith("unstage_lines", { repoPath: "/repo", path: "f.txt", oldStart: 1, newStart: 2, contextLines: 5, algorithm: "Patience", lineIndices: [3], expectedLines: ["x\n"] });
    await tauriRepoClient.discardLines("/repo", "f.txt", 1, 2, { contextLines: 5, algorithm: "Patience" }, [3], ["x\n"]);
    expect(invoke).toHaveBeenLastCalledWith("discard_lines", { repoPath: "/repo", path: "f.txt", oldStart: 1, newStart: 2, contextLines: 5, algorithm: "Patience", lineIndices: [3], expectedLines: ["x\n"] });
    await tauriRepoClient.stashLines("/repo", "f.txt", 1, 2, { contextLines: 5, algorithm: "Patience" }, [3], ["x\n"], "wip");
    expect(invoke).toHaveBeenLastCalledWith("stash_lines", { repoPath: "/repo", path: "f.txt", oldStart: 1, newStart: 2, contextLines: 5, algorithm: "Patience", lineIndices: [3], expectedLines: ["x\n"], message: "wip" });
    await tauriRepoClient.discardFile("/repo", "f.txt");
    expect(invoke).toHaveBeenLastCalledWith("discard_file", { repoPath: "/repo", path: "f.txt" });
    await tauriRepoClient.discardAllUnstaged("/repo", ["a.txt", "nested/"]);
    expect(invoke).toHaveBeenLastCalledWith("discard_all_unstaged", { repoPath: "/repo", paths: ["a.txt", "nested/"] });
    await tauriRepoClient.ignorePath("/repo", "*.log");
    expect(invoke).toHaveBeenLastCalledWith("ignore_path", { repoPath: "/repo", pattern: "*.log" });
    await tauriRepoClient.ignorePaths("/repo", ["*.log", "/out/"]);
    expect(invoke).toHaveBeenLastCalledWith("ignore_paths", { repoPath: "/repo", patterns: ["*.log", "/out/"] });
    await tauriRepoClient.excludePaths("/repo", ["/scratch.txt"]);
    expect(invoke).toHaveBeenLastCalledWith("exclude_paths", { repoPath: "/repo", patterns: ["/scratch.txt"] });
    await tauriRepoClient.openInfoExclude("/repo");
    expect(invoke).toHaveBeenLastCalledWith("open_info_exclude", { repoPath: "/repo" });
    await tauriRepoClient.forgetResolution("/repo", "f.txt");
    expect(invoke).toHaveBeenLastCalledWith("forget_resolution", { repoPath: "/repo", path: "f.txt" });
    await tauriRepoClient.stopTracking("/repo", [".env", "build"], { file: "Local", patterns: ["/.env", "/build/"] });
    expect(invoke).toHaveBeenLastCalledWith("stop_tracking", {
      repoPath: "/repo",
      paths: [".env", "build"],
      ignore: { file: "Local", patterns: ["/.env", "/build/"] },
    });
    await tauriRepoClient.stopTracking("/repo", [".env"], null);
    expect(invoke).toHaveBeenLastCalledWith("stop_tracking", { repoPath: "/repo", paths: [".env"], ignore: null });
    await tauriRepoClient.setExecutable("/repo", ["run.sh"], true);
    expect(invoke).toHaveBeenLastCalledWith("set_executable", { repoPath: "/repo", paths: ["run.sh"], executable: true });
    await tauriRepoClient.stagePaths("/repo", ["a.txt", "b.txt"]);
    expect(invoke).toHaveBeenLastCalledWith("stage_paths", { repoPath: "/repo", paths: ["a.txt", "b.txt"] });
    await tauriRepoClient.unstagePaths("/repo", ["a.txt", "b.txt"]);
    expect(invoke).toHaveBeenLastCalledWith("unstage_paths", { repoPath: "/repo", paths: ["a.txt", "b.txt"] });
    await tauriRepoClient.getRootFiles("/repo");
    expect(invoke).toHaveBeenLastCalledWith("get_root_files", { repoPath: "/repo" });
    await tauriRepoClient.createRootFile("/repo", ".gitignore");
    expect(invoke).toHaveBeenLastCalledWith("create_root_file", { repoPath: "/repo", name: ".gitignore" });
    await tauriRepoClient.getDiffSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_diff_settings", undefined);
    const settings = { ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto" as const, algorithm: "Minimal" as const, showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 };
    await tauriRepoClient.setDiffSettings(settings);
    expect(invoke).toHaveBeenLastCalledWith("set_diff_settings", { settings });
  });
});

describe("tauriRepoClient commit search", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(logError).mockClear();
  });

  it("invokes get_commit_graph with the local and the remote selection", async () => {
    vi.mocked(invoke).mockResolvedValueOnce([]);
    await tauriRepoClient.getCommitGraph("/repo", 50, { local: [], remote: ["origin/feature"] }, "300:abc");
    expect(invoke).toHaveBeenLastCalledWith("get_commit_graph", {
      repoPath: "/repo",
      limit: 50,
      selection: { local: [], remote: ["origin/feature"] },
      cursor: "300:abc",
    });
  });

  it("invokes search_commits without logging its errors, and cancel_search", async () => {
    vi.mocked(invoke).mockRejectedValueOnce({ kind: "Other", message: "Search cancelled." });
    await expect(tauriRepoClient.searchCommits("/repo", "author:ada", { local: null, remote: ["origin/x"] }, "100:abc")).rejects.toEqual(
      new RepoError("Other", "Search cancelled."),
    );
    expect(invoke).toHaveBeenLastCalledWith("search_commits", {
      repoPath: "/repo",
      query: "author:ada",
      selection: { local: null, remote: ["origin/x"] },
      cursor: "100:abc",
    });
    expect(logError).not.toHaveBeenCalled();

    vi.mocked(invoke).mockResolvedValueOnce(null);
    await tauriRepoClient.cancelSearch("/repo");
    expect(invoke).toHaveBeenLastCalledWith("cancel_search", { repoPath: "/repo" });
  });

  it("invokes the compare commands with camelCase args", async () => {
    const opts = { ignoreWhitespace: false, contextLines: 3, algorithm: "Patience" as const };
    vi.mocked(invoke).mockResolvedValue([]);
    await tauriRepoClient.getRangeFiles("/repo", "a", "b");
    expect(invoke).toHaveBeenLastCalledWith("get_range_files", { repoPath: "/repo", fromId: "a", toId: "b" });
    await tauriRepoClient.getRangeDiff("/repo", "a", "b", "new.txt", "old.txt", opts);
    expect(invoke).toHaveBeenLastCalledWith("get_range_diff", {
      repoPath: "/repo",
      fromId: "a",
      toId: "b",
      path: "new.txt",
      oldPath: "old.txt",
      opts,
    });
    await tauriRepoClient.getWorkingTreeCompareFiles("/repo", "a");
    expect(invoke).toHaveBeenLastCalledWith("get_working_tree_compare_files", { repoPath: "/repo", commitId: "a" });
    await tauriRepoClient.getWorkingTreeCompareDiff("/repo", "a", "x.txt", null, opts);
    expect(invoke).toHaveBeenLastCalledWith("get_working_tree_compare_diff", {
      repoPath: "/repo",
      commitId: "a",
      path: "x.txt",
      oldPath: null,
      opts,
    });
    vi.mocked(invoke).mockResolvedValue({ fromId: "base", toId: "tip" });
    await expect(tauriRepoClient.getBranchCompareRange("/repo", "refs/heads/feature")).resolves.toEqual({
      fromId: "base",
      toId: "tip",
    });
    expect(invoke).toHaveBeenLastCalledWith("get_branch_compare_range", { repoPath: "/repo", refName: "refs/heads/feature" });
  });

  it("wires countCommitsOnlyOnBranch (#996)", async () => {
    vi.mocked(invoke).mockResolvedValue(2);
    await expect(tauriRepoClient.countCommitsOnlyOnBranch("/repo", "feature")).resolves.toBe(2);
    expect(invoke).toHaveBeenLastCalledWith("count_commits_only_on_branch", { repoPath: "/repo", name: "feature" });
  });

  it("wires branchCleanup, deleteBranches and listBranchTipTimes (#1318, #1317)", async () => {
    const cleanup = { target: "refs/heads/main", targets: ["refs/heads/main"], merged: ["done"], gone: [] };
    vi.mocked(invoke).mockResolvedValue(cleanup);
    await expect(tauriRepoClient.branchCleanup("/repo", null)).resolves.toEqual(cleanup);
    expect(invoke).toHaveBeenLastCalledWith("branch_cleanup", { repoPath: "/repo", target: null });
    await tauriRepoClient.branchCleanup("/repo", "refs/remotes/origin/main");
    expect(invoke).toHaveBeenLastCalledWith("branch_cleanup", { repoPath: "/repo", target: "refs/remotes/origin/main" });

    vi.mocked(invoke).mockResolvedValue(undefined);
    await tauriRepoClient.deleteBranches("/repo", ["a", "b"]);
    expect(invoke).toHaveBeenLastCalledWith("delete_branches", { repoPath: "/repo", names: ["a", "b"] });

    const times = [{ refName: "refs/heads/main", time: 1700000000 }];
    vi.mocked(invoke).mockResolvedValue(times);
    await expect(tauriRepoClient.listBranchTipTimes("/repo")).resolves.toEqual(times);
    expect(invoke).toHaveBeenLastCalledWith("list_branch_tip_times", { repoPath: "/repo" });
  });

  it("wires locateCommit (#441)", async () => {
    const location = { commitId: "c", position: null, branches: ["feature"], remoteBranches: [] };
    vi.mocked(invoke).mockResolvedValue(location);
    await expect(tauriRepoClient.locateCommit("/repo", "abc1234", { local: ["main"], remote: ["origin/main"] })).resolves.toEqual(location);
    expect(invoke).toHaveBeenLastCalledWith("locate_commit", {
      repoPath: "/repo",
      revision: "abc1234",
      selection: { local: ["main"], remote: ["origin/main"] },
    });
  });
});

describe("tauriRepoClient external tools", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("invokes the external tool commands with camelCase args", async () => {
    vi.mocked(invoke).mockResolvedValue(null);
    await tauriRepoClient.openInEditor("/repo", "src/a.ts", 12);
    expect(invoke).toHaveBeenLastCalledWith("open_in_editor", { repoPath: "/repo", path: "src/a.ts", line: 12 });
    await tauriRepoClient.revealInFileManager("/repo", null);
    expect(invoke).toHaveBeenLastCalledWith("reveal_in_file_manager", { repoPath: "/repo", path: null });
    await tauriRepoClient.openTerminal("/repo");
    expect(invoke).toHaveBeenLastCalledWith("open_terminal", { repoPath: "/repo" });
    await tauriRepoClient.openDiffTool("/repo", "a.ts", { kind: "Range", fromId: "a", toId: null, oldPath: null });
    expect(invoke).toHaveBeenLastCalledWith("open_diff_tool", {
      repoPath: "/repo",
      path: "a.ts",
      source: { kind: "Range", fromId: "a", toId: null, oldPath: null },
    });
    vi.mocked(invoke).mockResolvedValueOnce("Resolved");
    await expect(tauriRepoClient.openMergeTool("/repo", "a.ts")).resolves.toBe("Resolved");
    expect(invoke).toHaveBeenLastCalledWith("open_merge_tool", { repoPath: "/repo", path: "a.ts" });
    vi.mocked(invoke).mockResolvedValueOnce("MarkersRemain");
    await expect(tauriRepoClient.markResolved("/repo", "a.ts", false)).resolves.toBe("MarkersRemain");
    expect(invoke).toHaveBeenLastCalledWith("mark_resolved", { repoPath: "/repo", path: "a.ts", force: false });
    vi.mocked(invoke).mockResolvedValueOnce(["b.ts"]);
    await expect(tauriRepoClient.markResolvedPaths("/repo", ["a.ts", "b.ts"], false)).resolves.toEqual(["b.ts"]);
    expect(invoke).toHaveBeenLastCalledWith("mark_resolved_paths", { repoPath: "/repo", paths: ["a.ts", "b.ts"], force: false });
    await tauriRepoClient.getExternalToolSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_external_tool_settings", undefined);
    await tauriRepoClient.setExternalToolSettings({ editor: "code", terminal: null });
    expect(invoke).toHaveBeenLastCalledWith("set_external_tool_settings", { settings: { editor: "code", terminal: null } });
    await tauriRepoClient.getGitTools("/repo");
    expect(invoke).toHaveBeenLastCalledWith("get_git_tools", { repoPath: "/repo" });
  });

  it("reads and saves the SSH program (#1264)", async () => {
    vi.mocked(invoke).mockResolvedValue(null);
    await tauriRepoClient.getSshSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_ssh_settings", undefined);
    await tauriRepoClient.setSshSettings({ program: "ssh" });
    expect(invoke).toHaveBeenLastCalledWith("set_ssh_settings", { settings: { program: "ssh" } });
  });
});

describe("tauriRepoClient external tools", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("invokes the external tool commands with camelCase args", async () => {
    vi.mocked(invoke).mockResolvedValue(null);
    await tauriRepoClient.openInEditor("/repo", "src/a.ts", 12);
    expect(invoke).toHaveBeenLastCalledWith("open_in_editor", { repoPath: "/repo", path: "src/a.ts", line: 12 });
    await tauriRepoClient.revealInFileManager("/repo", null);
    expect(invoke).toHaveBeenLastCalledWith("reveal_in_file_manager", { repoPath: "/repo", path: null });
    await tauriRepoClient.openTerminal("/repo");
    expect(invoke).toHaveBeenLastCalledWith("open_terminal", { repoPath: "/repo" });
    await tauriRepoClient.openDiffTool("/repo", "a.ts", { kind: "Range", fromId: "a", toId: null, oldPath: null });
    expect(invoke).toHaveBeenLastCalledWith("open_diff_tool", {
      repoPath: "/repo",
      path: "a.ts",
      source: { kind: "Range", fromId: "a", toId: null, oldPath: null },
    });
    vi.mocked(invoke).mockResolvedValueOnce("Resolved");
    await expect(tauriRepoClient.openMergeTool("/repo", "a.ts")).resolves.toBe("Resolved");
    expect(invoke).toHaveBeenLastCalledWith("open_merge_tool", { repoPath: "/repo", path: "a.ts" });
    vi.mocked(invoke).mockResolvedValueOnce("MarkersRemain");
    await expect(tauriRepoClient.markResolved("/repo", "a.ts", false)).resolves.toBe("MarkersRemain");
    expect(invoke).toHaveBeenLastCalledWith("mark_resolved", { repoPath: "/repo", path: "a.ts", force: false });
    await tauriRepoClient.getExternalToolSettings();
    expect(invoke).toHaveBeenLastCalledWith("get_external_tool_settings", undefined);
    await tauriRepoClient.setExternalToolSettings({ editor: "code", terminal: null });
    expect(invoke).toHaveBeenLastCalledWith("set_external_tool_settings", { settings: { editor: "code", terminal: null } });
    await tauriRepoClient.getGitTools("/repo");
    expect(invoke).toHaveBeenLastCalledWith("get_git_tools", { repoPath: "/repo" });
    await tauriRepoClient.listUserCommands("/repo");
    expect(invoke).toHaveBeenLastCalledWith("list_user_commands", { repoPath: "/repo" });
    await tauriRepoClient.setUserCommands(null, []);
    expect(invoke).toHaveBeenLastCalledWith("set_user_commands", { repoPath: null, commands: [] });
    await tauriRepoClient.checkUserCommand("make ${paths}", null);
    expect(invoke).toHaveBeenLastCalledWith("check_user_command", { commandLine: "make ${paths}", workingDirectory: null });
    const context = { commitId: "c", branch: null, refName: null, paths: ["a.txt"] };
    await tauriRepoClient.runUserCommand("/repo", "id-1", "run-1", context);
    expect(invoke).toHaveBeenLastCalledWith("run_user_command", { repoPath: "/repo", commandId: "id-1", runId: "run-1", context });
    await tauriRepoClient.cancelUserCommand("run-1");
    expect(invoke).toHaveBeenLastCalledWith("cancel_user_command", { runId: "run-1" });
    // The desktop app has no workspace trust: user commands always run (#896).
    const calls = vi.mocked(invoke).mock.calls.length;
    await expect(tauriRepoClient.userCommandsBlocked()).resolves.toBeNull();
    expect(vi.mocked(invoke).mock.calls.length).toBe(calls);
  });
});

describe("tauriRepoClient file drops (#649)", () => {
  it("passes the webview's drag and drop events on, and stops listening when unsubscribed", async () => {
    const received = vi.fn();
    const unsubscribe = tauriRepoClient.subscribeFileDrops(received);
    await vi.waitFor(() => expect(dragDrop.handler).not.toBeNull());
    dragDrop.handler!({ payload: { type: "enter", paths: ["/x"], position: { x: 0, y: 0 } } });
    dragDrop.handler!({ payload: { type: "over", position: { x: 1, y: 1 } } });
    dragDrop.handler!({ payload: { type: "leave" } });
    dragDrop.handler!({ payload: { type: "drop", paths: ["/repos/a", "/tmp/fix.patch"], position: { x: 1, y: 1 } } });
    expect(received.mock.calls.map(([event]) => event)).toEqual([
      { kind: "over" },
      { kind: "over" },
      { kind: "leave" },
      { kind: "drop", paths: ["/repos/a", "/tmp/fix.patch"] },
    ]);
    unsubscribe();
    expect(dragDrop.unlisten).toHaveBeenCalledOnce();
  });

  it("reads a dropped patch file through read_patch_file", async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ base64: "aGk=" });
    await expect(tauriRepoClient.readPatchFile("/tmp/fix.patch")).resolves.toEqual({ base64: "aGk=" });
    expect(invoke).toHaveBeenLastCalledWith("read_patch_file", { path: "/tmp/fix.patch" });
  });
});

// #1316: repositories named on the command line, by "Open with" or by a second launch.
describe("tauriRepoClient launch requests", () => {
  it("says it listens only once its listener is registered, forwards requests and unregisters", async () => {
    const order: string[] = [];
    const unlisten = vi.fn();
    let hostListener: ((event: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, listener) => {
      order.push(`listen ${event}`);
      if (event === "host-request") hostListener = listener as typeof hostListener;
      return unlisten;
    });
    vi.mocked(emit).mockImplementation(async (event) => {
      order.push(`emit ${event}`);
    });
    const received = vi.fn();

    const unsubscribe = tauriRepoClient.subscribeHostRequests(received);

    await vi.waitFor(() => expect(order).toEqual(["listen host-request", "emit host-requests-subscribed"]));
    const payload = { kind: "openRepositories", paths: ["/work/app", "/work/lib"] };
    hostListener?.({ payload });
    expect(received).toHaveBeenCalledWith(payload);
    unsubscribe();
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it("unregisters a listener that registers after the unsubscribe, without saying it listens", async () => {
    let register: (unlisten: () => void) => void = () => {};
    vi.mocked(listen).mockImplementation(() => new Promise((resolve) => (register = resolve)));
    vi.mocked(emit).mockClear();
    const unlisten = vi.fn();

    const unsubscribe = tauriRepoClient.subscribeHostRequests(vi.fn());
    await vi.waitFor(() => expect(listen).toHaveBeenCalledWith("host-request", expect.any(Function)));
    unsubscribe();
    register(unlisten);

    await vi.waitFor(() => expect(unlisten).toHaveBeenCalledOnce());
    expect(emit).not.toHaveBeenCalled();
  });
});

describe("tauriRepoClient after a failed update install", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("recovers from a failed update install through recover_from_failed_update (#1194)", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(true);
    await expect(tauriRepoClient.recoverFromFailedUpdate()).resolves.toBe(true);
    expect(invoke).toHaveBeenLastCalledWith("recover_from_failed_update", undefined);
  });

  it("reads the running system's version through get_system_version (#1513)", async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ os: "macos", version: "12.7.4" });
    await expect(tauriRepoClient.getSystemVersion()).resolves.toEqual({ os: "macos", version: "12.7.4" });
    expect(invoke).toHaveBeenLastCalledWith("get_system_version", undefined);
  });

  it("opens the log folder through open_logs (#1491)", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(null);
    await tauriRepoClient.openLogs();
    expect(invoke).toHaveBeenLastCalledWith("open_logs", undefined);
  });

  it("zooms the window through set_zoom (#1459)", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(null);
    await tauriRepoClient.setZoom(1.25);
    expect(invoke).toHaveBeenLastCalledWith("set_zoom", { factor: 1.25 });
  });
});
