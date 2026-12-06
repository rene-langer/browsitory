import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Blame, DiffHunk } from "../ipc/RepoClient";
import { DiffViewOptionsProvider } from "../state/DiffViewOptionsProvider";
import { layoutInPane } from "../test/virtualLayout";
import { BlameView } from "./BlameView";
import { DiffView } from "./DiffView";
import { FindScope } from "./FindScope";
import { hasFindScope, openFind, openFindAt } from "./findDocument";
import { ReadOnlyFileSection } from "./ReadOnlyFileSection";
import type { RepoClient } from "../ipc/RepoClient";

afterEach(() => localStorage.clear());

/** One hunk of `count` context lines "line N", with "needle" on the given (0-based) lines. */
function hunkWith(count: number, needles: number[], extra: (i: number) => string = () => ""): DiffHunk {
  return {
    oldStart: 1,
    oldLines: count,
    newStart: 1,
    newLines: count,
    lines: Array.from({ length: count }, (_, i) => ({
      origin: "Context" as const,
      content: `line ${i + 1}${needles.includes(i) ? " needle" : ""}${extra(i)}\n`,
    })),
  };
}

const twoHunks: DiffHunk[] = [
  {
    oldStart: 1,
    oldLines: 2,
    newStart: 1,
    newLines: 2,
    lines: [
      { origin: "Context", content: "first Needle here\n" },
      { origin: "Remove", content: "removed needle\n" },
      { origin: "Add", content: "added needle and needle\n" },
    ],
  },
  {
    oldStart: 40,
    oldLines: 1,
    newStart: 40,
    newLines: 1,
    lines: [{ origin: "Context", content: "nothing to see\n" }],
  },
];

function renderDiff(hunks: DiffHunk[], path = "src/main.rs", onPaneKey = vi.fn()) {
  const result = render(
    <DiffViewOptionsProvider>
      <div onKeyDown={onPaneKey}>
        <FindScope>
          <DiffView hunks={hunks} path={path} onStageHunk={vi.fn()} />
        </FindScope>
      </div>
    </DiffViewOptionsProvider>,
  );
  return { ...result, onPaneKey, diff: () => screen.getByRole("group", { name: "Diff hunks" }) };
}

const ctrlF = (target: Element) => fireEvent.keyDown(target, { key: "f", code: "KeyF", ctrlKey: true });
const findField = () => screen.getByRole("searchbox", { name: "Find" });
const findStatus = () => within(screen.getByRole("search", { name: "Find" })).getByRole("status");
const type = (text: string) => fireEvent.change(findField(), { target: { value: text } });
const matches = (container: HTMLElement) => container.querySelectorAll("mark[data-find]");
const currentMatch = (container: HTMLElement) => container.querySelector('mark[data-find="current"]');

describe("Find in the diff (#1345)", () => {
  it("opens with Ctrl+F in the diff, focused, and counts matches in added, removed and context lines", () => {
    const { diff, container } = renderDiff(twoHunks);
    expect(screen.queryByRole("search", { name: "Find" })).toBeNull();

    ctrlF(diff());
    expect(findField()).toHaveFocus();
    type("needle");

    expect(findStatus()).toHaveTextContent("1 of 4");
    expect(matches(container)).toHaveLength(4);
    expect(currentMatch(container)?.textContent).toBe("Needle");
    expect(currentMatch(container)?.closest(".diff-line")?.textContent).toContain("first Needle here");
  });

  it("highlights only the matched text, keeping each line's text as it was", () => {
    const { diff, container } = renderDiff(twoHunks);
    ctrlF(diff());
    type("needle");
    const added = container.querySelector(".diff-line-add")!;
    expect(added.textContent).toContain("added needle and needle");
    expect([...added.querySelectorAll("mark[data-find]")].map((mark) => mark.textContent)).toEqual(["needle", "needle"]);
  });

  it("moves between matches with Enter, Shift+Enter, F3, Shift+F3 and the buttons, wrapping around", () => {
    const { diff, container } = renderDiff(twoHunks);
    ctrlF(diff());
    type("needle");

    fireEvent.keyDown(findField(), { key: "Enter" });
    expect(findStatus()).toHaveTextContent("2 of 4");
    expect(currentMatch(container)?.closest(".diff-line")?.textContent).toContain("removed needle");
    fireEvent.keyDown(findField(), { key: "F3" });
    fireEvent.click(screen.getByRole("button", { name: "Next match" }));
    expect(findStatus()).toHaveTextContent("4 of 4");
    fireEvent.keyDown(findField(), { key: "Enter" });
    expect(findStatus()).toHaveTextContent("1 of 4");
    fireEvent.keyDown(findField(), { key: "Enter", shiftKey: true });
    expect(findStatus()).toHaveTextContent("4 of 4");
    fireEvent.keyDown(findField(), { key: "F3", shiftKey: true });
    fireEvent.click(screen.getByRole("button", { name: "Previous match" }));
    expect(findStatus()).toHaveTextContent("2 of 4");
    expect(findField()).toHaveFocus();
  });

  it("matches case with Match case", () => {
    const { diff } = renderDiff(twoHunks);
    ctrlF(diff());
    type("Needle");
    expect(findStatus()).toHaveTextContent("1 of 4");

    const matchCase = screen.getByRole("button", { name: "Match case" });
    expect(matchCase).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(matchCase);
    expect(matchCase).toHaveAttribute("aria-pressed", "true");
    expect(findStatus()).toHaveTextContent("1 of 1");
  });

  it("says when nothing matches and disables Previous and Next", () => {
    const { diff, container } = renderDiff(twoHunks);
    ctrlF(diff());
    type("haystack");
    expect(findStatus()).toHaveTextContent("No matches");
    expect(screen.getByRole("button", { name: "Next match" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Previous match" })).toBeDisabled();
    expect(matches(container)).toHaveLength(0);
  });

  it("closes with Escape and with ×, puts the focus back, and keeps Escape from the pane", () => {
    const { diff, onPaneKey, container } = renderDiff(twoHunks);
    diff().focus();
    ctrlF(diff());
    type("needle");
    fireEvent.keyDown(findField(), { key: "Escape" });

    expect(screen.queryByRole("search", { name: "Find" })).toBeNull();
    expect(diff()).toHaveFocus();
    expect(matches(container)).toHaveLength(0);
    expect(onPaneKey.mock.calls.some(([event]) => event.key === "Escape")).toBe(false);

    ctrlF(diff());
    fireEvent.click(screen.getByRole("button", { name: "Close find" }));
    expect(screen.queryByRole("search", { name: "Find" })).toBeNull();
    expect(diff()).toHaveFocus();
  });

  it("keeps the query when opened again, selected, and Ctrl+F in the field selects it", () => {
    const { diff } = renderDiff(twoHunks);
    ctrlF(diff());
    type("needle");
    fireEvent.keyDown(findField(), { key: "Escape" });
    ctrlF(diff());
    expect(findField()).toHaveValue("needle");
    const field = findField() as HTMLInputElement;
    expect([field.selectionStart, field.selectionEnd]).toEqual([0, 6]);
    field.setSelectionRange(6, 6);
    ctrlF(field);
    expect([field.selectionStart, field.selectionEnd]).toEqual([0, 6]);
  });

  it("searches the lines of a long loaded diff beyond the rendered window, and shows the one it moves to", () => {
    // 2,500 lines: loaded on request, then 2,000 render (`DIFF_WINDOW_LINES`).
    const { container } = renderDiff([hunkWith(2500, [10, 2400])]);
    fireEvent.click(screen.getByRole("button", { name: /Load diff/ }));
    ctrlF(screen.getByRole("group", { name: "Diff hunks" }));
    type("needle");

    expect(findStatus()).toHaveTextContent("1 of 2");
    expect(container).not.toHaveTextContent("line 2401 needle");
    fireEvent.keyDown(findField(), { key: "Enter" });
    expect(findStatus()).toHaveTextContent("2 of 2");
    expect(currentMatch(container)?.closest(".diff-line")?.textContent).toContain("line 2401 needle");
  });

  it("doesn't search a collapsed diff's lines, and says so", () => {
    const { container } = renderDiff([hunkWith(2500, [10])]);
    act(() => void openFindAt(screen.getByRole("button", { name: /Load diff/ })));
    type("needle");
    expect(findStatus()).toHaveTextContent("No matches. Not searched: 2,500 lines not loaded");
    expect(matches(container)).toHaveLength(0);
  });

  it("announces the count in a status region", () => {
    const { diff } = renderDiff(twoHunks);
    ctrlF(diff());
    type("needle");
    expect(findStatus()).toHaveAttribute("role", "status");
    expect(findStatus()).toHaveTextContent("1 of 4");
  });
});

describe("Find in a blame (#1345)", () => {
  const blame: Blame = {
    commits: [{ commitId: "a".repeat(40), shortId: "aaaaaaa", authorName: "Rene", timestamp: 1, previous: null }],
    lines: Array.from({ length: 5000 }, (_, i) => ({
      content: i === 4200 ? "the needle" : `line ${i + 1}`,
      commit: 0,
      origLine: i + 1,
    })),
  } as Blame;
  const isList = (element: Element) => element.firstElementChild?.tagName === "TABLE";

  it("finds a line of a long blame not rendered yet and brings it into view", () => {
    const { pane, restore } = layoutInPane(260, { rowTag: "TR", isList });
    try {
      render(
        <FindScope>
          <BlameView blame={blame} onSelectRow={vi.fn()} />
        </FindScope>,
        { container: pane },
      );
      expect(screen.queryByText("the needle")).toBeNull();
      act(() => void openFindAt(pane.querySelector("table")));
      type("NEEDLE");

      expect(findStatus()).toHaveTextContent("1 of 1");
      expect(currentMatch(pane)?.closest("tr")?.getAttribute("data-line-number")).toBe("4201");
    } finally {
      restore();
    }
  });
});

describe("Find across a commit's files (#1345)", () => {
  const client = {} as RepoClient;
  const section = (path: string, hunks: DiffHunk[], collapsed = false) => (
    <ReadOnlyFileSection
      key={path}
      repoPath="/repo"
      client={client}
      path={path}
      diffKey="abc"
      fetchDiff={() => Promise.resolve(hunks)}
      blameAt="abc"
      collapsed={collapsed}
      onToggleCollapse={vi.fn()}
      onSelectRow={vi.fn()}
    />
  );

  it("searches the file headers and every loaded file's lines, in order, and counts collapsed files as not loaded", async () => {
    const { container } = render(
      <DiffViewOptionsProvider>
        <FindScope>
          <ul>
            {section("src/needle.rs", [hunkWith(3, [1])])}
            {section("src/other.rs", [hunkWith(3, [2])])}
            {section("src/collapsed.rs", [hunkWith(3, [0])], true)}
          </ul>
        </FindScope>
      </DiffViewOptionsProvider>,
    );
    await screen.findByText("line 3 needle");
    act(() => void openFindAt(container.querySelector("ul")));
    type("needle");

    expect(findStatus()).toHaveTextContent("1 of 3. Not searched: 1 file not loaded");
    expect(currentMatch(container)?.textContent).toBe("needle");
    expect(currentMatch(container)?.closest("[data-find-path]")).not.toBeNull();
    fireEvent.keyDown(findField(), { key: "Enter" });
    expect(currentMatch(container)?.closest(".diff-line")?.textContent).toContain("line 2 needle");
    fireEvent.keyDown(findField(), { key: "Enter" });
    expect(currentMatch(container)?.closest(".diff-line")?.textContent).toContain("line 3 needle");
  });
});

describe("Opening the find bar (#1345)", () => {
  it("opens the scope holding the focus, and nothing outside one", () => {
    render(
      <DiffViewOptionsProvider>
        <button type="button">outside</button>
        <FindScope>
          <DiffView hunks={twoHunks} path="a.txt" onStageHunk={vi.fn()} />
        </FindScope>
      </DiffViewOptionsProvider>,
    );
    let opened = false;
    act(() => {
      opened = openFindAt(screen.getByRole("button", { name: "outside" }));
    });
    expect(opened).toBe(false);
    expect(screen.queryByRole("search", { name: "Find" })).toBeNull();

    act(() => {
      opened = openFindAt(screen.getByRole("group", { name: "Diff hunks" }));
    });
    expect(opened).toBe(true);
    expect(findField()).toHaveFocus();
  });

  it("tells the palette whether a find bar can open, and opens it", () => {
    const { unmount } = render(
      <DiffViewOptionsProvider>
        <FindScope>
          <DiffView hunks={twoHunks} path="a.txt" />
        </FindScope>
      </DiffViewOptionsProvider>,
    );
    expect(hasFindScope()).toBe(true);
    act(() => void openFind());
    expect(findField()).toHaveFocus();
    unmount();
    expect(hasFindScope()).toBe(false);
  });
});
