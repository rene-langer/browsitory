import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { RepoError, type Blame, type RepoClient } from "../ipc/RepoClient";
import { blameOf } from "../test/blame";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { FileBlamePane } from "./FileBlamePane";

const blame = blameOf([
  { content: "one", commitId: "c1", shortId: "c111111", authorName: "A", timestamp: 1 },
  { content: "two", commitId: "c2", shortId: "c222222", authorName: "B", timestamp: 2 },
  { content: "three", commitId: "c2", shortId: "c222222", authorName: "B", timestamp: 2 },
]);

function renderPane(getBlame: RepoClient["getBlame"], props: { path?: string; line?: number } = {}) {
  const client = fakeRepoClient({ getBlame });
  const onClose = vi.fn();
  const onSelectRow = vi.fn();
  const view = render(
    <FileBlamePane
      client={client}
      repoPath="/repo"
      path={props.path ?? "src/a.ts"}
      line={props.line}
      onClose={onClose}
      onSelectRow={onSelectRow}
    />,
  );
  return { onClose, onSelectRow, view, client };
}

// #1322: "Show Blame in Browsitory" from VSCode's editor and Explorer.
describe("FileBlamePane", () => {
  it("shows the file's blame at HEAD with the requested line marked", async () => {
    const getBlame = vi.fn(async (): Promise<Blame> => blame);
    renderPane(getBlame, { line: 3 });

    expect(screen.getByText("Blame of src/a.ts")).toBeInTheDocument();
    expect(await screen.findByText("three")).toBeInTheDocument();
    expect(getBlame).toHaveBeenCalledWith("/repo", "HEAD", "src/a.ts");
    expect(document.querySelector('[data-line-number="3"]')).toHaveAttribute("aria-current", "true");
    expect(document.querySelectorAll('[aria-current="true"]')).toHaveLength(1);
  });

  it("blames the file at a commit when given one, naming it (#1340)", async () => {
    const getBlame = vi.fn(async (): Promise<Blame> => blame);
    const client = fakeRepoClient({ getBlame });
    render(
      <FileBlamePane
        client={client}
        repoPath="/repo"
        path="src/a.ts"
        commitId="abc1234def5678"
        onClose={vi.fn()}
        onSelectRow={vi.fn()}
      />,
    );

    expect(screen.getByText("Blame of src/a.ts at abc1234")).toBeInTheDocument();
    expect(await screen.findByText("three")).toBeInTheDocument();
    expect(getBlame).toHaveBeenCalledWith("/repo", "abc1234def5678", "src/a.ts");
  });

  it("marks no line without one, or for a line past the file's end", async () => {
    const getBlame = vi.fn(async (): Promise<Blame> => blame);
    const { view, client } = renderPane(getBlame);
    expect(await screen.findByText("three")).toBeInTheDocument();
    expect(document.querySelectorAll('[aria-current="true"]')).toHaveLength(0);

    view.rerender(
      <FileBlamePane client={client} repoPath="/repo" path="src/a.ts" line={9} onClose={vi.fn()} onSelectRow={vi.fn()} />,
    );
    expect(screen.getByText("three")).toBeInTheDocument();
    expect(document.querySelectorAll('[aria-current="true"]')).toHaveLength(0);
  });

  it("closes with its Close button and with Escape", async () => {
    const getBlame = vi.fn(async (): Promise<Blame> => blame);
    const { onClose } = renderPane(getBlame);
    expect(await screen.findByText("three")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Close blame" }));
    expect(onClose).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(screen.getByText("three"), { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it("selects a line's commit from its id", async () => {
    const getBlame = vi.fn(async (): Promise<Blame> => blame);
    const { onSelectRow } = renderPane(getBlame);
    fireEvent.click(await screen.findByRole("button", { name: "c222222" }));
    expect(onSelectRow).toHaveBeenCalledWith({ commitId: "c2" });
  });

  it("says why a binary or too large file has no blame, with no Retry", async () => {
    const message = "This file is binary, so it has no line-by-line blame.";
    const getBlame = vi.fn(async (): Promise<Blame> => {
      throw new RepoError("BlameUnavailable", message);
    });
    renderPane(getBlame);

    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    expect(screen.queryByRole("table")).toBeNull();
  });

  // An untracked file isn't in HEAD's tree: the general message, as the app's own Blame says.
  it("says a file not in HEAD has no blame, and asks again on Retry", async () => {
    const getBlame = vi
      .fn<RepoClient["getBlame"]>()
      .mockRejectedValueOnce(new RepoError("Other", "the path 'new.ts' does not exist in the given tree"))
      .mockResolvedValueOnce(blame);
    renderPane(getBlame, { path: "new.ts" });

    expect(await screen.findByText("No blame available for this file at this revision.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    expect(await screen.findByText("three")).toBeInTheDocument();
    expect(getBlame).toHaveBeenCalledTimes(2);
  });

  it("loads another file's blame when asked for it while open", async () => {
    const other = blameOf([{ content: "other file", commitId: "c3", shortId: "c333333", authorName: "C", timestamp: 3 }]);
    const getBlame = vi.fn(async (_repo: string, _rev: string, path: string): Promise<Blame> => (path === "b.ts" ? other : blame));
    const { view, client } = renderPane(getBlame);
    expect(await screen.findByText("three")).toBeInTheDocument();

    view.rerender(
      <FileBlamePane client={client} repoPath="/repo" path="b.ts" line={1} onClose={vi.fn()} onSelectRow={vi.fn()} />,
    );

    expect(await screen.findByText("other file")).toBeInTheDocument();
    expect(screen.getByText("Blame of b.ts")).toBeInTheDocument();
    await waitFor(() => expect(document.querySelector('[data-line-number="1"]')).toHaveAttribute("aria-current", "true"));
    expect(screen.queryByText("three")).toBeNull();
  });
});
