import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { StashEntry } from "../ipc/RepoClient";
import { BranchFromStashDialog } from "./BranchFromStashDialog";

const stash = (branch: string | null): StashEntry => ({
  index: 1,
  message: branch === null ? "fix" : `On ${branch}: fix`,
  commitId: "s1",
  branch,
  timestamp: 1_700_000_000,
  fileCount: 2,
  hasStagedChanges: true,
});

function renderDialog(props: Partial<Parameters<typeof BranchFromStashDialog>[0]> = {}) {
  const onCreate = vi.fn(async (_name: string): Promise<string | null> => null);
  const onCancel = vi.fn();
  render(
    <BranchFromStashDialog
      stash={stash("feature")}
      branchNames={["main"]}
      disabled={false}
      disabledReason={null}
      onCreate={onCreate}
      onCancel={onCancel}
      {...props}
    />,
  );
  return { onCreate, onCancel, input: screen.getByRole("textbox", { name: "Branch name" }) };
}

// #1300: Branch from stash asks for the new branch's name.
describe("BranchFromStashDialog", () => {
  it("starts with the name of the branch the stash was made on", () => {
    const { input } = renderDialog();
    expect(input).toHaveValue("feature");
  });

  it("starts with a free name when that branch still exists", () => {
    expect(renderDialog({ stash: stash("main"), branchNames: ["main"] }).input).toHaveValue("main-stash");
  });

  it("counts up until the name is free", () => {
    expect(renderDialog({ stash: stash("main"), branchNames: ["main", "main-stash"] }).input).toHaveValue("main-stash-2");
  });

  it("starts empty for a stash made on a detached HEAD or with another message", () => {
    expect(renderDialog({ stash: stash("(no branch)") }).input).toHaveValue("");
  });

  it("creates the branch with the name typed", async () => {
    const { onCreate, onCancel, input } = renderDialog();
    fireEvent.change(input, { target: { value: "rescue" } });
    fireEvent.click(screen.getByRole("button", { name: "Create branch" }));

    await waitFor(() => expect(onCreate).toHaveBeenCalledWith("rescue"));
    expect(onCancel).not.toHaveBeenCalled();
  });

  it("refuses an invalid or taken name before it reaches the backend", () => {
    const { onCreate, input } = renderDialog();
    fireEvent.change(input, { target: { value: "a..b" } });
    expect(screen.getByRole("button", { name: "Create branch" })).toBeDisabled();

    fireEvent.change(input, { target: { value: "main" } });
    expect(screen.getByRole("button", { name: "Create branch" })).toBeDisabled();
    expect(screen.getByText('A branch named "main" already exists.')).toBeInTheDocument();
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(onCreate).not.toHaveBeenCalled();
  });

  it("shows a failure in the dialog and keeps the name", async () => {
    const onCreate = vi.fn(async () => "Your local changes would be overwritten by switching to feature.");
    const { input } = renderDialog({ onCreate });
    fireEvent.click(screen.getByRole("button", { name: "Create branch" }));

    expect(await screen.findByText("Your local changes would be overwritten by switching to feature.")).toBeInTheDocument();
    expect(input).toHaveValue("feature");
  });

  it("waits while another operation runs", () => {
    renderDialog({ disabled: true, disabledReason: "Another action is in progress." });
    expect(screen.getByRole("button", { name: "Create branch" })).toBeDisabled();
    expect(screen.getAllByText("Another action is in progress.").length).toBeGreaterThan(0);
  });
});
