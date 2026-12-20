import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { COMMIT_MESSAGE_COLUMNS, type RepoClient } from "../ipc/RepoClient";
import { CommitMessageSettingsProvider } from "../state/CommitMessageSettingsProvider";
import { __resetAutoFetchForTests, readAutoFetchOverride } from "../lib/autoFetch";
import { readCommitAllWhenNothingStaged, readRecordOrigin } from "../lib/commitOptions";
import { FetchSettingsProvider } from "../state/FetchSettingsProvider";
import {
  CommitMessageSection,
  DiffSection,
  ExternalToolsSection,
  FetchSection,
  PreferencesDialog,
  PreferencesSection,
  SshSection,
  UpdatesSection,
  type PreferencesGroup,
  type PreferencesGroupId,
} from "./PreferencesDialog";
import { UpdateSettingsProvider } from "../state/UpdateSettingsProvider";
import type { UpdateCheckOutcome } from "../state/updateCheck";
import { DiffSettingsProvider } from "../state/DiffSettingsProvider";
import { within } from "@testing-library/react";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { AppearanceSettingsProvider } from "../state/AppearanceSettingsProvider";
import { AppearanceSection, GraphSection, LayoutSection } from "./PreferencesDialog";
import { readCommitBoxPosition, readDetailsPosition } from "../lib/layoutPreferences";
import { readGraphDateColumn, readGraphOrder, readShowGraphStashes } from "../lib/graphPreferences";

function renderTools(client: Partial<RepoClient>, toolHost: "desktop" | "vscode" = "desktop", repoPath: string | null = "/r") {
  const onClose = vi.fn();
  render(
    <PreferencesDialog
      onClose={onClose}
      groups={[{ id: "external-tools", label: "External tools", content: <ExternalToolsSection client={fakeRepoClient(client)} repoPath={repoPath} toolHost={toolHost} /> }]}
    />,
  );
  return onClose;
}

const noTools = async () => ({ diffTool: null, mergeTool: null });

describe("PreferencesDialog", () => {
  it("is a dialog named Preferences with an External tools section", async () => {
    renderTools({ getExternalToolSettings: async () => ({ editor: null, terminal: null }), getGitTools: noTools });
    expect(screen.getByRole("dialog", { name: "Preferences" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Preferences" })).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "External tools" })).toBeInTheDocument();
    await screen.findByLabelText("Editor command");
  });

  it("loads, edits and saves the editor and terminal commands, blank as null", async () => {
    const setExternalToolSettings = vi.fn(async () => {});
    renderTools({
      getExternalToolSettings: async () => ({ editor: "code", terminal: null }),
      setExternalToolSettings,
      getGitTools: noTools,
    });
    const editor = await screen.findByLabelText("Editor command");
    await waitFor(() => expect(editor).toHaveValue("code"));
    expect(editor).toHaveAttribute("placeholder", "System default app");
    const terminal = screen.getByLabelText("Terminal command");
    expect(terminal).toHaveAttribute("placeholder", "System default terminal");
    expect(screen.getByText("Placeholders: {file}, {line}, {dir}")).toBeInTheDocument();

    fireEvent.change(editor, { target: { value: "  " } });
    fireEvent.blur(editor);
    await waitFor(() => expect(setExternalToolSettings).toHaveBeenCalledWith({ editor: null, terminal: null }));
    fireEvent.change(terminal, { target: { value: " kitty --directory {dir} " } });
    fireEvent.blur(terminal);

    await waitFor(() =>
      expect(setExternalToolSettings).toHaveBeenLastCalledWith({ editor: null, terminal: "kitty --directory {dir}" }),
    );
  });

  it("shows a failed save", async () => {
    renderTools({
      getExternalToolSettings: async () => ({ editor: null, terminal: null }),
      setExternalToolSettings: async () => {
        throw new Error("disk full");
      },
      getGitTools: noTools,
    });
    const editor = await screen.findByLabelText("Editor command");
    await waitFor(() => expect(editor).toBeEnabled());
    fireEvent.change(editor, { target: { value: "code" } });
    fireEvent.blur(editor);
    expect(await screen.findByText("disk full")).toBeInTheDocument();
  });

  it("shows git diff and merge tools read-only with their source and problems", async () => {
    const getGitTools = vi.fn(async () => ({
      diffTool: { name: "meld", command: "meld $LOCAL $REMOTE", source: "Global" as const, viaMergeTool: true, problem: null },
      mergeTool: {
        name: "evil",
        command: null,
        source: "Local" as const,
        viaMergeTool: false,
        problem: "merge.tool is set only in this repository's git config, which Browsitory ignores.",
      },
    }));
    renderTools({
      getExternalToolSettings: async () => ({ editor: null, terminal: null }),
      setExternalToolSettings: vi.fn(),
      getGitTools,
    });
    expect(await screen.findByText("meld $LOCAL $REMOTE")).toBeInTheDocument();
    expect(getGitTools).toHaveBeenCalledWith("/r");
    expect(screen.getByText("Diff tool")).toBeInTheDocument();
    expect(screen.getByText("Merge tool")).toBeInTheDocument();
    expect(screen.getByText("meld")).toBeInTheDocument();
    expect(screen.getByText("from merge.tool in global git config")).toBeInTheDocument();
    expect(screen.getByText("evil")).toBeInTheDocument();
    expect(
      screen.getByText("merge.tool is set only in this repository's git config, which Browsitory ignores."),
    ).toBeInTheDocument();
  });

  it("shows Not configured when git has no tools", async () => {
    renderTools({
      getExternalToolSettings: async () => ({ editor: null, terminal: null }),
      setExternalToolSettings: vi.fn(),
      getGitTools: noTools,
    });
    expect(await screen.findAllByText("Not configured")).toHaveLength(2);
  });

  it("saves the editor and terminal commands on blur, like every other setting, with no Save button (#1017)", async () => {
    const setExternalToolSettings = vi.fn(async () => {});
    renderTools({
      getExternalToolSettings: async () => ({ editor: "code", terminal: null }),
      setExternalToolSettings,
      getGitTools: noTools,
    });
    const editor = await screen.findByLabelText("Editor command");
    await waitFor(() => expect(editor).toHaveValue("code"));
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();

    fireEvent.change(editor, { target: { value: " subl {file}:{line} " } });
    expect(setExternalToolSettings).not.toHaveBeenCalled();
    fireEvent.blur(editor);
    await waitFor(() =>
      expect(setExternalToolSettings).toHaveBeenCalledWith({ editor: "subl {file}:{line}", terminal: null }),
    );

    const terminal = screen.getByLabelText("Terminal command");
    fireEvent.change(terminal, { target: { value: "kitty" } });
    fireEvent.keyDown(terminal, { key: "Enter" });
    await waitFor(() =>
      expect(setExternalToolSettings).toHaveBeenLastCalledWith({ editor: "subl {file}:{line}", terminal: "kitty" }),
    );
  });

  it("tells how to set up a git tool that isn't configured, with a link to the guide (#1017)", async () => {
    const openExternalUrl = vi.fn(async () => {});
    renderTools({
      getExternalToolSettings: async () => ({ editor: null, terminal: null }),
      getGitTools: noTools,
      openExternalUrl,
    });
    expect(await screen.findByText(/Set diff\.tool in your git config/)).toBeInTheDocument();
    expect(screen.getByText(/Set merge\.tool in your git config/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Diff and merge tools in the user guide" }));
    expect(openExternalUrl).toHaveBeenCalledWith(expect.stringMatching(/external-tools\/#diff-and-merge-tools$/));
  });

  it("skips git tools without an open repository", async () => {
    const getGitTools = vi.fn(noTools);
    renderTools({ getExternalToolSettings: async () => ({ editor: null, terminal: null }), getGitTools }, "desktop", null);
    await screen.findByLabelText("Editor command");
    expect(getGitTools).not.toHaveBeenCalled();
    expect(screen.queryByText("Diff tool")).toBeNull();
  });

  it("only explains VSCode behaviour in VSCode", () => {
    const getExternalToolSettings = vi.fn(async () => ({ editor: null, terminal: null }));
    renderTools({ getExternalToolSettings }, "vscode");
    expect(screen.getByText("In VSCode, files, diffs, merges and terminals open in VSCode itself.")).toBeInTheDocument();
    expect(screen.queryByLabelText("Editor command")).toBeNull();
    expect(screen.queryByText("Diff tool")).toBeNull();
    expect(getExternalToolSettings).not.toHaveBeenCalled();
  });

  it("closes on Close", async () => {
    const onClose = renderTools({
      getExternalToolSettings: async () => ({ editor: null, terminal: null }),
      getGitTools: noTools,
    });
    fireEvent.click(await screen.findByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalled();
  });
});

describe("SshSection (#1264)", () => {
  function renderSsh(client: Partial<RepoClient>) {
    render(
      <PreferencesDialog
        onClose={vi.fn()}
        groups={[{ id: "external-tools", label: "External tools", content: <SshSection client={fakeRepoClient(client)} /> }]}
      />,
    );
  }

  it("shows the saved program, or the built-in transport as the placeholder", async () => {
    renderSsh({ getSshSettings: async () => ({ program: "/usr/bin/ssh" }) });
    expect(screen.getByRole("group", { name: "SSH" })).toBeInTheDocument();
    const field = await screen.findByLabelText("SSH program");
    await waitFor(() => expect(field).toHaveValue("/usr/bin/ssh"));
    expect(field).toHaveAttribute("placeholder", "Built-in");
  });

  it("saves the program trimmed on blur and a blank one as null", async () => {
    const setSshSettings = vi.fn(async () => {});
    renderSsh({ getSshSettings: async () => ({ program: null }), setSshSettings });
    const field = await screen.findByLabelText("SSH program");
    await waitFor(() => expect(field).toBeEnabled());

    fireEvent.change(field, { target: { value: "  plink  " } });
    fireEvent.blur(field);
    await waitFor(() => expect(setSshSettings).toHaveBeenLastCalledWith({ program: "plink" }));
    await waitFor(() => expect(field).toHaveValue("plink"));

    fireEvent.change(field, { target: { value: "   " } });
    fireEvent.keyDown(field, { key: "Enter" });
    await waitFor(() => expect(setSshSettings).toHaveBeenLastCalledWith({ program: null }));
    expect(setSshSettings).toHaveBeenCalledTimes(2);
  });

  it("doesn't save a program that didn't change", async () => {
    const setSshSettings = vi.fn(async () => {});
    renderSsh({ getSshSettings: async () => ({ program: "ssh" }), setSshSettings });
    const field = await screen.findByLabelText("SSH program");
    await waitFor(() => expect(field).toHaveValue("ssh"));
    fireEvent.change(field, { target: { value: " ssh " } });
    fireEvent.blur(field);
    await waitFor(() => expect(field).toHaveValue("ssh"));
    expect(setSshSettings).not.toHaveBeenCalled();
  });

  it("keeps a refused program in the field with the reason", async () => {
    renderSsh({
      getSshSettings: async () => ({ program: null }),
      setSshSettings: async () => {
        throw new Error("Couldn't find the SSH program 'sshh'.");
      },
    });
    const field = await screen.findByLabelText("SSH program");
    await waitFor(() => expect(field).toBeEnabled());
    fireEvent.change(field, { target: { value: "sshh" } });
    fireEvent.blur(field);
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't find the SSH program 'sshh'.");
    expect(field).toHaveValue("sshh");
  });

  it("explains the choice and links to the guide", async () => {
    const openExternalUrl = vi.fn(async () => {});
    renderSsh({ getSshSettings: async () => ({ program: null }), openExternalUrl });
    await screen.findByLabelText("SSH program");
    expect(
      screen.getByText(
        "Empty: Browsitory's built-in SSH, with your SSH agent. A program such as ssh or plink uses your own SSH setup: ~/.ssh/config, ProxyJump, hardware keys.",
      ),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "SSH program in the user guide" }));
    await waitFor(() =>
      expect(openExternalUrl).toHaveBeenCalledWith("https://rene-langer.github.io/browsitory/external-tools/#ssh-program"),
    );
  });
});

describe("Commit message preferences", () => {
  function renderCommitMessage(client: Partial<RepoClient>) {
    render(
      <CommitMessageSettingsProvider client={fakeRepoClient(client)}>
        <PreferencesDialog
          onClose={vi.fn()}
          groups={[{ id: "commit-message", label: "Commit message", content: <CommitMessageSection /> }]}
        />
      </CommitMessageSettingsProvider>,
    );
  }

  it("edits the commit message settings, clamping numbers on blur", async () => {
    const setCommitMessageSettings = vi.fn(async () => {});
    renderCommitMessage({
      getCommitMessageSettings: async () => ({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true }),
      setCommitMessageSettings,
    });
    const group = await screen.findByRole("group", { name: "Commit message" });
    const summary = within(group).getByRole("spinbutton", { name: "Summary length limit" });
    await waitFor(() => expect(summary).toHaveValue(50));
    // The backend's clamp range (#497).
    expect(summary).toHaveAttribute("min", String(COMMIT_MESSAGE_COLUMNS.min));
    expect(summary).toHaveAttribute("max", String(COMMIT_MESSAGE_COLUMNS.max));
    fireEvent.change(summary, { target: { value: "60" } });
    expect(setCommitMessageSettings).not.toHaveBeenCalled();
    fireEvent.blur(summary);
    await waitFor(() =>
      expect(setCommitMessageSettings).toHaveBeenLastCalledWith({ summaryLimit: 60, bodyRulers: [72], showRuler: true, spellCheck: true }),
    );
    fireEvent.click(within(group).getByRole("checkbox", { name: "Show ruler" }));
    await waitFor(() =>
      expect(setCommitMessageSettings).toHaveBeenLastCalledWith({ summaryLimit: 60, bodyRulers: [72], showRuler: false, spellCheck: true }),
    );
    const ruler = within(group).getByRole("textbox", { name: "Ruler columns" });
    fireEvent.change(ruler, { target: { value: "500" } });
    fireEvent.blur(ruler);
    await waitFor(() =>
      expect(setCommitMessageSettings).toHaveBeenLastCalledWith({ summaryLimit: 60, bodyRulers: [200], showRuler: false, spellCheck: true }),
    );
    expect(ruler).toHaveValue("200");
  });

  // #1349 (app-wide) and #1350 (this repository), per machine.
  it("switches Commit all when nothing is staged, and recording the origin of this repository's picks", async () => {
    render(
      <CommitMessageSettingsProvider
        client={fakeRepoClient({
          getCommitMessageSettings: async () => ({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true }),
        })}
      >
        <PreferencesDialog
          onClose={vi.fn()}
          groups={[{ id: "commit-message", label: "Commit message", content: <CommitMessageSection repoPath="/repo" /> }]}
        />
      </CommitMessageSettingsProvider>,
    );
    const group = await screen.findByRole("group", { name: "Commit message" });
    const commitAll = within(group).getByRole("checkbox", { name: "Commit all when nothing is staged" });
    const origin = within(group).getByRole("checkbox", { name: 'Add "(cherry picked from commit …)" in repo' });
    expect(commitAll).toBeChecked();
    expect(origin).not.toBeChecked();

    fireEvent.click(commitAll);
    fireEvent.click(origin);

    expect(commitAll).not.toBeChecked();
    expect(origin).toBeChecked();
    expect(readCommitAllWhenNothingStaged()).toBe(false);
    expect(readRecordOrigin("/repo")).toBe(true);
    expect(readRecordOrigin("/other")).toBe(false);
    localStorage.clear();
  });

  it("puts back the saved value for an empty or unchanged field", async () => {
    const setCommitMessageSettings = vi.fn(async () => {});
    renderCommitMessage({
      getCommitMessageSettings: async () => ({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true }),
      setCommitMessageSettings,
    });
    const summary = await screen.findByRole("spinbutton", { name: "Summary length limit" });
    await waitFor(() => expect(summary).toHaveValue(50));
    fireEvent.change(summary, { target: { value: "" } });
    fireEvent.blur(summary);
    expect(summary).toHaveValue(50);
    fireEvent.blur(summary);
    expect(setCommitMessageSettings).not.toHaveBeenCalled();
  });

  // #1259: several ruler columns in one field, and the spell check switch.
  it("saves a list of ruler columns, in order, and puts back the saved list for one it can't read", async () => {
    const setCommitMessageSettings = vi.fn(async () => {});
    renderCommitMessage({
      getCommitMessageSettings: async () => ({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true }),
      setCommitMessageSettings,
    });
    const group = await screen.findByRole("group", { name: "Commit message" });
    const ruler = within(group).getByRole("textbox", { name: "Ruler columns" });
    await waitFor(() => expect(ruler).toHaveValue("72"));
    fireEvent.change(ruler, { target: { value: "72, 50" } });
    fireEvent.keyDown(ruler, { key: "Enter" });
    await waitFor(() =>
      expect(setCommitMessageSettings).toHaveBeenLastCalledWith({
        summaryLimit: 50,
        bodyRulers: [50, 72],
        showRuler: true,
        spellCheck: true,
      }),
    );
    expect(ruler).toHaveValue("50, 72");
    fireEvent.change(ruler, { target: { value: "wide" } });
    fireEvent.blur(ruler);
    expect(ruler).toHaveValue("50, 72");
    fireEvent.change(ruler, { target: { value: "" } });
    fireEvent.blur(ruler);
    expect(ruler).toHaveValue("50, 72");
    expect(setCommitMessageSettings).toHaveBeenCalledTimes(1);
  });

  it("turns spell checking off and on", async () => {
    const setCommitMessageSettings = vi.fn(async () => {});
    renderCommitMessage({
      getCommitMessageSettings: async () => ({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true }),
      setCommitMessageSettings,
    });
    const group = await screen.findByRole("group", { name: "Commit message" });
    const spelling = within(group).getByRole("checkbox", { name: "Check spelling" });
    expect(spelling).toBeChecked();
    fireEvent.click(spelling);
    await waitFor(() =>
      expect(setCommitMessageSettings).toHaveBeenLastCalledWith({
        summaryLimit: 50,
        bodyRulers: [72],
        showRuler: true,
        spellCheck: false,
      }),
    );
    expect(spelling).not.toBeChecked();
  });

  it("shows a failed save", async () => {
    renderCommitMessage({
      getCommitMessageSettings: async () => ({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true }),
      setCommitMessageSettings: async () => {
        throw new Error("read-only config");
      },
    });
    fireEvent.click(await screen.findByRole("checkbox", { name: "Show ruler" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("read-only config");
  });
});

describe("DiffSection", () => {
  it("loads and saves the word wrap setting with the other diff settings", async () => {
    const setDiffSettings = vi.fn(async () => {});
    const client = fakeRepoClient({
      getDiffSettings: async () => ({ ignoreWhitespace: true, contextLines: 5, syntaxHighlight: true, wordWrap: "Off" as const, algorithm: "Default" as const, showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 }),
      setDiffSettings,
    });
    render(
      <DiffSettingsProvider client={client}>
        <PreferencesDialog
          onClose={vi.fn()}
          groups={[{ id: "diff", label: "Diff", content: <DiffSection /> }]}
        />
      </DiffSettingsProvider>,
    );
    const group = screen.getByRole("group", { name: "Diff" });
    const wrap = within(group).getByRole("combobox", { name: "Word wrap" });
    await waitFor(() => expect(wrap).toHaveValue("Off"));
    expect(within(wrap).getAllByRole("option").map((o) => o.textContent)).toEqual(["Auto", "On", "Off"]);
    fireEvent.change(wrap, { target: { value: "Auto" } });
    await waitFor(() =>
      expect(setDiffSettings).toHaveBeenCalledWith({
        ignoreWhitespace: true,
        contextLines: 5,
        syntaxHighlight: true,
        wordWrap: "Auto",
        algorithm: "Default",
        showWhitespace: false,
        expandUntracked: true,
        autoSplitWidth: 1000,
      }),
    );
  });

  it("loads and saves the diff algorithm (#469)", async () => {
    const setDiffSettings = vi.fn(async () => {});
    const client = fakeRepoClient({
      getDiffSettings: async () => ({ ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto" as const, algorithm: "Patience" as const, showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 }),
      setDiffSettings,
    });
    render(
      <DiffSettingsProvider client={client}>
        <PreferencesDialog
          onClose={vi.fn()}
          groups={[{ id: "diff", label: "Diff", content: <DiffSection /> }]}
        />
      </DiffSettingsProvider>,
    );
    const algorithm = within(screen.getByRole("group", { name: "Diff" })).getByRole("combobox", { name: "Diff algorithm" });
    await waitFor(() => expect(algorithm).toHaveValue("Patience"));
    expect(within(algorithm).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "Default (Myers)",
      "Patience",
      "Minimal",
    ]);
    fireEvent.change(algorithm, { target: { value: "Minimal" } });
    await waitFor(() =>
      expect(setDiffSettings).toHaveBeenCalledWith({
        ignoreWhitespace: false,
        contextLines: 3,
        syntaxHighlight: true,
        wordWrap: "Auto",
        algorithm: "Minimal",
        showWhitespace: false,
        expandUntracked: true,
        autoSplitWidth: 1000,
      }),
    );
  });
  it("loads and saves Expand untracked files (#623)", async () => {
    const setDiffSettings = vi.fn(async () => {});
    const client = fakeRepoClient({
      getDiffSettings: async () => ({ ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto" as const, algorithm: "Default" as const, showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 }),
      setDiffSettings,
    });
    render(
      <DiffSettingsProvider client={client}>
        <PreferencesDialog
          onClose={vi.fn()}
          groups={[{ id: "diff", label: "Diff", content: <DiffSection /> }]}
        />
      </DiffSettingsProvider>,
    );
    const expand = within(screen.getByRole("group", { name: "Diff" })).getByRole("checkbox", { name: "Expand untracked files" });
    await waitFor(() => expect(expand).toBeChecked());
    fireEvent.click(expand);
    await waitFor(() =>
      expect(setDiffSettings).toHaveBeenCalledWith({
        ignoreWhitespace: false,
        contextLines: 3,
        syntaxHighlight: true,
        wordWrap: "Auto",
        algorithm: "Default",
        showWhitespace: false,
        expandUntracked: false,
        autoSplitWidth: 1000,
      }),
    );
    expect(expand).not.toBeChecked();
  });

  it("loads and saves the width from which Auto shows the split view, clamped (#1256)", async () => {
    const setDiffSettings = vi.fn(async () => {});
    const client = fakeRepoClient({
      getDiffSettings: async () => ({ ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto" as const, algorithm: "Default" as const, showWhitespace: false, expandUntracked: true, autoSplitWidth: 1200 }),
      setDiffSettings,
    });
    render(
      <DiffSettingsProvider client={client}>
        <PreferencesDialog
          onClose={vi.fn()}
          groups={[{ id: "diff", label: "Diff", content: <DiffSection /> }]}
        />
      </DiffSettingsProvider>,
    );
    const group = screen.getByRole("group", { name: "Diff" });
    const width = within(group).getByRole("spinbutton", { name: "Auto split width (px)" });
    await waitFor(() => expect(width).toHaveValue(1200));
    expect(width).toHaveAttribute("min", "400");
    expect(width).toHaveAttribute("max", "4000");
    fireEvent.change(width, { target: { value: "1400" } });
    fireEvent.keyDown(width, { key: "Enter" });
    await waitFor(() => expect(setDiffSettings).toHaveBeenLastCalledWith(expect.objectContaining({ autoSplitWidth: 1400 })));
    fireEvent.change(width, { target: { value: "99999" } });
    fireEvent.blur(width);
    await waitFor(() => expect(setDiffSettings).toHaveBeenLastCalledWith(expect.objectContaining({ autoSplitWidth: 4000 })));
    expect(width).toHaveValue(4000);

    setDiffSettings.mockClear();
    fireEvent.change(width, { target: { value: "" } });
    fireEvent.blur(width);
    expect(width).toHaveValue(4000);
    expect(setDiffSettings).not.toHaveBeenCalled();
  });
});

// #729: the working tree's flat | tree choice, also on the file list's own toggle.
describe("DiffSection — changed files as a tree", () => {
  beforeEach(() => localStorage.clear());

  it("shows the per-machine file list layout, flat by default, and saves a change", () => {
    render(
      <PreferencesDialog onClose={vi.fn()} groups={[{ id: "diff", label: "Diff", content: <DiffSection /> }]} />,
    );
    const tree = within(screen.getByRole("group", { name: "Diff" })).getByRole("checkbox", {
      name: "Show changed files as a tree",
    });
    expect(tree).not.toBeChecked();
    fireEvent.click(tree);
    expect(tree).toBeChecked();
    expect(localStorage.getItem("working-tree-file-layout")).toBe("tree");
  });
});

// #793: the working tree's list | stacked choice, also on the file list's own toggle.
describe("DiffSection — stacked diffs", () => {
  beforeEach(() => localStorage.clear());

  it("shows the per-machine diff layout, one file at a time by default, and saves a change", () => {
    render(
      <PreferencesDialog onClose={vi.fn()} groups={[{ id: "diff", label: "Diff", content: <DiffSection /> }]} />,
    );
    const stacked = within(screen.getByRole("group", { name: "Diff" })).getByRole("checkbox", {
      name: "Show all diffs stacked",
    });
    expect(stacked).not.toBeChecked();
    fireEvent.click(stacked);
    expect(stacked).toBeChecked();
    expect(localStorage.getItem("working-tree-diff-layout")).toBe("stacked");
    fireEvent.click(stacked);
    expect(localStorage.getItem("working-tree-diff-layout")).toBe("list");
  });
});

describe("Fetch preferences", () => {
  afterEach(() => {
    localStorage.clear();
    __resetAutoFetchForTests();
  });

  function renderFetch(client: Partial<RepoClient>, repoPath: string | null = "/work/app") {
    render(
      <FetchSettingsProvider client={fakeRepoClient(client)}>
        <PreferencesDialog
          onClose={() => {}}
          groups={[{ id: "fetch", label: "Fetch", content: <FetchSection repoPath={repoPath} /> }]}
        />
      </FetchSettingsProvider>,
    );
  }

  it("is off by default and saves the app-wide interval", async () => {
    const setFetchSettings = vi.fn(async () => {});
    renderFetch({ getFetchSettings: async () => ({ autoFetchMinutes: 0 }), setFetchSettings });
    const group = await screen.findByRole("group", { name: "Fetch" });
    const app = within(group).getByRole("combobox", { name: "Fetch automatically" });
    expect(app).toHaveValue("0");
    expect(within(app).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Off",
      "Every 5 minutes",
      "Every 10 minutes",
      "Every 30 minutes",
      "Every hour",
    ]);

    fireEvent.change(app, { target: { value: "10" } });

    await waitFor(() => expect(setFetchSettings).toHaveBeenLastCalledWith({ autoFetchMinutes: 10 }));
    expect(within(group).getByRole("combobox", { name: "For this repository (app)" })).toHaveDisplayValue(
      "Use the app setting (every 10 minutes)",
    );
  });

  it("keeps an interval set in config.toml that the list doesn't offer", async () => {
    renderFetch({ getFetchSettings: async () => ({ autoFetchMinutes: 15 }), setFetchSettings: async () => {} });
    const app = await screen.findByRole("combobox", { name: "Fetch automatically" });
    await waitFor(() => expect(app).toHaveDisplayValue("Every 15 minutes"));
  });

  it("overrides the interval for the active repository only", async () => {
    const setFetchSettings = vi.fn(async () => {});
    renderFetch({ getFetchSettings: async () => ({ autoFetchMinutes: 10 }), setFetchSettings });
    const repo = await screen.findByRole("combobox", { name: "For this repository (app)" });
    expect(repo).toHaveValue("app");

    fireEvent.change(repo, { target: { value: "0" } });
    expect(repo).toHaveValue("0");
    expect(readAutoFetchOverride("/work/app")).toBe(0);
    expect(readAutoFetchOverride("/work/other")).toBeNull();

    fireEvent.change(repo, { target: { value: "60" } });
    expect(readAutoFetchOverride("/work/app")).toBe(60);
    fireEvent.change(repo, { target: { value: "app" } });
    expect(readAutoFetchOverride("/work/app")).toBeNull();
    expect(setFetchSettings).not.toHaveBeenCalled();
  });

  it("names the repository override For this repository (#1017)", async () => {
    renderFetch({ getFetchSettings: async () => ({ autoFetchMinutes: 0 }), setFetchSettings: async () => {} });
    expect(await screen.findByRole("combobox", { name: "For this repository (app)" })).toHaveValue("app");
  });

  it("offers no repository override without an open repository", async () => {
    renderFetch({ getFetchSettings: async () => ({ autoFetchMinutes: 0 }), setFetchSettings: async () => {} }, null);
    await screen.findByRole("combobox", { name: "Fetch automatically" });
    expect(screen.getAllByRole("combobox")).toHaveLength(1);
  });

  it("shows a failed save and goes back to the saved interval", async () => {
    renderFetch({
      getFetchSettings: async () => ({ autoFetchMinutes: 0 }),
      setFetchSettings: async () => {
        throw new Error("read-only config");
      },
    });
    const app = await screen.findByRole("combobox", { name: "Fetch automatically" });
    fireEvent.change(app, { target: { value: "5" } });
    expect(await screen.findByRole("alert")).toHaveTextContent("read-only config");
    expect(app).toHaveValue("0");
  });
});

describe("AppearanceSection (#615)", () => {
  const defaults = {
    codeFont: null,
    codeFontSize: null,
    uiSize: "Normal" as const,
    tabSize: 4,
    dateFormat: "Iso" as const,
    timeFormat: "System" as const,
  };
  const root = document.documentElement;

  afterEach(() => {
    root.removeAttribute("style");
    delete root.dataset.uiSize;
  });

  function renderAppearance(client: Partial<RepoClient>) {
    render(
      <AppearanceSettingsProvider client={fakeRepoClient(client)}>
        <PreferencesDialog
          onClose={() => {}}
          groups={[{ id: "appearance", label: "Appearance", content: <AppearanceSection /> }]}
        />
      </AppearanceSettingsProvider>,
    );
    return screen.getByRole("group", { name: "Appearance" });
  }

  it("keeps the built-in look by default", async () => {
    const group = renderAppearance({ getAppearanceSettings: async () => defaults });
    expect(within(group).getByRole("combobox", { name: "Code font" })).toHaveValue("");
    expect(within(group).getByRole("spinbutton", { name: "Code font size (px)" })).toHaveValue(null);
    expect(within(group).getByRole("combobox", { name: "Interface size" })).toHaveValue("Normal");
    expect(within(group).getByRole("spinbutton", { name: "Tab size" })).toHaveValue(4);
    await waitFor(() => expect(root.style.getPropertyValue("--tab-size")).toBe("4"));
    await waitFor(() => expect(root.style.getPropertyValue("--font-mono")).toBe(""));
    await waitFor(() => expect(root.style.getPropertyValue("--code-font-size")).toBe(""));
    await waitFor(() => expect(root.dataset.uiSize).toBeUndefined());
  });

  it("shows and applies the stored settings, clamped", async () => {
    const group = renderAppearance({
      getAppearanceSettings: async () => ({ codeFont: "Example Mono", codeFontSize: 99, uiSize: "Small" as const, tabSize: 2, dateFormat: "Iso" as const }),
    });
    const size = within(group).getByRole("spinbutton", { name: "Code font size (px)" });
    await waitFor(() => expect(size).toHaveValue(24));
    expect(within(group).getByRole("combobox", { name: "Code font" })).toHaveValue("Example Mono");
    await waitFor(() => expect(root.style.getPropertyValue("--font-mono")).toBe('"Example Mono", var(--font-mono-default)'));
    await waitFor(() => expect(root.style.getPropertyValue("--code-font-size")).toBe("24px"));
    await waitFor(() => expect(root.style.getPropertyValue("--tab-size")).toBe("2"));
    await waitFor(() => expect(root.dataset.uiSize).toBe("small"));
  });

  it("saves and applies the code font on blur, and clears it", async () => {
    const setAppearanceSettings = vi.fn(async () => {});
    const group = renderAppearance({ getAppearanceSettings: async () => defaults, setAppearanceSettings });
    const font = within(group).getByRole("combobox", { name: "Code font" });
    fireEvent.change(font, { target: { value: " Example Mono, monospace " } });
    expect(setAppearanceSettings).not.toHaveBeenCalled();
    fireEvent.blur(font);
    await waitFor(() =>
      expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, codeFont: "Example Mono, monospace" }),
    );
    await waitFor(() => expect(root.style.getPropertyValue("--font-mono")).toBe('"Example Mono", monospace, var(--font-mono-default)'));

    fireEvent.change(font, { target: { value: "" } });
    fireEvent.keyDown(font, { key: "Enter" });
    await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith(defaults));
    await waitFor(() => expect(root.style.getPropertyValue("--font-mono")).toBe(""));
  });

  it("saves and applies the code font size, clamped, and an empty one as the default", async () => {
    const setAppearanceSettings = vi.fn(async () => {});
    const group = renderAppearance({ getAppearanceSettings: async () => defaults, setAppearanceSettings });
    const size = within(group).getByRole("spinbutton", { name: "Code font size (px)" });
    fireEvent.change(size, { target: { value: "16" } });
    fireEvent.blur(size);
    await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, codeFontSize: 16 }));
    await waitFor(() => expect(root.style.getPropertyValue("--code-font-size")).toBe("16px"));

    fireEvent.change(size, { target: { value: "3" } });
    fireEvent.blur(size);
    await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, codeFontSize: 10 }));
    expect(size).toHaveValue(10);

    fireEvent.change(size, { target: { value: "" } });
    fireEvent.blur(size);
    await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith(defaults));
    await waitFor(() => expect(root.style.getPropertyValue("--code-font-size")).toBe(""));
  });

  it("saves and applies the interface size", async () => {
    const setAppearanceSettings = vi.fn(async () => {});
    const group = renderAppearance({ getAppearanceSettings: async () => defaults, setAppearanceSettings });
    const uiSize = within(group).getByRole("combobox", { name: "Interface size" });
    expect(within(uiSize).getAllByRole("option").map((o) => o.textContent)).toEqual(["Small", "Normal", "Large"]);
    fireEvent.change(uiSize, { target: { value: "Large" } });
    await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, uiSize: "Large" }));
    await waitFor(() => expect(root.dataset.uiSize).toBe("large"));
    fireEvent.change(uiSize, { target: { value: "Normal" } });
    await waitFor(() => expect(root.dataset.uiSize).toBeUndefined());
  });

  // #1459: the desktop window's zoom, next to the interface size; absent where the host zooms
  // (VSCode).
  it("offers the window zoom from 50 % to 300 % where the host passes it", async () => {
    const onChange = vi.fn();
    render(
      <AppearanceSettingsProvider client={fakeRepoClient({ getAppearanceSettings: async () => defaults })}>
        <PreferencesDialog
          onClose={() => {}}
          groups={[{ id: "appearance", label: "Appearance", content: <AppearanceSection zoom={{ level: 125, onChange }} /> }]}
        />
      </AppearanceSettingsProvider>,
    );
    const group = screen.getByRole("group", { name: "Appearance" });
    const zoom = within(group).getByRole("combobox", { name: "Zoom" });
    expect(zoom).toHaveValue("125");
    expect(within(zoom).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "50%", "67%", "75%", "80%", "90%", "100%", "110%", "125%", "150%", "175%", "200%", "250%", "300%",
    ]);
    fireEvent.change(zoom, { target: { value: "200" } });
    expect(onChange).toHaveBeenCalledWith(200);
  });

  it("has no zoom where the host doesn't pass it", () => {
    const group = renderAppearance({ getAppearanceSettings: async () => defaults });
    expect(within(group).queryByRole("combobox", { name: "Zoom" })).toBeNull();
  });

  // #675: ISO by default; System uses the operating system's (or webview's) locale.
  it("saves the date format, with an example of each", async () => {
    const setAppearanceSettings = vi.fn(async () => {});
    const group = renderAppearance({ getAppearanceSettings: async () => defaults, setAppearanceSettings });
    const select = within(group).getByRole("combobox", { name: "Date format" });
    expect(select).toHaveValue("Iso");
    const example = new Intl.DateTimeFormat(undefined, { dateStyle: "short", timeStyle: "short" }).format(
      new Date(2026, 10, 11, 14, 5),
    );
    expect(within(select).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "ISO (2026-11-11 14:05)",
      `System (${example})`,
    ]);
    fireEvent.change(select, { target: { value: "System" } });
    await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, dateFormat: "System" }));
  });

  // #1255: the system's clock by default (24 hours with ISO dates), or 12 or 24 hours.
  it("saves the time format, with an example of each", async () => {
    const setAppearanceSettings = vi.fn(async () => {});
    const group = renderAppearance({ getAppearanceSettings: async () => defaults, setAppearanceSettings });
    const select = within(group).getByRole("combobox", { name: "Time" });
    expect(select).toHaveValue("System");
    expect(within(select).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "System (2026-11-11 14:05)",
      "12-hour (2026-11-11 2:05 PM)",
      "24-hour (2026-11-11 14:05)",
    ]);
    fireEvent.change(select, { target: { value: "H12" } });
    await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, timeFormat: "H12" }));
    expect(select).toHaveValue("H12");
  });

  it("saves and applies the tab size, clamped, and ignores an empty one", async () => {
    const setAppearanceSettings = vi.fn(async () => {});
    const group = renderAppearance({ getAppearanceSettings: async () => defaults, setAppearanceSettings });
    const tab = within(group).getByRole("spinbutton", { name: "Tab size" });
    fireEvent.change(tab, { target: { value: "40" } });
    fireEvent.keyDown(tab, { key: "Enter" });
    await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, tabSize: 16 }));
    await waitFor(() => expect(root.style.getPropertyValue("--tab-size")).toBe("16"));

    setAppearanceSettings.mockClear();
    fireEvent.change(tab, { target: { value: "" } });
    fireEvent.blur(tab);
    expect(tab).toHaveValue(16);
    expect(setAppearanceSettings).not.toHaveBeenCalled();
  });

  it("shows a failed save and goes back to the saved look", async () => {
    const group = renderAppearance({
      getAppearanceSettings: async () => defaults,
      setAppearanceSettings: async () => {
        throw new Error("read-only config");
      },
    });
    fireEvent.change(within(group).getByRole("combobox", { name: "Interface size" }), { target: { value: "Small" } });
    expect(await screen.findByRole("alert")).toHaveTextContent("read-only config");
    expect(within(group).getByRole("combobox", { name: "Interface size" })).toHaveValue("Normal");
    await waitFor(() => expect(root.dataset.uiSize).toBeUndefined());
  });

  describe("code font suggestions (#858)", () => {
    const installed = [
      { name: "Arial", monospace: false },
      { name: "Courier New", monospace: true },
      { name: "Fira Sans", monospace: false },
      { name: "Fira Code", monospace: true },
    ];
    const suggestions = () => within(screen.getByRole("listbox", { name: "Installed fonts" })).getAllByRole("option");
    const optionNames = () => suggestions().map((option) => option.dataset.family);

    it("loads the installed fonts when the field is focused, once", async () => {
      const listFontFamilies = vi.fn(async () => installed);
      const group = renderAppearance({ getAppearanceSettings: async () => defaults, listFontFamilies });
      const font = within(group).getByRole("combobox", { name: "Code font" });
      expect(listFontFamilies).not.toHaveBeenCalled();

      fireEvent.focus(font);
      fireEvent.blur(font);
      fireEvent.focus(font);

      await waitFor(() => expect(listFontFamilies).toHaveBeenCalledTimes(1));
    });

    it("suggests the fonts containing what's typed, ignoring case, monospace ones first and marked", async () => {
      const group = renderAppearance({ getAppearanceSettings: async () => defaults, listFontFamilies: async () => installed });
      const font = within(group).getByRole("combobox", { name: "Code font" });
      expect(font).toHaveAttribute("aria-autocomplete", "list");
      expect(font).toHaveAttribute("aria-expanded", "false");
      fireEvent.focus(font);

      fireEvent.change(font, { target: { value: "IR" } });

      const list = await screen.findByRole("listbox", { name: "Installed fonts" });
      expect(font).toHaveAttribute("aria-expanded", "true");
      expect(font).toHaveAttribute("aria-controls", list.id);
      expect(optionNames()).toEqual(["Fira Code", "Fira Sans"]);
      const [code, sans] = suggestions();
      expect(code).toHaveAccessibleName("Fira Code, monospace");
      expect(sans).toHaveAccessibleName("Fira Sans");
      // Each suggestion is shown in its own font, as a preview.
      expect(code.querySelector("[data-preview]")).toHaveStyle({ fontFamily: '"Fira Code"' });
    });

    it("shows no list when nothing matches", async () => {
      const listFontFamilies = vi.fn(async () => installed);
      const group = renderAppearance({ getAppearanceSettings: async () => defaults, listFontFamilies });
      const font = within(group).getByRole("combobox", { name: "Code font" });
      fireEvent.focus(font);
      await waitFor(() => expect(listFontFamilies).toHaveBeenCalled());

      fireEvent.change(font, { target: { value: "Nothing like it" } });

      expect(screen.queryByRole("listbox")).toBeNull();
      expect(font).toHaveAttribute("aria-expanded", "false");
    });

    it("picks a suggestion with the arrow keys and Enter, and saves it", async () => {
      const setAppearanceSettings = vi.fn(async () => {});
      const group = renderAppearance({
        getAppearanceSettings: async () => defaults,
        setAppearanceSettings,
        listFontFamilies: async () => installed,
      });
      const font = within(group).getByRole("combobox", { name: "Code font" });
      fireEvent.focus(font);
      fireEvent.change(font, { target: { value: "a" } });
      await screen.findByRole("listbox", { name: "Installed fonts" });
      expect(optionNames()).toEqual(["Fira Code", "Arial", "Fira Sans"]);
      expect(font).not.toHaveAttribute("aria-activedescendant");

      fireEvent.keyDown(font, { key: "ArrowDown" });
      fireEvent.keyDown(font, { key: "ArrowDown" });
      fireEvent.keyDown(font, { key: "ArrowDown" });
      fireEvent.keyDown(font, { key: "ArrowUp" });

      const arial = suggestions()[1];
      expect(font).toHaveAttribute("aria-activedescendant", arial.id);
      expect(arial).toHaveAttribute("aria-selected", "true");

      fireEvent.keyDown(font, { key: "Enter" });

      expect(font).toHaveValue("Arial");
      expect(screen.queryByRole("listbox")).toBeNull();
      await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, codeFont: "Arial" }));
    });

    it("picks a suggestion with a click, and saves it", async () => {
      const setAppearanceSettings = vi.fn(async () => {});
      const group = renderAppearance({
        getAppearanceSettings: async () => defaults,
        setAppearanceSettings,
        listFontFamilies: async () => installed,
      });
      const font = within(group).getByRole("combobox", { name: "Code font" });
      fireEvent.focus(font);
      fireEvent.change(font, { target: { value: "cour" } });

      fireEvent.click(await screen.findByRole("option", { name: "Courier New, monospace" }));

      expect(font).toHaveValue("Courier New");
      await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, codeFont: "Courier New" }));
    });

    it("suggests for the last family of a list and replaces only that one", async () => {
      const setAppearanceSettings = vi.fn(async () => {});
      const group = renderAppearance({
        getAppearanceSettings: async () => defaults,
        setAppearanceSettings,
        listFontFamilies: async () => installed,
      });
      const font = within(group).getByRole("combobox", { name: "Code font" });
      fireEvent.focus(font);
      fireEvent.change(font, { target: { value: "Example Mono, cou" } });

      await screen.findByRole("listbox", { name: "Installed fonts" });
      expect(optionNames()).toEqual(["Courier New"]);
      fireEvent.keyDown(font, { key: "ArrowDown" });
      fireEvent.keyDown(font, { key: "Enter" });

      expect(font).toHaveValue("Example Mono, Courier New");
      await waitFor(() =>
        expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, codeFont: "Example Mono, Courier New" }),
      );
    });

    it("closes the suggestions on Escape and keeps the typed text unsaved", async () => {
      const setAppearanceSettings = vi.fn(async () => {});
      const onClose = vi.fn();
      render(
        <AppearanceSettingsProvider
          client={fakeRepoClient({ getAppearanceSettings: async () => defaults, setAppearanceSettings, listFontFamilies: async () => installed })}
        >
          <PreferencesDialog onClose={onClose} groups={[{ id: "appearance", label: "Appearance", content: <AppearanceSection /> }]} />
        </AppearanceSettingsProvider>,
      );
      const font = screen.getByRole("combobox", { name: "Code font" });
      fireEvent.focus(font);
      fireEvent.change(font, { target: { value: "fira" } });
      await screen.findByRole("listbox", { name: "Installed fonts" });

      fireEvent.keyDown(font, { key: "Escape" });

      expect(screen.queryByRole("listbox")).toBeNull();
      expect(font).toHaveValue("fira");
      expect(onClose).not.toHaveBeenCalled();
      expect(setAppearanceSettings).not.toHaveBeenCalled();
    });

    it("keeps typed text free: Enter without a picked suggestion saves it as typed", async () => {
      const setAppearanceSettings = vi.fn(async () => {});
      const group = renderAppearance({
        getAppearanceSettings: async () => defaults,
        setAppearanceSettings,
        listFontFamilies: async () => installed,
      });
      const font = within(group).getByRole("combobox", { name: "Code font" });
      fireEvent.focus(font);
      fireEvent.change(font, { target: { value: "Fira" } });
      await screen.findByRole("listbox", { name: "Installed fonts" });

      fireEvent.keyDown(font, { key: "Enter" });

      expect(font).toHaveValue("Fira");
      await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, codeFont: "Fira" }));
    });

    it("still takes typed text when the fonts can't be listed", async () => {
      const setAppearanceSettings = vi.fn(async () => {});
      const listFontFamilies = vi.fn(async () => {
        throw new Error("no fonts");
      });
      const group = renderAppearance({ getAppearanceSettings: async () => defaults, setAppearanceSettings, listFontFamilies });
      const font = within(group).getByRole("combobox", { name: "Code font" });
      fireEvent.focus(font);
      await waitFor(() => expect(listFontFamilies).toHaveBeenCalled());

      fireEvent.change(font, { target: { value: "Example Mono" } });
      fireEvent.blur(font);

      expect(screen.queryByRole("listbox")).toBeNull();
      await waitFor(() => expect(setAppearanceSettings).toHaveBeenLastCalledWith({ ...defaults, codeFont: "Example Mono" }));
    });
  });

  it("offers no theme when the host has no theme setting (VSCode)", () => {
    const group = renderAppearance({ getAppearanceSettings: async () => defaults });
    expect(within(group).queryByRole("combobox", { name: "Theme" })).toBeNull();
  });

  it("offers System, Light and Dark as the theme and reports a change (#691)", () => {
    const onChange = vi.fn();
    render(
      <AppearanceSettingsProvider client={fakeRepoClient({ getAppearanceSettings: async () => defaults })}>
        <PreferencesDialog
          onClose={() => {}}
          groups={[{ id: "appearance", label: "Appearance", content: <AppearanceSection theme={{ preference: "system", onChange }} /> }]}
        />
      </AppearanceSettingsProvider>,
    );
    const theme = within(screen.getByRole("group", { name: "Appearance" })).getByRole("combobox", { name: "Theme" });
    expect(theme).toHaveValue("system");
    expect(within(theme).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "System",
      "Light",
      "Dark",
    ]);

    fireEvent.change(theme, { target: { value: "dark" } });

    expect(onChange).toHaveBeenCalledWith("dark");
  });

  it("puts each setting's help under its own field (#1017)", () => {
    render(
      <AppearanceSettingsProvider client={fakeRepoClient({ getAppearanceSettings: async () => defaults })}>
        <PreferencesDialog
          onClose={() => {}}
          groups={[{ id: "appearance", label: "Appearance", content: <AppearanceSection theme={{ preference: "system", onChange: vi.fn() }} /> }]}
        />
      </AppearanceSettingsProvider>,
    );
    const group = screen.getByRole("group", { name: "Appearance" });
    expect(within(group).getByRole("combobox", { name: "Theme" })).toHaveAccessibleDescription(
      /follows your operating system's light or dark setting/,
    );
    expect(within(group).getByRole("combobox", { name: "Code font" })).toHaveAccessibleDescription(/installed fonts/);
    expect(within(group).getByRole("spinbutton", { name: "Code font size (px)" })).toHaveAccessibleDescription(
      /empty for the default/,
    );
    expect(within(group).getByRole("combobox", { name: "Date format" })).toHaveAccessibleDescription(
      /operating system's date and time format/,
    );
    expect(within(group).getByRole("spinbutton", { name: "Tab size" })).toHaveAccessibleDescription(/columns/);
  });
});

describe("Updates preferences (#630)", () => {
  function renderUpdates(
    client: Partial<RepoClient>,
    onCheckNow: () => Promise<UpdateCheckOutcome> = async () => ({ kind: "none" }),
  ) {
    render(
      <UpdateSettingsProvider client={fakeRepoClient(client)}>
        <PreferencesDialog
          onClose={() => {}}
          groups={[{ id: "updates", label: "Updates", content: <UpdatesSection onCheckNow={onCheckNow} /> }]}
        />
      </UpdateSettingsProvider>,
    );
    return screen.getByRole("group", { name: "Updates" });
  }

  it("shows the saved setting and saves a change", async () => {
    const setUpdateSettings = vi.fn(async () => {});
    const group = renderUpdates({ getUpdateSettings: async () => ({ checkAutomatically: false }), setUpdateSettings });
    const box = within(group).getByRole("checkbox", { name: "Check for updates automatically" });
    await waitFor(() => expect(box).not.toBeChecked());

    fireEvent.click(box);
    expect(box).toBeChecked();
    await waitFor(() => expect(setUpdateSettings).toHaveBeenLastCalledWith({ checkAutomatically: true }));

    fireEvent.click(box);
    await waitFor(() => expect(setUpdateSettings).toHaveBeenLastCalledWith({ checkAutomatically: false }));
  });

  it("is on by default", async () => {
    renderUpdates({ getUpdateSettings: async () => ({ checkAutomatically: true }) });
    expect(await screen.findByRole("checkbox", { name: "Check for updates automatically" })).toBeChecked();
  });

  it("shows a failed save and goes back to the saved setting", async () => {
    renderUpdates({
      getUpdateSettings: async () => ({ checkAutomatically: true }),
      setUpdateSettings: async () => {
        throw new Error("read-only config");
      },
    });
    const box = screen.getByRole("checkbox", { name: "Check for updates automatically" });
    fireEvent.click(box);
    expect(await screen.findByRole("alert")).toHaveTextContent("read-only config");
    expect(box).toBeChecked();
  });

  it("checks for updates on demand and shows what it found", async () => {
    let answer: (outcome: UpdateCheckOutcome) => void = () => {};
    const onCheckNow = vi.fn(() => new Promise<UpdateCheckOutcome>((resolve) => (answer = resolve)));
    const group = renderUpdates({ getUpdateSettings: async () => ({ checkAutomatically: false }) }, onCheckNow);
    const button = screen.getByRole("button", { name: "Check for updates" });

    fireEvent.click(button);
    expect(onCheckNow).toHaveBeenCalledTimes(1);
    expect(button).toBeDisabled();
    expect(within(group).getByRole("status")).toHaveTextContent("Checking for updates…");

    answer({ kind: "none" });
    await waitFor(() => expect(within(group).getByRole("status")).toHaveTextContent("Browsitory is up to date."));
    expect(button).toBeEnabled();

    fireEvent.click(button);
    answer({ kind: "ready", version: "1.2.3" });
    await waitFor(() => expect(within(group).getByRole("status")).toHaveTextContent("Update v1.2.3 is ready."));
    // #1284: the update notice is with the notifications, not a banner at the top.
    expect(within(group).getByRole("status")).toHaveTextContent(
      "Update v1.2.3 is ready. To install it, use Restart to update in the update notice with the notifications.",
    );

    fireEvent.click(button);
    answer({ kind: "unsupported", version: "1.2.0", message: "Browsitory v1.2.0 needs macOS 13.0 or newer." });
    // #1513: no error; the update notice with the notifications says the same.
    await waitFor(() => expect(within(group).getByRole("status")).toHaveTextContent("Browsitory v1.2.0 needs macOS 13.0 or newer."));
    expect(screen.queryByRole("alert")).toBeNull();

    fireEvent.click(button);
    answer({ kind: "failed", message: "no endpoint answered" });
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't check for updates: no endpoint answered");
  });
});

describe("Preference groups (#784)", () => {
  afterEach(() => localStorage.clear());

  const field = (label: string) => (
    <label>
      {label}
      <input type="text" />
    </label>
  );
  const groups: PreferencesGroup[] = [
    {
      id: "appearance",
      label: "Appearance",
      content: <PreferencesSection title="Appearance">{[field("Code font"), field("Tab size")]}</PreferencesSection>,
    },
    {
      id: "diff",
      label: "Diff",
      content: <PreferencesSection title="Diff">{[field("Word wrap"), field("Diff algorithm")]}</PreferencesSection>,
    },
    {
      id: "commit-message",
      label: "Commit message",
      content: <PreferencesSection title="Commit message">{field("Summary length limit")}</PreferencesSection>,
    },
    {
      id: "fetch",
      label: "Fetch",
      content: <PreferencesSection title="Fetch">{field("Fetch automatically")}</PreferencesSection>,
    },
  ];

  function renderGroups(props: { initialGroup?: PreferencesGroupId; onClose?: () => void } = {}) {
    return render(<PreferencesDialog onClose={props.onClose ?? (() => {})} groups={groups} initialGroup={props.initialGroup} />);
  }
  const tab = (name: string) => screen.getByRole("tab", { name });

  it("lists the groups as tabs and shows only the first group's settings", () => {
    renderGroups();
    const list = screen.getByRole("tablist", { name: "Preference groups" });
    expect(list).toHaveAttribute("aria-orientation", "vertical");
    expect(within(list).getAllByRole("tab").map((t) => t.textContent)).toEqual([
      "Appearance",
      "Diff",
      "Commit message",
      "Fetch",
    ]);
    expect(tab("Appearance")).toHaveAttribute("aria-selected", "true");
    expect(tab("Diff")).toHaveAttribute("aria-selected", "false");
    const panel = screen.getByRole("tabpanel", { name: "Appearance" });
    expect(tab("Appearance")).toHaveAttribute("aria-controls", panel.id);
    expect(within(panel).getByRole("group", { name: "Appearance" })).toBeInTheDocument();
    expect(screen.getAllByRole("tabpanel")).toHaveLength(1);
    expect(screen.queryByRole("group", { name: "Diff" })).toBeNull();
  });

  it("shows another group when its tab is clicked", () => {
    renderGroups();
    fireEvent.click(tab("Diff"));
    expect(tab("Diff")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tabpanel", { name: "Diff" })).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Word wrap" })).toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "Appearance" })).toBeNull();
  });

  it("keeps a group's unsaved edits while another group is shown", () => {
    renderGroups();
    fireEvent.change(screen.getByRole("textbox", { name: "Code font" }), { target: { value: "Fira Code" } });
    fireEvent.click(tab("Diff"));
    fireEvent.click(tab("Appearance"));
    expect(screen.getByRole("textbox", { name: "Code font" })).toHaveValue("Fira Code");
  });

  it("moves between groups with the arrow keys, Home and End, wrapping around", () => {
    renderGroups();
    tab("Appearance").focus();
    fireEvent.keyDown(tab("Appearance"), { key: "ArrowDown" });
    expect(tab("Diff")).toHaveFocus();
    expect(tab("Diff")).toHaveAttribute("aria-selected", "true");
    expect(tab("Diff")).toHaveAttribute("tabindex", "0");
    expect(tab("Appearance")).toHaveAttribute("tabindex", "-1");
    fireEvent.keyDown(tab("Diff"), { key: "ArrowRight" });
    expect(tab("Commit message")).toHaveFocus();
    fireEvent.keyDown(tab("Commit message"), { key: "ArrowUp" });
    expect(tab("Diff")).toHaveFocus();
    fireEvent.keyDown(tab("Diff"), { key: "ArrowLeft" });
    expect(tab("Appearance")).toHaveFocus();
    fireEvent.keyDown(tab("Appearance"), { key: "ArrowUp" });
    expect(tab("Fetch")).toHaveFocus();
    expect(screen.getByRole("tabpanel", { name: "Fetch" })).toBeInTheDocument();
    fireEvent.keyDown(tab("Fetch"), { key: "ArrowDown" });
    expect(tab("Appearance")).toHaveFocus();
    fireEvent.keyDown(tab("Appearance"), { key: "End" });
    expect(tab("Fetch")).toHaveFocus();
    fireEvent.keyDown(tab("Fetch"), { key: "Home" });
    expect(tab("Appearance")).toHaveFocus();
  });

  it("starts with the focus in the filter field", () => {
    renderGroups();
    expect(screen.getByRole("searchbox", { name: "Filter settings" })).toHaveFocus();
  });

  it("reopens on the last group shown on this machine", () => {
    const view = renderGroups();
    fireEvent.click(tab("Commit message"));
    expect(localStorage.getItem("preferences-group")).toBe("commit-message");
    view.unmount();

    renderGroups();
    expect(tab("Commit message")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tabpanel", { name: "Commit message" })).toBeInTheDocument();
  });

  it("opens on the first group when the remembered one isn't offered", () => {
    localStorage.setItem("preferences-group", "updates");
    renderGroups();
    expect(tab("Appearance")).toHaveAttribute("aria-selected", "true");
  });

  it("opens on the group it is asked for", () => {
    localStorage.setItem("preferences-group", "fetch");
    renderGroups({ initialGroup: "diff" });
    expect(tab("Diff")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tabpanel", { name: "Diff" })).toBeInTheDocument();
  });

  it("filters the groups by setting label and says how many match", () => {
    renderGroups();
    const filter = screen.getByRole("searchbox", { name: "Filter settings" });
    expect(screen.getByRole("status").textContent).toBe("");

    fireEvent.change(filter, { target: { value: "WRAP" } });
    expect(screen.getAllByRole("tab").map((t) => t.textContent)).toEqual(["Diff"]);
    expect(tab("Diff")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tabpanel", { name: "Diff" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("1 group matches");

    fireEvent.change(filter, { target: { value: "f" } });
    // "Code font" and "Diff algorithm", "Fetch automatically"; the shown group stays shown.
    expect(screen.getAllByRole("tab").map((t) => t.textContent)).toEqual(["Appearance", "Diff", "Fetch"]);
    expect(tab("Diff")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("status")).toHaveTextContent("3 groups match");

    fireEvent.change(filter, { target: { value: "commit" } });
    // A group's own name matches too.
    expect(screen.getAllByRole("tab").map((t) => t.textContent)).toEqual(["Commit message"]);

    fireEvent.change(filter, { target: { value: "" } });
    expect(screen.getAllByRole("tab")).toHaveLength(4);
    expect(tab("Commit message")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("status").textContent).toBe("");
  });

  it("says so when no setting matches the filter", () => {
    renderGroups();
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter settings" }), { target: { value: "zzz" } });
    expect(screen.queryAllByRole("tab")).toHaveLength(0);
    expect(screen.queryByRole("tabpanel")).toBeNull();
    expect(screen.getByRole("status")).toHaveTextContent("No settings match “zzz”");
    expect(screen.getByText("No settings match “zzz”")).toBeVisible();
  });

  it("highlights the settings that match the filter (#1017)", () => {
    renderGroups();
    const filter = screen.getByRole("searchbox", { name: "Filter settings" });
    fireEvent.change(filter, { target: { value: "wrap" } });
    expect(screen.getByText("Word wrap")).toHaveAttribute("data-filter-match", "true");
    expect(screen.getByText("Diff algorithm")).not.toHaveAttribute("data-filter-match");

    fireEvent.change(filter, { target: { value: "algo" } });
    expect(screen.getByText("Word wrap")).not.toHaveAttribute("data-filter-match");
    expect(screen.getByText("Diff algorithm")).toHaveAttribute("data-filter-match", "true");

    fireEvent.change(filter, { target: { value: "" } });
    expect(screen.getByText("Diff algorithm")).not.toHaveAttribute("data-filter-match");
  });

  it("Escape in the filter clears it before it closes the dialog", () => {
    const onClose = vi.fn();
    renderGroups({ onClose });
    const filter = screen.getByRole("searchbox", { name: "Filter settings" });
    fireEvent.change(filter, { target: { value: "wrap" } });
    fireEvent.keyDown(filter, { key: "Escape" });
    expect(filter).toHaveValue("");
    expect(screen.getAllByRole("tab")).toHaveLength(4);
    expect(onClose).not.toHaveBeenCalled();
  });
});

// #1255, #1254: the graph's order, its date column and its stashes, kept on this computer.
describe("GraphSection", () => {
  afterEach(() => localStorage.clear());

  function renderGraph() {
    render(
      <PreferencesDialog onClose={() => {}} groups={[{ id: "graph", label: "Graph", content: <GraphSection /> }]} />,
    );
    return screen.getByRole("group", { name: "Graph" });
  }

  it("orders the graph as it always did by default, or by commit or author date", () => {
    const group = renderGraph();
    const order = within(group).getByRole("combobox", { name: "Commit order" });
    expect(order).toHaveValue("Default");
    expect(within(order).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "Default",
      "Commit date",
      "Author date",
    ]);

    fireEvent.change(order, { target: { value: "AuthorDate" } });

    expect(readGraphOrder()).toBe("AuthorDate");
    expect(order).toHaveValue("AuthorDate");
  });

  it("shows the commit date in the date column by default, or the author date", () => {
    const group = renderGraph();
    const column = within(group).getByRole("combobox", { name: "Date column" });
    expect(column).toHaveValue("Commit");
    expect(within(column).getAllByRole("option").map((o) => o.textContent)).toEqual(["Commit date", "Author date"]);

    fireEvent.change(column, { target: { value: "Author" } });

    expect(readGraphDateColumn()).toBe("Author");
  });

  it("draws the stashes by default, and hides them when unticked", () => {
    const group = renderGraph();
    const stashes = within(group).getByRole("checkbox", { name: "Show stashes in the graph" });
    expect(stashes).toBeChecked();

    fireEvent.click(stashes);

    expect(readShowGraphStashes()).toBe(false);
    expect(stashes).not.toBeChecked();
  });
});

// #1263: the main view's columns and where the commit box sits, kept on this computer.
describe("LayoutSection", () => {
  afterEach(() => localStorage.clear());

  function renderLayout() {
    render(
      <PreferencesDialog onClose={() => {}} groups={[{ id: "appearance", label: "Appearance", content: <LayoutSection /> }]} />,
    );
    return screen.getByRole("group", { name: "Layout" });
  }

  it("shows the commit details beside the graph by default, or below it", () => {
    const group = renderLayout();
    const details = within(group).getByRole("combobox", { name: "Commit details" });
    expect(details).toHaveValue("beside");
    expect(within(details).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "Beside the graph",
      "Below the graph",
    ]);
    fireEvent.change(details, { target: { value: "below" } });
    expect(readDetailsPosition()).toBe("below");
    expect(details).toHaveValue("below");
  });

  it("puts the commit box below the working-tree changes by default, or above them", () => {
    const group = renderLayout();
    const box = within(group).getByRole("combobox", { name: "Commit box" });
    expect(box).toHaveValue("bottom");
    expect(within(box).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "Below the changes",
      "Above the changes",
    ]);
    fireEvent.change(box, { target: { value: "top" } });
    expect(readCommitBoxPosition()).toBe("top");
    expect(box).toHaveValue("top");
  });
});
