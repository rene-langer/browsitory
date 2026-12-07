import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RemoteInfo, TagInfo } from "../ipc/RepoClient";
import { formatAbsoluteDate } from "../lib/formatDate";
import { readTagOrder } from "../lib/tagSort";
import { TagPanel } from "./TagPanel";
import { describedByText } from "../test/describedBy";
import { layoutInPane, ROW } from "../test/virtualLayout";

const tag: TagInfo = {
  name: "v1.0.0",
  targetId: "abc123",
  commitId: "abc123",
  annotated: false,
  message: null,
  taggerName: null,
  timestamp: null,
  creatorTimestamp: null,
  versionRank: 0,
};

const origin: RemoteInfo = {
  name: "origin",
  fetchUrl: "../origin.git",
  pushUrl: null,
  authMode: null,
  authUsername: null,
};

const backup: RemoteInfo = {
  name: "backup",
  fetchUrl: "../backup.git",
  pushUrl: null,
  authMode: null,
  authUsername: null,
};

type Props = Parameters<typeof TagPanel>[0];

function props(overrides: Partial<Props> = {}): Props {
  return {
    tags: [tag],
    remotes: [origin],
    onDelete: vi.fn().mockResolvedValue(undefined),
    onDeleteFromRemote: vi.fn(),
    onPush: vi.fn(),
    onPushTag: vi.fn(),
    onBranchFromCommit: vi.fn(),
    onCheckoutCommit: vi.fn(),
    onGoToTag: vi.fn(),
    pushDisabled: false,
    operationDisabledReason: null,
    ...overrides,
  };
}

function renderPanel(overrides: Partial<Props> = {}) {
  localStorage.removeItem("sidebar-tags");
  const all = props(overrides);
  const result = render(<TagPanel {...all} />);
  fireEvent.click(screen.getByRole("button", { name: "Tags" }));
  return { ...result, props: all };
}

/** The row of tag `name`: an `<li>` holding the checkbox, the row's button and the "…" (#355). */
const tagRow = (name: string) =>
  screen.getByRole("button", { name: `Actions for ${name}` }).closest("li") as HTMLElement;

/** The row's own button, its Tab stop (see `ListRow`'s `leading` and `actions`). */
const tagRowButton = (name: string) => within(tagRow(name)).getByRole("button", { name: new RegExp(`^${name}`) });

const openMenu = (name: string) => fireEvent.click(screen.getByRole("button", { name: `Actions for ${name}` }));

describe("TagPanel annotated tags (#1297)", () => {
  it("shows an annotated tag's tagger, date and message as the row's tooltip", () => {
    const annotated: TagInfo = {
      ...tag,
      name: "v2.0",
      annotated: true,
      message: "Release 2.0\n\nFixes the thing.\n",
      taggerName: "Ada Lovelace",
      timestamp: 1_700_000_000,
      creatorTimestamp: null,
      versionRank: 0,
    };
    renderPanel({ tags: [annotated, tag] });

    expect(within(tagRow("v2.0")).getByText("v2.0")).toHaveAttribute(
      "title",
      `Tag v2.0\nAda Lovelace, ${formatAbsoluteDate(1_700_000_000)}\n\nRelease 2.0\n\nFixes the thing.`,
    );
    expect(within(tagRow("v1.0.0")).getByText("v1.0.0")).toHaveAttribute("title", "v1.0.0");
  });

  it("shortens a long message in the tooltip", () => {
    const message = Array.from({ length: 12 }, (_, line) => `line ${line + 1}`).join("\n");
    const annotated: TagInfo = { ...tag, name: "v3.0", annotated: true, message, taggerName: "Ada", timestamp: 1_700_000_000, creatorTimestamp: null, versionRank: 0 };
    renderPanel({ tags: [annotated] });

    const title = within(tagRow("v3.0")).getByText("v3.0").getAttribute("title") ?? "";
    expect(title.endsWith("line 1\nline 2\nline 3\nline 4\nline 5\nline 6\n…")).toBe(true);
  });
});

describe("TagPanel user commands (#895)", () => {
  it("lists the user commands set for tags and runs one on the tag", () => {
    const onRunUserCommand = vi.fn();
    const release = {
      id: "release",
      name: "Release notes",
      commandLine: "notes ${ref}",
      workingDirectory: null,
      targets: ["Tag" as const],
      confirm: false,
      showOutput: true,
      refresh: false,
      variables: ["ref" as const],
      problem: null,
    };
    renderPanel({ userCommands: [release], onRunUserCommand });
    openMenu("v1.0.0");
    fireEvent.click(screen.getByRole("menuitem", { name: /Release notes/ }));
    expect(onRunUserCommand).toHaveBeenCalledWith(release, {
      commitId: "abc123",
      branch: null,
      refName: "refs/tags/v1.0.0",
      paths: [],
    });
  });
});

describe("TagPanel", () => {
  // #438: tags are created from the graph and the palette; the panel is the tag list.
  it("has no create form and points to where tags are created when there are none", () => {
    renderPanel({ tags: [] });

    expect(screen.queryByRole("form", { name: "Create tag" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Create tag" })).toBeNull();
    expect(screen.getByText(/choose Create tag… in its menu in the graph/)).toBeInTheDocument();
  });

  it("shows one compact row per tag: checkbox, name in its own element, kind and an actions button", () => {
    renderPanel({ tags: [tag, { ...tag, name: "v2", annotated: true }] });

    const rows = Array.from(screen.getByRole("list", { name: "Tags" }).children) as HTMLElement[];
    expect(rows).toHaveLength(2);
    // A focusable row: a click or Enter goes to the tag's commit (#441).
    expect(within(rows[0]).getByRole("button", { name: /^v1\.0\.0/ })).toHaveAttribute("tabindex", "0");
    expect(within(rows[0]).getByText("v1.0.0").tagName).toBe("SPAN");
    expect(within(rows[0]).getByText("Lightweight")).toBeInTheDocument();
    expect(within(rows[1]).getByText("Annotated")).toBeInTheDocument();
    // No inline action buttons besides the row's own button and the menu button.
    expect(within(rows[0]).getAllByRole("button")).toHaveLength(2);
    expect(within(rows[0]).getByRole("button", { name: "Actions for v1.0.0" })).toHaveAttribute("aria-haspopup", "menu");
  });

  it("filters the list by name, case-insensitively", () => {
    renderPanel({ tags: [tag, { ...tag, name: "release-2" }, { ...tag, name: "V1.1" }] });

    fireEvent.change(screen.getByLabelText("Filter tags"), { target: { value: "v1" } });

    const list = screen.getByRole("list", { name: "Tags" });
    expect(within(list).getByText("v1.0.0")).toBeInTheDocument();
    expect(within(list).getByText("V1.1")).toBeInTheDocument();
    expect(within(list).queryByText("release-2")).toBeNull();

    fireEvent.change(screen.getByLabelText("Filter tags"), { target: { value: "nothing" } });
    expect(screen.getByText("No tags match “nothing”.")).toBeInTheDocument();
  });

  it("offers the tag badge menu's actions in the row menu", () => {
    const { props: p } = renderPanel({ remotes: [origin, backup] });

    openMenu("v1.0.0");
    expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
      "Push v1.0.0 to origin",
      "Push v1.0.0 to backup",
      "Branch from tag",
      "Switch to (detached)",
      "Copy tag name",
      "Delete from remote…",
      "Delete tag…",
    ]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Push v1.0.0 to backup" }));
    expect(p.onPushTag).toHaveBeenCalledWith("backup", "v1.0.0");

    openMenu("v1.0.0");
    fireEvent.click(screen.getByRole("menuitem", { name: "Branch from tag" }));
    expect(p.onBranchFromCommit).toHaveBeenCalledWith("abc123");

    openMenu("v1.0.0");
    fireEvent.click(screen.getByRole("menuitem", { name: "Switch to (detached)" }));
    expect(p.onCheckoutCommit).toHaveBeenCalledWith("abc123");

    openMenu("v1.0.0");
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete from remote…" }));
    expect(p.onDeleteFromRemote).toHaveBeenCalledWith("v1.0.0");
  });

  it("copies the tag name, even while an operation runs (#614)", () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    renderPanel({ pushDisabled: true, operationDisabledReason: "A transfer is in progress." });

    openMenu("v1.0.0");
    const item = screen.getByRole("menuitem", { name: "Copy tag name" });
    expect(item).not.toHaveAttribute("aria-disabled");
    fireEvent.click(item);

    expect(writeText).toHaveBeenCalledWith("v1.0.0");
  });

  it("leaves out the commit actions for a tag that doesn't point at a commit", () => {
    renderPanel({ tags: [{ ...tag, commitId: null }] });
    openMenu("v1.0.0");
    expect(screen.queryByRole("menuitem", { name: "Branch from tag" })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: "Switch to (detached)" })).toBeNull();
  });

  it("compares the tag with the current branch from the row menu, by its full ref (#119)", () => {
    const onCompareTag = vi.fn();
    renderPanel({ onCompareTag, currentBranch: "main" });

    openMenu("v1.0.0");
    expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
      "Push v1.0.0 to origin",
      "Branch from tag",
      "Switch to (detached)",
      "Compare with current branch",
      "Copy tag name",
      "Delete from remote…",
      "Delete tag…",
    ]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Compare with current branch" }));

    expect(onCompareTag).toHaveBeenCalledWith("refs/tags/v1.0.0", "v1.0.0");
  });

  it("exports the tag's commit as an archive from the row menu, not for a tag of a tree (#1303)", () => {
    const onExportArchive = vi.fn();
    renderPanel({
      tags: [tag, { ...tag, name: "tree-tag", commitId: null }],
      onCompareTag: vi.fn(),
      currentBranch: "main",
      onExportArchive,
    });

    openMenu("v1.0.0");
    expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
      "Push v1.0.0 to origin",
      "Branch from tag",
      "Switch to (detached)",
      "Compare with current branch",
      "Export as archive…",
      "Copy tag name",
      "Delete from remote…",
      "Delete tag…",
    ]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Export as archive…" }));
    expect(onExportArchive).toHaveBeenCalledWith(tag.commitId, "v1.0.0");

    openMenu("tree-tag");
    expect(screen.queryByRole("menuitem", { name: "Export as archive…" })).toBeNull();
  });

  it("offers Compare with HEAD on a detached HEAD, and no compare for a tag that doesn't point at a commit (#119)", () => {
    renderPanel({
      tags: [tag, { ...tag, name: "tree-tag", commitId: null }],
      onCompareTag: vi.fn(),
      currentBranch: null,
    });

    openMenu("v1.0.0");
    expect(screen.getByRole("menuitem", { name: "Compare with HEAD" })).not.toHaveAttribute("aria-disabled");
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });

    openMenu("tree-tag");
    expect(screen.queryByRole("menuitem", { name: "Compare with HEAD" })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: "Compare with current branch" })).toBeNull();
  });

  it("selects the tag's commit when its row is clicked or activated by key (#441)", () => {
    const { props: given } = renderPanel();
    const row = tagRow("v1.0.0");
    const rowButton = tagRowButton("v1.0.0");

    expect(rowButton).toHaveAttribute("tabindex", "0");
    fireEvent.click(row);
    fireEvent.keyDown(rowButton, { key: "Enter" });
    fireEvent.keyDown(rowButton, { key: " " });
    expect(given.onGoToTag).toHaveBeenCalledTimes(3);
    expect(given.onGoToTag).toHaveBeenCalledWith(tag);

    // The checkbox and the "…" keep their own meaning.
    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    openMenu("v1.0.0");
    expect(given.onGoToTag).toHaveBeenCalledTimes(3);
  });

  it("opens the row menu from the focused row with Shift+F10 or the Menu key", () => {
    renderPanel();
    const row = tagRowButton("v1.0.0");

    expect(row).toHaveAttribute("aria-keyshortcuts", "Shift+F10 ContextMenu");
    fireEvent.keyDown(row, { key: "F10", shiftKey: true });
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    fireEvent.keyDown(row, { key: "ContextMenu" });
    expect(screen.getByRole("menu")).toBeInTheDocument();
  });

  it("opens the row menu by right-click and from the keyboard (Shift+F10, Menu key)", () => {
    renderPanel();
    const row = screen.getByRole("list", { name: "Tags" }).querySelector("li")!;

    fireEvent.contextMenu(row);
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();

    fireEvent.keyDown(screen.getByRole("button", { name: "Actions for v1.0.0" }), { key: "F10", shiftKey: true });
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });

    fireEvent.keyDown(screen.getByRole("checkbox", { name: "Select v1.0.0" }), { key: "ContextMenu" });
    expect(screen.getByRole("menu")).toBeInTheDocument();
  });

  it("disables Delete from remote… without a remote, and explains why", () => {
    renderPanel({ remotes: [] });
    openMenu("v1.0.0");

    const item = screen.getByRole("menuitem", { name: "Delete from remote…" });
    expect(item).toHaveAttribute("aria-disabled", "true");
    expect(item).toHaveAttribute("title", "No remote configured.");
  });

  it("disables the mutating menu items while an operation runs, with the reason as their title", () => {
    renderPanel({ pushDisabled: true, operationDisabledReason: "A transfer is in progress." });
    openMenu("v1.0.0");

    for (const name of ["Push v1.0.0 to origin", "Switch to (detached)", "Delete from remote…", "Delete tag…"]) {
      const item = screen.getByRole("menuitem", { name });
      expect(item).toHaveAttribute("aria-disabled", "true");
      expect(item).toHaveAttribute("title", "A transfer is in progress.");
    }
  });

  it("says the remote copy stays and Undo brings the tag back (#989)", () => {
    renderPanel();
    openMenu("v1.0.0");
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete tag…" }));
    const dialog = screen.getByRole("dialog", { name: "Delete local tag v1.0.0" });
    expect(within(dialog).getByRole("heading", { name: "Delete local tag v1.0.0" })).toBeInTheDocument();
    expect(dialog).toHaveTextContent("A copy of the tag on a remote stays.");
    expect(dialog).toHaveTextContent("Undo brings it back.");
  });

  it("deletes only after the local-delete confirmation", () => {
    const { props: p } = renderPanel();

    openMenu("v1.0.0");
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete tag…" }));
    const dialog = screen.getByRole("dialog", { name: "Delete local tag v1.0.0" });
    expect(p.onDelete).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete tag" }));

    expect(p.onDelete).toHaveBeenCalledWith("v1.0.0");
  });

  it("has no push form until tags are ticked, then pushes them from the selection bar (#674)", () => {
    const { props: p } = renderPanel();

    expect(screen.queryByRole("group", { name: "Selected tags" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Push/ })).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    const bar = screen.getByRole("group", { name: "Selected tags" });
    expect(bar).toHaveTextContent("1 selected");
    // One remote: no picker, the button names it.
    expect(within(bar).queryByRole("combobox")).toBeNull();
    fireEvent.click(within(bar).getByRole("button", { name: "Push to origin" }));

    expect(p.onPush).toHaveBeenCalledWith("origin", ["v1.0.0"]);
  });

  it("picks the remote in the selection bar when there are several", () => {
    const { props: p } = renderPanel({ remotes: [origin, backup] });

    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    const bar = screen.getByRole("group", { name: "Selected tags" });
    fireEvent.change(within(bar).getByRole("combobox", { name: "Remote" }), { target: { value: "backup" } });
    fireEvent.click(within(bar).getByRole("button", { name: "Push" }));

    expect(p.onPush).toHaveBeenCalledWith("backup", ["v1.0.0"]);
  });

  it("keeps the remote picker usable while pushing is blocked: the Push button says why (#748)", () => {
    renderPanel({ remotes: [origin, backup], pushDisabled: true, operationDisabledReason: "A transfer is in progress." });

    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    const bar = screen.getByRole("group", { name: "Selected tags" });
    const picker = within(bar).getByRole("combobox", { name: "Remote" });
    expect(picker).toBeEnabled();
    expect(picker).not.toHaveAttribute("title");
    expect(describedByText(within(bar).getByRole("button", { name: "Push" }))).toBe("A transfer is in progress.");
  });

  it("says why an open delete confirmation can't delete once the repository is busy (#748)", () => {
    const { props: p, rerender } = renderPanel();
    openMenu("v1.0.0");
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete tag…" }));
    rerender(<TagPanel {...p} pushDisabled operationDisabledReason="A transfer is in progress." />);
    const dialog = screen.getByRole("dialog", { name: "Delete local tag v1.0.0" });
    const confirm = within(dialog).getByRole("button", { name: "Delete tag" });
    expect(confirm).toBeDisabled();
    expect(describedByText(confirm)).toBe("A transfer is in progress.");
    expect(within(dialog).getAllByText("A transfer is in progress.")).toHaveLength(1);
    fireEvent.click(confirm);
    expect(p.onDelete).not.toHaveBeenCalled();
  });

  it("clears the selection, which hides the bar", () => {
    renderPanel();

    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));

    expect(screen.getByRole("checkbox", { name: "Select v1.0.0" })).not.toBeChecked();
    expect(screen.queryByRole("group", { name: "Selected tags" })).toBeNull();
  });

  it("selects every tag the filter shows with Select all, and only those", () => {
    const tags = ["v1.0.0", "v1.1.0", "v2.0.0"].map((name) => ({ ...tag, name }));
    const { props: p } = renderPanel({ tags });

    fireEvent.change(screen.getByRole("searchbox", { name: "Filter tags" }), { target: { value: "v1." } });
    const selectAll = screen.getByRole("checkbox", { name: "Select all shown" });
    fireEvent.click(selectAll);
    expect(selectAll).toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Push to origin" }));
    expect(p.onPush).toHaveBeenCalledWith("origin", ["v1.0.0", "v1.1.0"]);

    // Some but not all shown: mixed; a click selects the rest, the next clears them.
    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.1.0" }));
    expect(selectAll).not.toBeChecked();
    expect(selectAll).toHaveProperty("indeterminate", true);
    fireEvent.click(selectAll);
    expect(selectAll).toBeChecked();
    fireEvent.click(selectAll);
    expect(screen.queryByRole("group", { name: "Selected tags" })).toBeNull();
  });

  it("selects a newly available remote after the remotes refresh", () => {
    const onPush = vi.fn();
    const { rerender } = renderPanel({ remotes: [], onPush });

    rerender(<TagPanel {...props({ remotes: [origin, backup], onPush })} />);
    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    fireEvent.click(screen.getByRole("button", { name: "Push" }));

    expect(onPush).toHaveBeenCalledWith("origin", ["v1.0.0"]);
  });

  it("says why it can't push without a remote", () => {
    const { props: p } = renderPanel({ remotes: [] });

    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    const push = screen.getByRole("button", { name: "Push" });
    expect(push).toHaveAttribute("aria-disabled", "true");
    expect(push).toHaveAccessibleDescription("Add a remote to push tags to.");
    fireEvent.click(push);
    expect(p.onPush).not.toHaveBeenCalled();
  });

  it("prunes selections for tags removed by a refresh", () => {
    const onPush = vi.fn();
    const { rerender } = renderPanel({ onPush });

    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    rerender(<TagPanel {...props({ tags: [], onPush })} />);

    expect(screen.queryByRole("group", { name: "Selected tags" })).toBeNull();
  });

  // Disabled buttons went inert with no explanation — issue #31/UX-003, #664.
  it("blocks pushing while an operation runs and says why", () => {
    const { props: p } = renderPanel({ pushDisabled: true, operationDisabledReason: "A transfer is in progress." });

    fireEvent.click(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
    const push = screen.getByRole("button", { name: "Push to origin" });
    expect(push).toHaveAttribute("aria-disabled", "true");
    expect(push).toHaveAccessibleDescription("A transfer is in progress.");
    fireEvent.click(push);
    expect(p.onPush).not.toHaveBeenCalled();
  });
});

// #1069: only the rows in view render, as in the Stashes and Reflog sections (#775).
describe("TagPanel — windowed rows", () => {
  const many: TagInfo[] = Array.from({ length: 1000 }, (_, n) => ({ ...tag, name: `v${n}` }));

  function renderInPane(overrides: Partial<Props> = {}) {
    localStorage.removeItem("sidebar-tags");
    const layout = layoutInPane();
    const all = props({ tags: many, ...overrides });
    const utils = render(<TagPanel {...all} />, { container: layout.pane });
    fireEvent.click(screen.getByRole("button", { name: "Tags" }));
    const rows = () => [...screen.getByRole("list", { name: "Tags" }).querySelectorAll<HTMLElement>(":scope > li")];
    return { ...utils, ...layout, rows, props: all };
  }

  it("renders the rows in view plus a margin, and pads for the rest", () => {
    const { rows, restore } = renderInPane();
    try {
      const rendered = rows();
      // Rows 0–9 are in view, 20 more below them.
      expect(rendered).toHaveLength(30);
      expect(within(rendered[0]).getByText("v0")).toBeInTheDocument();
      expect(rendered[1]).toHaveAttribute("data-row-index", "1");
      const list = rendered[0].parentElement!;
      expect(list.style.paddingTop).toBe("0px");
      expect(list.style.paddingBottom).toBe(`${(1000 - 30) * ROW}px`);
    } finally {
      restore();
    }
  });

  it("renders the rows of the scrolled-to part", () => {
    const { rows, scrollTo, restore } = renderInPane();
    try {
      scrollTo(ROW * 500);
      const rendered = rows();
      expect(rendered[0]).toHaveAttribute("data-row-index", "480");
      expect(within(rendered[0]).getByText("v480")).toBeInTheDocument();
      expect(rendered.at(-1)).toHaveAttribute("data-row-index", "529");
      expect(rendered[0].parentElement!.style.paddingTop).toBe(`${480 * ROW}px`);
    } finally {
      restore();
    }
  });

  it("windows the tags the filter shows, counted among those", () => {
    const { rows, restore } = renderInPane();
    try {
      // v9, v90–v99, v900–v999: 111 tags.
      fireEvent.change(screen.getByRole("searchbox", { name: "Filter tags" }), { target: { value: "v9" } });
      const rendered = rows();
      expect(rendered).toHaveLength(30);
      expect(within(rendered[0]).getByText("v9")).toBeInTheDocument();
      expect(rendered[1]).toHaveAttribute("data-row-index", "1");
      expect(rendered[0].parentElement!.style.paddingBottom).toBe(`${(111 - 30) * ROW}px`);
    } finally {
      restore();
    }
  });

  it("selects every tag with Select all, rendered or not, and keeps rows far down ticked", () => {
    const { scrollTo, restore, props: p } = renderInPane();
    try {
      const selectAll = screen.getByRole("checkbox", { name: "Select all" });
      fireEvent.click(selectAll);
      expect(screen.getByRole("group", { name: "Selected tags" })).toHaveTextContent("1000 selected");
      scrollTo(ROW * 500);
      expect(screen.getByRole("checkbox", { name: "Select v510" })).toBeChecked();

      fireEvent.click(screen.getByRole("checkbox", { name: "Select v510" }));
      expect(screen.getByRole("group", { name: "Selected tags" })).toHaveTextContent("999 selected");
      expect(selectAll).toHaveProperty("indeterminate", true);
      fireEvent.click(screen.getByRole("button", { name: "Push to origin" }));
      expect(p.onPush).toHaveBeenCalledWith(
        "origin",
        many.map((each) => each.name).filter((name) => name !== "v510"),
      );
    } finally {
      restore();
    }
  });

  it("keeps the selection in the order ticked, and prunes tags a refresh removed", () => {
    const { rerender, restore, props: p } = renderInPane();
    try {
      for (const name of ["v3", "v1", "v2"]) fireEvent.click(screen.getByRole("checkbox", { name: `Select ${name}` }));
      rerender(<TagPanel {...p} tags={many.filter((each) => each.name !== "v1")} />);

      expect(screen.getByRole("group", { name: "Selected tags" })).toHaveTextContent("2 selected");
      fireEvent.click(screen.getByRole("button", { name: "Push to origin" }));
      expect(p.onPush).toHaveBeenCalledWith("origin", ["v3", "v2"]);
    } finally {
      restore();
    }
  });
});

describe("TagPanel — Create tag at HEAD… (#649)", () => {
  it("offers a + in the header that opens Create tag at HEAD, also with no tags yet", () => {
    const onCreateTagAtHead = vi.fn();
    render(<TagPanel {...props({ tags: [], onCreateTagAtHead })} />);
    fireEvent.click(screen.getByRole("button", { name: "Create tag at HEAD…" }));
    expect(onCreateTagAtHead).toHaveBeenCalledOnce();
  });

  it("has no + without a HEAD commit", () => {
    render(<TagPanel {...props()} />);
    expect(screen.queryByRole("button", { name: "Create tag at HEAD…" })).not.toBeInTheDocument();
  });
});

// #1141: deleting a row from its menu keeps the focus in the list, as the Stashes section does.
describe("TagPanel — focus after deleting a tag (#1141)", () => {
  const named = (name: string): TagInfo => ({ ...tag, name });

  async function deleteFromMenu(name: string, tags: TagInfo[], left: TagInfo[]) {
    let finish = () => {};
    const onDelete = vi.fn(() => new Promise<void>((resolve) => (finish = resolve)));
    const { rerender, props: p } = renderPanel({ tags, onDelete });
    const actions = screen.getByRole("button", { name: `Actions for ${name}` });
    actions.focus();
    fireEvent.click(actions);
    fireEvent.click(screen.getByRole("menuitem", { name: "Delete tag…" }));
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete tag" }));
    expect(onDelete).toHaveBeenCalledWith(name);
    rerender(<TagPanel {...p} tags={left} />);
    await act(async () => finish());
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  }

  it("moves the focus to the row now in that place", async () => {
    await deleteFromMenu("v2", [named("v1"), named("v2"), named("v3")], [named("v1"), named("v3")]);
    expect(screen.getByRole("button", { name: "Actions for v3" })).toHaveFocus();
  });

  it("moves the focus to the last row after deleting the last one", async () => {
    await deleteFromMenu("v3", [named("v1"), named("v2"), named("v3")], [named("v1"), named("v2")]);
    expect(screen.getByRole("button", { name: "Actions for v2" })).toHaveFocus();
  });

  it("moves the focus to the section header after deleting the only tag", async () => {
    await deleteFromMenu("v1", [named("v1")], []);
    expect(screen.getByRole("button", { name: "Tags" })).toHaveFocus();
  });
});

// #355: the row's button holds no control of its own; the checkbox and "…" sit beside it.
describe("TagPanel row semantics (#355)", () => {
  it("keeps the checkbox and the '…' button outside the row's button", () => {
    renderPanel({ tags: [tag] });
    const item = tagRow("v1.0.0");
    expect(item).not.toHaveAttribute("role");
    const rowButton = within(item).getByRole("button", { name: /^v1\.0\.0/ });
    expect(rowButton).toHaveAttribute("tabindex", "0");
    expect(within(rowButton).queryByRole("button")).toBeNull();
    expect(within(rowButton).queryByRole("checkbox")).toBeNull();
    expect(item).toContainElement(screen.getByRole("checkbox", { name: "Select v1.0.0" }));
  });
});

describe("TagPanel sort order (#1351)", () => {
  const ranked = (name: string, versionRank: number, creatorTimestamp: number | null): TagInfo => ({
    ...tag,
    name,
    versionRank,
    creatorTimestamp,
  });
  // The backend's order (git's `tag.sort`, here none: by name), and each tag's version and date.
  const tags = [ranked("v1.10.0", 2, 100), ranked("v1.9.0", 1, 300), ranked("v2.0.0", 3, 200), ranked("alpha", 0, null)];
  const rowNames = () =>
    screen.getAllByRole("button", { name: /^Actions for / }).map((b) => b.getAttribute("aria-label")!.slice(12));
  const sortSelect = () => screen.getByRole("combobox", { name: "Sort tags" });

  beforeEach(() => localStorage.clear());

  it("lists the tags in the backend's order until an order is chosen", () => {
    renderPanel({ tags, repoPath: "/repo/a" });
    expect(sortSelect()).toHaveValue("");
    expect(within(sortSelect()).getByRole("option", { selected: true })).toHaveTextContent("Default order");
    expect(rowNames()).toEqual(["v1.10.0", "v1.9.0", "v2.0.0", "alpha"]);
  });

  it("sorts by name, by version or by date, newest first", () => {
    renderPanel({ tags, repoPath: "/repo/a" });
    fireEvent.change(sortSelect(), { target: { value: "version" } });
    expect(rowNames()).toEqual(["v2.0.0", "v1.10.0", "v1.9.0", "alpha"]);
    fireEvent.change(sortSelect(), { target: { value: "date" } });
    expect(rowNames()).toEqual(["v1.9.0", "v2.0.0", "v1.10.0", "alpha"]);
    fireEvent.change(sortSelect(), { target: { value: "name" } });
    expect(rowNames()).toEqual(["alpha", "v1.10.0", "v1.9.0", "v2.0.0"]);
  });

  it("remembers the order per repository, and Default order forgets it", () => {
    const first = renderPanel({ tags, repoPath: "/repo/a" });
    fireEvent.change(sortSelect(), { target: { value: "version" } });
    first.unmount();

    const again = renderPanel({ tags, repoPath: "/repo/a" });
    expect(sortSelect()).toHaveValue("version");
    expect(rowNames()).toEqual(["v2.0.0", "v1.10.0", "v1.9.0", "alpha"]);
    again.unmount();

    const other = renderPanel({ tags, repoPath: "/repo/b" });
    expect(sortSelect()).toHaveValue("");
    other.unmount();

    renderPanel({ tags, repoPath: "/repo/a" });
    fireEvent.change(sortSelect(), { target: { value: "" } });
    expect(rowNames()).toEqual(["v1.10.0", "v1.9.0", "v2.0.0", "alpha"]);
    expect(readTagOrder("/repo/a")).toBeNull();
  });

  it("keeps the order while filtering", () => {
    renderPanel({ tags, repoPath: "/repo/a" });
    fireEvent.change(sortSelect(), { target: { value: "version" } });
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter tags" }), { target: { value: "v1" } });
    expect(rowNames()).toEqual(["v1.10.0", "v1.9.0"]);
  });
});
