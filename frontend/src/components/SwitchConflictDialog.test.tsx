import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SwitchConflictDialog } from "./SwitchConflictDialog";
import { describedByText } from "../test/describedBy";

function renderDialog(props: Partial<Parameters<typeof SwitchConflictDialog>[0]> = {}) {
  const handlers = { onStashAndSwitch: vi.fn(), onCancel: vi.fn() };
  render(
    <SwitchConflictDialog
      branchName="feature"
      currentBranch="main"
      files={["a.txt", "src/b.rs"]}
      operationDisabled={false}
      operationDisabledReason={null}
      {...handlers}
      {...props}
    />,
  );
  return { dialog: screen.getByRole("dialog", { name: "Local changes are in the way" }), ...handlers };
}

describe("SwitchConflictDialog (#653)", () => {
  it("names the files and stashes and switches, re-applying by default", () => {
    const { dialog, onStashAndSwitch } = renderDialog();
    expect(dialog).toHaveTextContent("Switching to feature would overwrite your changes to these files:");
    const files = within(dialog).getByRole("list", { name: "Files in the way" });
    expect(within(files).getAllByRole("listitem").map((item) => item.textContent)).toEqual(["a.txt", "src/b.rs"]);
    expect(within(dialog).getByRole("checkbox", { name: "Re-apply the changes on feature" })).toBeChecked();
    expect(dialog).toHaveTextContent("Undo goes back to main with them.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Stash and switch" }));
    expect(onStashAndSwitch).toHaveBeenCalledWith(true);
  });

  it("leaves the changes in the stash when Re-apply is unticked", () => {
    const { dialog, onStashAndSwitch } = renderDialog();
    fireEvent.click(within(dialog).getByRole("checkbox", { name: "Re-apply the changes on feature" }));
    expect(dialog).toHaveTextContent("The changes stay in the stash list");
    fireEvent.click(within(dialog).getByRole("button", { name: "Stash and switch" }));
    expect(onStashAndSwitch).toHaveBeenCalledWith(false);
  });

  it("lists at most eight files, then how many more", () => {
    const files = Array.from({ length: 11 }, (_, n) => `f${n}.txt`);
    const { dialog } = renderDialog({ files });
    const list = within(dialog).getByRole("list", { name: "Files in the way" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(9);
    expect(list).toHaveTextContent("and 3 more");
  });

  // #1232: a changed file Browsitory can't filter or convert stays out of the stash.
  const secret = { path: "secret.env", oldPath: null, staged: false, kind: "Modified" as const, externalFilter: "crypt" };
  const plain = { path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const };

  it("names a filtered file it leaves out, which comes along", () => {
    const { dialog, onStashAndSwitch } = renderDialog({ files: ["a.txt"], status: [plain, secret] });
    expect(dialog).toHaveTextContent(
      "secret.env is left out: Browsitory can't run its 'crypt' filter. Use git on the command line for it. " +
        "It stays as it is and comes along to feature.",
    );
    fireEvent.click(within(dialog).getByRole("button", { name: "Stash and switch" }));
    expect(onStashAndSwitch).toHaveBeenCalledWith(true);
  });

  it("can't run when the switch would overwrite a filtered file, saying why", () => {
    const { dialog, onStashAndSwitch } = renderDialog({ files: ["a.txt", "secret.env"], status: [plain, secret] });
    const button = within(dialog).getByRole("button", { name: "Stash and switch" });
    expect(button).toBeDisabled();
    expect(describedByText(button)).toBe(
      "Switching to feature would overwrite secret.env, which Browsitory can't stash: it can't run its " +
        "'crypt' filter. Use git on the command line for it.",
    );
    fireEvent.click(button);
    expect(onStashAndSwitch).not.toHaveBeenCalled();
  });

  it("says nothing of files left out when there are none", () => {
    const { dialog } = renderDialog({ status: [plain] });
    expect(dialog).not.toHaveTextContent("left out");
    expect(within(dialog).getByRole("button", { name: "Stash and switch" })).toBeEnabled();
  });

  it("disables Stash and switch while the repository is busy, and Cancel closes", () => {
    const { dialog, onCancel } = renderDialog({ operationDisabled: true, operationDisabledReason: "A merge is in progress." });
    expect(within(dialog).getByRole("button", { name: "Stash and switch" })).toBeDisabled();
    expect(describedByText(within(dialog).getByRole("button", { name: "Stash and switch" }))).toBe("A merge is in progress.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalled();
  });
});
