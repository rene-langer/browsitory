import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { BranchCleanup } from "../ipc/RepoClient";
import { describedByText } from "../test/describedBy";
import { CleanUpBranchesDialog } from "./CleanUpBranchesDialog";

// #1318: Clean up branches lists the branches merged into the default branch and those whose
// upstream is gone, each with a checkbox, and deletes the checked ones in one step.

const cleanup: BranchCleanup = {
  target: "refs/remotes/origin/main",
  targets: ["refs/remotes/origin/main", "refs/heads/develop", "refs/heads/main"],
  merged: ["done/a", "done/b"],
  gone: [
    { name: "squashed", upstream: "origin/squashed", commitsOnly: 3 },
    { name: "pushed-elsewhere", upstream: "origin/pushed-elsewhere", commitsOnly: 0 },
  ],
};

function renderDialog(overrides: Partial<Parameters<typeof CleanUpBranchesDialog>[0]> = {}) {
  const props = {
    onLoad: vi.fn().mockResolvedValue(cleanup),
    onDelete: vi.fn(),
    blockedReason: null,
    onCancel: vi.fn(),
    ...overrides,
  };
  render(<CleanUpBranchesDialog {...props} />);
  return props;
}

function box(name: string) {
  return screen.getByRole("checkbox", { name });
}

describe("CleanUpBranchesDialog (#1318)", () => {
  it("lists the merged branches checked and the gone ones checked only when nothing is lost", async () => {
    const { onLoad } = renderDialog();

    expect(screen.getByRole("dialog", { name: "Clean up branches" })).toHaveTextContent("Loading…");
    expect(onLoad).toHaveBeenCalledWith(null);
    const merged = await screen.findByRole("group", { name: "Merged into origin/main" });
    expect(within(merged).getAllByRole("checkbox").map((element) => element.getAttribute("aria-label") ?? "")).toEqual([
      "done/a",
      "done/b",
    ]);
    expect(box("done/a")).toBeChecked();
    expect(box("done/b")).toBeChecked();
    const gone = screen.getByRole("group", { name: "Upstream gone" });
    expect(within(gone).getAllByRole("checkbox")).toHaveLength(2);
    expect(box("squashed")).not.toBeChecked();
    expect(box("pushed-elsewhere")).toBeChecked();
    expect(describedByText(box("squashed"))).toBe("origin/squashed was deleted on the remote. 3 commits on no other branch.");
    expect(describedByText(box("pushed-elsewhere"))).toBe("origin/pushed-elsewhere was deleted on the remote.");
    expect(screen.getByRole("dialog")).toHaveTextContent("Undo brings them back.");
  });

  it("deletes the checked branches in one call", async () => {
    const { onDelete } = renderDialog();
    await screen.findByRole("group", { name: "Merged into origin/main" });

    fireEvent.click(box("done/b"));
    fireEvent.click(box("squashed"));
    fireEvent.click(screen.getByRole("button", { name: "Delete 3 branches" }));

    expect(onDelete).toHaveBeenCalledWith(["done/a", "squashed", "pushed-elsewhere"]);
  });

  it("says 1 branch, and can't delete none", async () => {
    renderDialog({ onLoad: vi.fn().mockResolvedValue({ ...cleanup, merged: ["done/a"], gone: [] }) });
    await screen.findByRole("group", { name: "Merged into origin/main" });

    expect(screen.getByRole("button", { name: "Delete 1 branch" })).toBeEnabled();
    fireEvent.click(box("done/a"));
    expect(screen.getByRole("button", { name: "Delete 0 branches" })).toBeDisabled();
  });

  it("lists the branches merged into another target picked", async () => {
    const onLoad = vi
      .fn()
      .mockResolvedValueOnce(cleanup)
      .mockResolvedValueOnce({ ...cleanup, target: "refs/heads/develop", merged: ["feature-x"], gone: [] });
    renderDialog({ onLoad });
    const picker = await screen.findByRole("combobox", { name: "Merged into" });
    expect(picker).toHaveValue("refs/remotes/origin/main");
    expect(within(picker).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "origin/main",
      "develop",
      "main",
    ]);

    fireEvent.change(picker, { target: { value: "refs/heads/develop" } });

    expect(onLoad).toHaveBeenLastCalledWith("refs/heads/develop");
    await screen.findByRole("group", { name: "Merged into develop" });
    expect(box("feature-x")).toBeChecked();
    expect(screen.queryByRole("checkbox", { name: "done/a" })).toBeNull();
  });

  it("says when there is nothing to clean up", async () => {
    renderDialog({ onLoad: vi.fn().mockResolvedValue({ ...cleanup, merged: [], gone: [] }) });

    expect(await screen.findByText("No branches to clean up.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Delete/ })).toBeNull();
  });

  it("shows why the list couldn't be read", async () => {
    renderDialog({ onLoad: vi.fn().mockRejectedValue({ kind: "Other", message: "boom" }) });

    expect(await screen.findByText("Couldn't list the branches: boom")).toBeInTheDocument();
  });

  it("explains a disabled delete while an operation runs", async () => {
    const { onDelete } = renderDialog({ blockedReason: "A rebase is in progress." });
    await screen.findByRole("group", { name: "Merged into origin/main" });

    const button = screen.getByRole("button", { name: "Delete 3 branches" });
    expect(button).toBeDisabled();
    expect(describedByText(button)).toBe("A rebase is in progress.");
    fireEvent.click(button);
    expect(onDelete).not.toHaveBeenCalled();
  });

  it("closes on Cancel", async () => {
    const { onCancel } = renderDialog();
    await waitFor(() => expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalled();
  });
});
