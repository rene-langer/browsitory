import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { MergeOptions, MergePreview } from "../ipc/RepoClient";
import { MergeDialog } from "./MergeDialog";

function renderDialog(loaded: MergeOptions, overrides: Partial<Parameters<typeof MergeDialog>[0]> = {}) {
  const onMerge = vi.fn();
  const onCancel = vi.fn();
  render(
    <MergeDialog
      branchName="feature"
      currentBranchName="main"
      loadOptions={async () => loaded}
      onMerge={onMerge}
      onCancel={onCancel}
      {...overrides}
    />,
  );
  return { onMerge, onCancel };
}

describe("MergeDialog", () => {
  it("preselects the loaded options and enables Merge once loaded", async () => {
    let resolve: (options: MergeOptions) => void = () => {};
    renderDialog({ fastForward: "Allow", squash: false }, {
      loadOptions: () => new Promise((r) => { resolve = r; }),
    });
    expect(screen.getByRole("button", { name: "Merge" })).toBeDisabled();

    resolve({ fastForward: "Only", squash: false });

    await vi.waitFor(() => expect(screen.getByRole("radio", { name: "Fast-forward only" })).toBeChecked());
    expect(screen.getByRole("button", { name: "Merge" })).toBeEnabled();
  });

  it("merges with the chosen options", async () => {
    const { onMerge } = renderDialog({ fastForward: "Allow", squash: false });
    await screen.findByRole("button", { name: "Merge" }, {});
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Merge" })).toBeEnabled());

    fireEvent.click(screen.getByRole("radio", { name: "Always create a merge commit" }));
    fireEvent.click(screen.getByRole("button", { name: "Merge" }));

    expect(onMerge).toHaveBeenCalledWith({ fastForward: "Never", squash: false });
  });

  it("squash disables the fast-forward choices", async () => {
    const { onMerge } = renderDialog({ fastForward: "Only", squash: false });
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Merge" })).toBeEnabled());

    fireEvent.click(screen.getByRole("checkbox", { name: /Squash/ }));

    for (const name of ["Fast-forward if possible", "Always create a merge commit", "Fast-forward only"]) {
      expect(screen.getByRole("radio", { name })).toBeDisabled();
    }
    expect(screen.getByText("Stages the combined changes; you write the commit. The choices above don't apply.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Merge" }));
    expect(onMerge).toHaveBeenCalledWith({ fastForward: "Only", squash: true });
  });

  it("preselects a remembered squash", async () => {
    renderDialog({ fastForward: "Allow", squash: true });
    await vi.waitFor(() => expect(screen.getByRole("checkbox", { name: /Squash/ })).toBeChecked());
  });

  it("names both branches and cancels", async () => {
    const { onCancel } = renderDialog({ fastForward: "Allow", squash: false });
    expect(screen.getByRole("dialog", { name: "Merge feature into main" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Merge feature into main" })).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "How to merge" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(onCancel).toHaveBeenCalled();
  });

  it("falls back to the defaults when loading fails", async () => {
    renderDialog({ fastForward: "Allow", squash: false }, {
      loadOptions: async () => {
        throw new Error("boom");
      },
    });
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Merge" })).toBeEnabled());
    expect(screen.getByRole("radio", { name: "Fast-forward if possible" })).toBeChecked();
  });

  // #514: the repository can become busy while the dialog is open.
  it("disables Merge with the reason and sends nothing while the repository is busy", async () => {
    const { onMerge } = renderDialog(
      { fastForward: "Allow", squash: false },
      { blockedReason: "A rebase started in a terminal is in progress." },
    );
    // Wait for the options to load, so only the block keeps Merge disabled.
    expect(await screen.findByRole("radio", { name: "Fast-forward if possible" })).toBeChecked();
    await vi.waitFor(() => expect(screen.getByRole("checkbox", { name: "Squash" })).toBeEnabled());
    const merge = screen.getByRole("button", { name: "Merge" });
    expect(merge).toBeDisabled();
    expect(merge).toHaveAttribute("title", "A rebase started in a terminal is in progress.");
    expect(screen.getByText("A rebase started in a terminal is in progress.")).toBeInTheDocument();
    fireEvent.submit(merge.closest("form")!);
    expect(onMerge).not.toHaveBeenCalled();
  });
});

// #1346: what the merge brings in, before merging.
describe("MergeDialog preview", () => {
  const options: MergeOptions = { fastForward: "Allow", squash: false };
  const clean: MergePreview = {
    upToDate: false,
    fastForward: false,
    incoming: 3,
    files: [
      { path: "src/a.rs", insertions: 10, deletions: 4, binary: false },
      { path: "logo.png", insertions: 0, deletions: 0, binary: true },
      { path: "README.md", insertions: 2, deletions: 0, binary: false },
    ],
    conflicts: [],
    refusal: null,
  };

  function renderPreview(preview: MergePreview | (() => Promise<MergePreview>)) {
    const loadPreview = typeof preview === "function" ? preview : async () => preview;
    return renderDialog(options, { loadPreview });
  }

  function previewRegion() {
    return screen.getByRole("region", { name: "What this merge brings in" });
  }

  it("says it is checking while the preview loads, without blocking Merge", async () => {
    let resolve: (preview: MergePreview) => void = () => {};
    const { onMerge } = renderPreview(() => new Promise((r) => { resolve = r; }));

    expect(within(previewRegion()).getByText("Checking…")).toBeInTheDocument();
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Merge" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "Merge" }));
    expect(onMerge).toHaveBeenCalledWith(options);

    resolve(clean);
    expect(await within(previewRegion()).findByText("3 commits from feature")).toBeInTheDocument();
    expect(within(previewRegion()).queryByText("Checking…")).toBeNull();
  });

  it("shows the incoming commits, the changed files and no conflicts", async () => {
    renderPreview(clean);

    const region = previewRegion();
    expect(await within(region).findByText("3 commits from feature")).toBeInTheDocument();
    expect(within(region).getByText("3 files changed, +12 −4")).toBeInTheDocument();
    expect(within(region).getByText("No conflicts expected")).toBeInTheDocument();
    fireEvent.click(within(region).getByText("Show files"));
    const list = within(region).getByRole("list", { name: "Changed files" });
    expect(within(list).getAllByRole("listitem").map((item) => item.textContent)).toEqual([
      "src/a.rs +10 −4",
      "logo.png binary",
      "README.md +2 −0",
    ]);
  });

  it("uses the singular for one commit and one file", async () => {
    renderPreview({
      ...clean,
      incoming: 1,
      files: [{ path: "a", insertions: 1, deletions: 1, binary: false }],
    });

    expect(await within(previewRegion()).findByText("1 commit from feature")).toBeInTheDocument();
    expect(within(previewRegion()).getByText("1 file changed, +1 −1")).toBeInTheDocument();
  });

  it("says when the merge can fast-forward", async () => {
    renderPreview({ ...clean, fastForward: true });

    expect(await within(previewRegion()).findByText("3 commits from feature, can fast-forward")).toBeInTheDocument();
  });

  it("says when there is nothing to merge", async () => {
    renderPreview({ ...clean, upToDate: true, incoming: 0, files: [], conflicts: [] });

    expect(await within(previewRegion()).findByText("Up to date, nothing to merge")).toBeInTheDocument();
    expect(within(previewRegion()).queryByText(/files? changed/)).toBeNull();
    expect(within(previewRegion()).queryByText("No conflicts expected")).toBeNull();
  });

  it("names the files that will conflict, and a merge driver Browsitory doesn't run", async () => {
    renderPreview({
      ...clean,
      conflicts: [
        { path: "src/a.rs", mergeDriver: null },
        { path: "Cargo.lock", mergeDriver: "lockmerge" },
      ],
    });

    const region = previewRegion();
    expect(await within(region).findByText("2 files will conflict: src/a.rs, Cargo.lock")).toBeInTheDocument();
    expect(
      within(region).getByText(
        "Cargo.lock uses the merge driver lockmerge, which Browsitory doesn't run: you resolve it.",
      ),
    ).toBeInTheDocument();
  });

  it("uses the singular for one conflicting file", async () => {
    renderPreview({ ...clean, conflicts: [{ path: "a", mergeDriver: null }] });

    expect(await within(previewRegion()).findByText("1 file will conflict: a")).toBeInTheDocument();
  });

  it("says which parts couldn't be checked in time", async () => {
    renderPreview({ ...clean, incoming: null, files: null, conflicts: null });

    const region = previewRegion();
    expect(await within(region).findByText("Commits from feature: couldn't check in time")).toBeInTheDocument();
    expect(within(region).getByText("Changed files: couldn't check in time")).toBeInTheDocument();
    expect(within(region).getByText("Conflicts: couldn't check in time")).toBeInTheDocument();
  });

  it("shows why the merge would be refused instead of the conflicts", async () => {
    renderPreview({ ...clean, conflicts: null, refusal: "'secret' uses the filter driver 'crypt'." });

    const region = previewRegion();
    expect(
      await within(region).findByText("The merge would be refused: 'secret' uses the filter driver 'crypt'."),
    ).toBeInTheDocument();
    expect(within(region).queryByText("Conflicts: couldn't check in time")).toBeNull();
  });

  it("marks the files as staged, not committed, with Squash", async () => {
    renderPreview(clean);
    expect(await within(previewRegion()).findByText("3 files changed, +12 −4")).toBeInTheDocument();
    await vi.waitFor(() => expect(screen.getByRole("checkbox", { name: /Squash/ })).toBeEnabled());

    fireEvent.click(screen.getByRole("checkbox", { name: /Squash/ }));

    expect(within(previewRegion()).getByText("3 files changed, +12 −4, staged, not committed")).toBeInTheDocument();
  });

  it("says it couldn't check when the preview fails, and still merges", async () => {
    const { onMerge } = renderPreview(async () => {
      throw new Error("boom");
    });

    expect(await within(previewRegion()).findByText("Couldn't check what this merge brings in.")).toBeInTheDocument();
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Merge" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "Merge" }));
    expect(onMerge).toHaveBeenCalled();
  });
});
