import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Blame, GraphCommit } from "../ipc/RepoClient";
import type { CommitSearchResultsState } from "../state/useCommitSearch";
import type { FileHistoryState } from "../state/useFileHistory";
import { BlameView } from "./BlameView";
import { CommitSearchResults } from "./CommitSearchResults";
import { FileHistoryList } from "./FileHistoryList";

const NOTE = "Older history isn't downloaded (shallow clone).";

const commit: GraphCommit = {
  id: "aaa111",
  shortId: "aaa1111",
  summary: "first",
  authorName: "Rene",
  authorEmail: "rene@example.com",
  timestamp: 1,
  parentIds: [],
  branchRefs: [],
  remoteBranchRefs: [],
};

const results = (overrides: Partial<CommitSearchResultsState> = {}): CommitSearchResultsState => ({
  query: "first",
  commits: [commit],
  nextCursor: null,
  scanned: 1,
  loading: false,
  error: null,
  queryError: null,
  total: null,
  ...overrides,
});

const history = (overrides: Partial<FileHistoryState> = {}): FileHistoryState => ({
  target: { kind: "file", path: "a.txt" },
  path: "a.txt",
  entries: [{ commit, path: "a.txt", oldPath: null }],
  limit: 50,
  hasMore: false,
  truncated: false,
  loading: false,
  error: null,
  ...overrides,
});

function renderSearch(state: CommitSearchResultsState, shallow: boolean) {
  render(
    <CommitSearchResults
      results={state}
      selectedRow="uncommitted"
      onSelectRow={vi.fn()}
      onClose={vi.fn()}
      onLoadMore={vi.fn()}
      onRetry={vi.fn()}
      onRequestSearch={vi.fn()}
      shallow={shallow}
    />,
  );
}

function renderHistory(state: FileHistoryState, shallow: boolean) {
  render(
    <FileHistoryList
      history={state}
      selectedRow="uncommitted"
      onSelectRow={vi.fn()}
      onClose={vi.fn()}
      onLoadMore={vi.fn()}
      onRetry={vi.fn()}
      shallow={shallow}
    />,
  );
}

describe("the end of a shallow history (#1319)", () => {
  it("a search that searched every downloaded commit says older ones aren't downloaded", () => {
    renderSearch(results(), true);
    expect(screen.getByText(NOTE)).toBeInTheDocument();
  });

  it("a search with more to load, or in a complete repository, says nothing of it", () => {
    renderSearch(results({ nextCursor: "1:abc" }), true);
    expect(screen.queryByText(NOTE)).toBeNull();
  });

  it("a search in a complete repository says nothing of it", () => {
    renderSearch(results(), false);
    expect(screen.queryByText(NOTE)).toBeNull();
  });

  it("a file history that reached its end says older changes aren't downloaded", () => {
    renderHistory(history(), true);
    expect(screen.getByText(NOTE)).toBeInTheDocument();
  });

  it("a file history with more to load, or still searching, says nothing of it", () => {
    renderHistory(history({ hasMore: true }), true);
    expect(screen.queryByText(NOTE)).toBeNull();
  });

  it("a file history in a complete repository says nothing of it", () => {
    renderHistory(history(), false);
    expect(screen.queryByText(NOTE)).toBeNull();
  });

  it("blame says a boundary commit's lines may be older, where it would say the commit added the file", () => {
    const blame: Blame = {
      commits: [
        { commitId: "aaa111", shortId: "aaa1111", authorName: "Rene", timestamp: 1, previous: null, boundary: true },
        { commitId: "bbb222", shortId: "bbb2222", authorName: "Rene", timestamp: 2, previous: null },
      ],
      lines: [
        { content: "old", commit: 0, origLine: 1 },
        { content: "new", commit: 1, origLine: 2 },
      ],
    };
    render(<BlameView blame={blame} onSelectRow={vi.fn()} onBlameBefore={vi.fn()} />);

    expect(screen.getByRole("button", { name: "Blame before aaa1111" })).toHaveAttribute("title", NOTE);
    expect(screen.getByRole("button", { name: "aaa1111" })).toHaveAttribute("title", `Go to commit aaa1111. ${NOTE}`);
    expect(screen.getByRole("button", { name: "Blame before bbb2222" })).toHaveAttribute(
      "title",
      "This commit added the file, so there is nothing before it to blame.",
    );
    expect(screen.getByRole("button", { name: "bbb2222" })).toHaveAttribute("title", "Go to commit bbb2222");
  });
});
