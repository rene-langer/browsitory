import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { OperationLogChange, OperationLogEntry, OperationLogPage, RepoClient } from "../ipc/RepoClient";
import { DEFAULT_APPEARANCE_SETTINGS } from "../ipc/RepoClient";
import { AppearanceSettingsContext } from "../state/useAppearanceSettings";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { OperationLogDialog } from "./OperationLogDialog";

function entry(id: number, name: string, overrides: Partial<OperationLogEntry> = {}): OperationLogEntry {
  return {
    id,
    name,
    target: null,
    params: [],
    startedAt: Date.UTC(2026, 10, 13, 12, 0, id),
    durationMs: 1500,
    outcome: "Succeeded",
    message: null,
    errorKind: null,
    transferError: null,
    remoteFailures: [],
    runs: [],
    rerun: null,
    ...overrides,
  };
}

function page(entries: OperationLogEntry[], hasMore = false): OperationLogPage {
  return { repo: "/key/repo", entries, hasMore };
}

/** A client whose log answers `pages` in turn (the last one again after that). */
function client(pages: OperationLogPage[], overrides: Partial<RepoClient> = {}) {
  let listener: ((change: OperationLogChange) => void) | null = null;
  const remaining = [...pages];
  const listOperations = vi.fn(async () => (remaining.length > 1 ? remaining.shift()! : remaining[0]));
  const unsubscribe = vi.fn();
  const repoClient = fakeRepoClient({
    listOperations,
    subscribeOperationLog: (next) => {
      listener = next;
      return unsubscribe;
    },
    ...overrides,
  });
  const emit = (change: OperationLogChange) => act(() => listener?.(change));
  return { repoClient, listOperations, emit, unsubscribe };
}

function renderDialog(repoClient: RepoClient, focus: "latest" | "latestFailed" = "latest") {
  const onClose = vi.fn();
  const view = render(<OperationLogDialog client={repoClient} repoPath="/repo" focus={focus} onClose={onClose} />);
  return { ...view, onClose };
}

function rows() {
  return within(screen.getByRole("list", { name: "Operations" }))
    .getAllByRole("button")
    .map((button) => button.textContent);
}

describe("OperationLogDialog (#889)", () => {
  it("lists the operations newest first with their name, target, result and duration", async () => {
    const { repoClient, listOperations } = client([
      page([
        entry(3, "Push", { target: "origin", outcome: "Failed", message: "rejected" }),
        entry(2, "Commit", { target: "Add a file", durationMs: 250 }),
        entry(1, "Fetch", { target: "origin", outcome: "Running", durationMs: null }),
      ]),
    ]);
    renderDialog(repoClient);

    expect(await screen.findByRole("dialog", { name: "Operation log" })).toBeInTheDocument();
    expect(listOperations).toHaveBeenCalledWith("/repo", null, 100);
    const list = await screen.findByRole("list", { name: "Operations" });
    const buttons = within(list).getAllByRole("button");
    expect(buttons).toHaveLength(3);
    expect(buttons[0]).toHaveAccessibleName(/^Push to origin, Failed/);
    expect(buttons[0]).toHaveTextContent("1.5 s");
    expect(buttons[1]).toHaveAccessibleName(/^Commit Add a file, Succeeded/);
    expect(buttons[1]).toHaveTextContent("250 ms");
    expect(buttons[2]).toHaveAccessibleName(/^Fetch from origin, Running/);
  });

  it("says so when nothing was logged yet", async () => {
    const { repoClient } = client([page([])]);
    renderDialog(repoClient);

    expect(await screen.findByText("No operations yet.")).toBeInTheDocument();
  });

  it("shows the selected operation's parameters, error and program output, which can be copied", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    const { repoClient } = client([
      page([
        entry(2, "Push", {
          target: "origin",
          outcome: "Failed",
          message: "The pre-push hook failed.",
          transferError: "HookFailed",
          params: [{ name: "Skip hooks", value: "no" }],
          runs: [
            {
              program: "/repo/.git/hooks/pre-push",
              args: ["origin", "https://***@example.test/r.git"],
              output: "tests failed\n",
              status: "Failed",
            },
          ],
        }),
        entry(1, "Commit", { target: "First" }),
      ]),
    ]);
    renderDialog(repoClient);

    fireEvent.click(await screen.findByRole("button", { name: /^Push to origin/ }));

    const details = screen.getByRole("region", { name: "Operation details" });
    expect(within(details).getByRole("heading", { name: "Push to origin" })).toBeInTheDocument();
    expect(details).toHaveTextContent("Failed");
    expect(details).toHaveTextContent("The pre-push hook failed.");
    expect(details).toHaveTextContent("Skip hooks");
    expect(details).toHaveTextContent("no");
    expect(details).toHaveTextContent("/repo/.git/hooks/pre-push origin https://***@example.test/r.git");
    expect(within(details).getByLabelText("Output of pre-push")).toHaveTextContent("tests failed");

    fireEvent.click(within(details).getByRole("button", { name: "Copy output of pre-push" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("tests failed\n"));
  });

  it("opens on the newest failed operation when asked to show an error's details", async () => {
    const { repoClient } = client([
      page([
        entry(3, "Stage", { target: "a.txt" }),
        entry(2, "Fetch", { target: "origin", outcome: "Failed", message: "could not resolve host" }),
        entry(1, "Merge", { outcome: "Failed", message: "older failure" }),
      ]),
    ]);
    renderDialog(repoClient, "latestFailed");

    const details = await screen.findByRole("region", { name: "Operation details" });
    await waitFor(() => expect(within(details).getByRole("heading", { name: "Fetch from origin" })).toBeInTheDocument());
    expect(details).toHaveTextContent("could not resolve host");
  });

  it("filters to failed operations and hides automatic fetches", async () => {
    const { repoClient } = client([
      page([
        entry(4, "Fetch all (automatic)", { outcome: "Failed" }),
        entry(3, "Push", { outcome: "Failed" }),
        entry(2, "Fetch all (automatic)"),
        entry(1, "Commit", { outcome: "Cancelled" }),
      ]),
    ]);
    renderDialog(repoClient);
    await screen.findByRole("list", { name: "Operations" });
    expect(rows()).toHaveLength(4);

    fireEvent.click(screen.getByRole("checkbox", { name: "Failed only" }));
    expect(rows()).toHaveLength(2);
    expect(rows()[0]).toContain("Fetch all (automatic)");
    expect(rows()[1]).toContain("Push");

    fireEvent.click(screen.getByRole("checkbox", { name: "Hide automatic fetches" }));
    expect(rows()).toHaveLength(1);
    expect(rows()[0]).toContain("Push");

    fireEvent.click(screen.getByRole("checkbox", { name: "Failed only" }));
    expect(rows()).toHaveLength(2);
    expect(rows()[1]).toContain("Commit");
  });

  it("updates live when this repository's log changes, and ignores other repositories", async () => {
    const { repoClient, listOperations, emit } = client([
      page([entry(1, "Commit")]),
      page([entry(2, "Push", { outcome: "Running", durationMs: null }), entry(1, "Commit")]),
      page([entry(2, "Push", { outcome: "Succeeded" }), entry(1, "Commit")]),
    ]);
    renderDialog(repoClient);
    await screen.findByRole("button", { name: /^Commit/ });

    emit({ repo: "/key/other", entryId: 9 });
    expect(listOperations).toHaveBeenCalledTimes(1);

    emit({ repo: "/key/repo", entryId: 2 });
    expect(await screen.findByRole("button", { name: /^Push, Running/ })).toBeInTheDocument();

    emit({ repo: "/key/repo", entryId: 2 });
    expect(await screen.findByRole("button", { name: /^Push, Succeeded/ })).toBeInTheDocument();
    expect(rows()).toHaveLength(2);
  });

  it("loads older operations before the oldest one shown", async () => {
    const listOperations = vi
      .fn<RepoClient["listOperations"]>()
      .mockResolvedValueOnce(page([entry(5, "Stage"), entry(4, "Stage")], true))
      .mockResolvedValueOnce(page([entry(3, "Commit")], false));
    const { repoClient } = client([], { listOperations });
    renderDialog(repoClient);
    await screen.findByRole("list", { name: "Operations" });

    fireEvent.click(screen.getByRole("button", { name: "Load older operations" }));

    await waitFor(() => expect(rows()).toHaveLength(3));
    expect(listOperations).toHaveBeenLastCalledWith("/repo", 4, 100);
    expect(screen.queryByRole("button", { name: "Load older operations" })).toBeNull();
  });

  it("closes and stops listening", async () => {
    const { repoClient, unsubscribe } = client([page([])]);
    const { onClose, unmount } = renderDialog(repoClient);
    await screen.findByText("No operations yet.");

    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalled();
    unmount();
    expect(unsubscribe).toHaveBeenCalled();
  });
});

describe("OperationLogDialog's Run again (#890)", () => {
  const fetchAgain = { kind: "Fetch" as const, remoteName: "origin", prune: null };

  function renderWithRunAgain(entries: OperationLogEntry[], blockedReason: string | null = null) {
    const { repoClient } = client([page(entries)]);
    const run = vi.fn();
    render(
      <OperationLogDialog
        client={repoClient}
        repoPath="/repo"
        focus="latest"
        onClose={() => {}}
        runAgain={{ run, blockedReason: () => blockedReason }}
      />,
    );
    return run;
  }

  it("runs a failed fetch, pull or push again with its parameters", async () => {
    const run = renderWithRunAgain([entry(1, "Fetch", { target: "origin", outcome: "Failed", rerun: fetchAgain })]);
    const details = await screen.findByRole("region", { name: "Operation details" });

    fireEvent.click(within(details).getByRole("button", { name: "Run again" }));

    expect(run).toHaveBeenCalledWith(fetchAgain);
  });

  it("offers it only for a failed operation that can be run again", async () => {
    renderWithRunAgain([
      entry(3, "Fetch", { target: "origin", rerun: fetchAgain }),
      entry(2, "Commit", { outcome: "Failed" }),
      entry(1, "Fetch", { target: "backup", outcome: "Cancelled", rerun: fetchAgain }),
    ]);
    for (const name of [/^Fetch from origin/, /^Commit/, /^Fetch from backup/]) {
      fireEvent.click(await screen.findByRole("button", { name }));
      const details = screen.getByRole("region", { name: "Operation details" });
      expect(within(details).queryByRole("button", { name: "Run again" })).toBeNull();
    }
  });

  it("refuses it, saying why, when the repository changed since", async () => {
    const run = renderWithRunAgain(
      [entry(1, "Fetch", { target: "origin", outcome: "Failed", rerun: fetchAgain })],
      "The remote origin no longer exists.",
    );
    const details = await screen.findByRole("region", { name: "Operation details" });

    const button = within(details).getByRole("button", { name: "Run again" });
    expect(button).toBeDisabled();
    expect(details).toHaveTextContent("The remote origin no longer exists.");
    fireEvent.click(button);
    expect(run).not.toHaveBeenCalled();
  });
});

describe("OperationLogDialog's details, cause first (#1022)", () => {
  function renderEntry(logged: OperationLogEntry) {
    const { repoClient } = client([page([logged])]);
    render(
      <OperationLogDialog
        client={repoClient}
        repoPath="/repo"
        focus="latestFailed"
        onClose={() => {}}
        runAgain={{ run: vi.fn(), blockedReason: () => null }}
      />,
    );
    return screen.findByRole("region", { name: "Operation details" });
  }

  /** Where each of `parts` starts in `element`'s text; -1 when missing. */
  const positions = (element: HTMLElement, parts: string[]) => parts.map((part) => element.textContent!.indexOf(part));

  it("shows the cause in the app's words, then git's own text, then the facts, then Run again", async () => {
    const details = await renderEntry(
      entry(1, "Pull", {
        outcome: "Failed",
        errorKind: "DirtyWorktree",
        transferError: "TransferFailed",
        message: "cannot pull with a dirty worktree",
        rerun: { kind: "Pull" },
      }),
    );
    await waitFor(() => expect(details).toHaveTextContent("cannot pull with a dirty worktree"));
    const order = positions(details, [
      "Commit or stash your changes, then try again.",
      "cannot pull with a dirty worktree",
      "Result",
      "Run again",
    ]);
    expect(order.every((position) => position >= 0)).toBe(true);
    expect(order).toEqual([...order].sort((a, b) => a - b));
  });

  it("names a transfer's own failure as the cause", async () => {
    const details = await renderEntry(
      entry(1, "Push", { target: "origin", outcome: "Failed", transferError: "NonFastForward", message: "rejected" }),
    );
    await waitFor(() => expect(details).toHaveTextContent("rejected"));
    const order = positions(details, ["The remote has commits this branch doesn't", "rejected", "Result"]);
    expect(order.every((position) => position >= 0)).toBe(true);
    expect(order).toEqual([...order].sort((a, b) => a - b));
  });

  it("names a lock file another Git program held as a transfer's cause (#1033)", async () => {
    const message = "failed to lock file '/repo/.git/refs/remotes/origin/main.lock' for writing";
    const details = await renderEntry(entry(1, "Fetch", { target: "origin", outcome: "Failed", transferError: "LockHeld", message }));
    await waitFor(() => expect(details).toHaveTextContent(message));
    const order = positions(details, ["Another Git program held a lock file", message, "Result"]);
    expect(order.every((position) => position >= 0)).toBe(true);
    expect(order).toEqual([...order].sort((a, b) => a - b));
  });

  it("copies the details with git's full text, libgit2's codes included", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    try {
      const raw = "failed to resolve path '/gone': No such file or directory; class=Os (2); code=NotFound (-3)";
      const details = await renderEntry(entry(1, "Fetch", { target: "broken", outcome: "Failed", message: raw }));
      await waitFor(() => expect(details).toHaveTextContent("No such file or directory"));
      fireEvent.click(within(details).getByRole("button", { name: "Copy details" }));
      await waitFor(() => expect(writeText).toHaveBeenCalledWith(expect.stringContaining(raw)));
      expect(writeText).toHaveBeenCalledWith(expect.stringContaining("Fetch from broken"));
    } finally {
      Reflect.deleteProperty(navigator, "clipboard");
    }
  });

  // #1460: like every other date, the log's follow Preferences → Appearance → Date format and Time.
  describe("with the Date format and Time preferences", () => {
    const startedAt = new Date(2026, 10, 13, 14, 5, 7).getTime();

    function renderWith(time: "H12" | "H24") {
      const { repoClient } = client([page([entry(1, "Commit", { target: "First", startedAt })])]);
      const settings = { ...DEFAULT_APPEARANCE_SETTINGS, dateFormat: "Iso" as const, timeFormat: time };
      render(
        <AppearanceSettingsContext.Provider
          value={{ settings, update: vi.fn(), error: null, dismissError: vi.fn(), listFontFamilies: async () => [] }}
        >
          <OperationLogDialog client={repoClient} repoPath="/repo" focus="latest" onClose={vi.fn()} />
        </AppearanceSettingsContext.Provider>,
      );
    }

    it("writes the row's time and the details' start as ISO with a 24-hour clock", async () => {
      const writeText = vi.fn(async () => {});
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
      try {
        renderWith("H24");
        const row = await screen.findByRole("button", { name: /^Commit First/ });
        expect(row).toHaveTextContent("14:05:07 · 1.5 s");
        expect(row).toHaveAccessibleName("Commit First, Succeeded, 14:05:07, 1.5 s");

        fireEvent.click(row);
        const details = screen.getByRole("region", { name: "Operation details" });
        expect(within(details).getByText("Started").nextElementSibling).toHaveTextContent(/^2026-11-13 14:05:07$/);
        fireEvent.click(within(details).getByRole("button", { name: "Copy details" }));
        await waitFor(() => expect(writeText).toHaveBeenCalledWith(expect.stringContaining("\nStarted: 2026-11-13 14:05:07\n")));
      } finally {
        Reflect.deleteProperty(navigator, "clipboard");
      }
    });

    it("writes them with a 12-hour clock when chosen", async () => {
      renderWith("H12");
      const row = await screen.findByRole("button", { name: /^Commit First/ });
      expect(row).toHaveTextContent("2:05:07 PM · 1.5 s");
      fireEvent.click(row);
      const details = screen.getByRole("region", { name: "Operation details" });
      expect(within(details).getByText("Started").nextElementSibling).toHaveTextContent(/^2026-11-13 2:05:07 PM$/);
    });
  });

  it.each([
    ["Fetch", "broken", "Fetch from broken"],
    ["Push", "origin", "Push to origin"],
    ["Push tags", "origin", "Push tags to origin"],
    ["Delete branch", "old", "Delete branch old"],
  ])("labels %s on %s as %s", async (name, target, label) => {
    await renderEntry(entry(1, name, { target }));
    expect(await screen.findByRole("heading", { name: label })).toBeInTheDocument();
  });
});
