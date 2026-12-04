import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Blame, RepoClient } from "../ipc/RepoClient";
import { blameOf } from "../test/blame";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { BlameHistory } from "./BlameHistory";

const now = blameOf([
  { content: "fn a() {", commitId: "aaa111", shortId: "aaa1111", authorName: "Rene", timestamp: 1 },
  {
    content: "    reformatted();",
    commitId: "bbb222",
    shortId: "bbb2222",
    authorName: "Formatter",
    timestamp: 2,
    origLine: 2,
    previous: { commitId: "ccc333", path: "old.rs" },
  },
]);

const before = blameOf([
  { content: "fn a() {", commitId: "aaa111", shortId: "aaa1111", authorName: "Rene", timestamp: 1 },
  {
    content: "    original();",
    commitId: "ddd444",
    shortId: "ddd4444",
    authorName: "Author",
    timestamp: 0,
    origLine: 2,
    previous: { commitId: "eee555", path: "older.rs" },
  },
]);

function renderHistory(getBlame: RepoClient["getBlame"]) {
  const client = fakeRepoClient({ getBlame });
  const onSelectRow = vi.fn();
  render(<BlameHistory client={client} repoPath="/repo" blame={now} path="new.rs" onSelectRow={onSelectRow} />);
  return { onSelectRow };
}

// #1302: Blame before this change opens the older blame in place; Back returns.
describe("BlameHistory", () => {
  it("blames the commit's parent at the file's path there and goes back", async () => {
    const getBlame = vi.fn<RepoClient["getBlame"]>(async (): Promise<Blame> => before);
    renderHistory(getBlame);
    expect(screen.getByText("reformatted();", { exact: false })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Blame before bbb2222" }));

    expect(await screen.findByText("original();", { exact: false })).toBeInTheDocument();
    expect(getBlame).toHaveBeenCalledWith("/repo", "ccc333", "old.rs");
    expect(screen.getByText(/old\.rs before bbb2222/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Back" }));

    expect(screen.getByText("reformatted();", { exact: false })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Back" })).toBeNull();
    expect(getBlame).toHaveBeenCalledTimes(1);
  });

  it("marks the line it came from, there and back", async () => {
    renderHistory(async () => before);

    fireEvent.click(screen.getByRole("button", { name: "Blame before bbb2222" }));
    await screen.findByText("original();", { exact: false });
    expect(document.querySelector('[data-line-number="2"]')).toHaveAttribute("aria-current", "true");

    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(document.querySelector('[data-line-number="2"]')).toHaveAttribute("aria-current", "true");
  });

  it("goes further back and returns one step at a time", async () => {
    const getBlame = vi.fn<RepoClient["getBlame"]>(async (_repo, revision) =>
      revision === "ccc333" ? before : blameOf([{ content: "oldest", commitId: "fff666", shortId: "fff6666", authorName: "A", timestamp: 0 }]),
    );
    renderHistory(getBlame);

    fireEvent.click(screen.getByRole("button", { name: "Blame before bbb2222" }));
    await screen.findByText("original();", { exact: false });
    fireEvent.click(screen.getByRole("button", { name: "Blame before ddd4444" }));
    expect(await screen.findByText("oldest")).toBeInTheDocument();
    expect(getBlame).toHaveBeenLastCalledWith("/repo", "eee555", "older.rs");

    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.getByText("original();", { exact: false })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.getByText("reformatted();", { exact: false })).toBeInTheDocument();
  });

  it("shows a failure with Retry, and Back still returns", async () => {
    const getBlame = vi
      .fn<RepoClient["getBlame"]>()
      .mockRejectedValueOnce(new Error("boom"))
      .mockResolvedValueOnce(before);
    renderHistory(getBlame);

    fireEvent.click(screen.getByRole("button", { name: "Blame before bbb2222" }));
    expect(await screen.findByText("No blame available for this file at this revision.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("original();", { exact: false })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    await waitFor(() => expect(screen.getByText("reformatted();", { exact: false })).toBeInTheDocument());
  });
});
