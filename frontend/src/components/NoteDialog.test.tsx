import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { EditableNote } from "../ipc/RepoClient";
import { NoteDialog } from "./NoteDialog";
import { describedByText } from "../test/describedBy";

function renderDialog(note: EditableNote, overrides: Partial<Parameters<typeof NoteDialog>[0]> = {}) {
  const props = {
    shortId: "abc1234",
    loadNote: vi.fn(async () => note),
    disabled: false,
    disabledReason: null,
    onSave: vi.fn(),
    onRemove: vi.fn(),
    onCancel: vi.fn(),
    ...overrides,
  };
  render(<NoteDialog {...props} />);
  return props;
}

describe("NoteDialog (#1352)", () => {
  it("edits the commit's note, starting from it, and names the ref it is saved in", async () => {
    const { onSave } = renderDialog({ notesRef: "refs/notes/commits", message: "Reviewed\n\nLGTM" });

    const field = await screen.findByDisplayValue(/Reviewed/);
    expect(screen.getByRole("dialog", { name: "Edit note on abc1234" })).toHaveAccessibleDescription(/refs\/notes\/commits/);
    expect(field).toHaveValue("Reviewed\n\nLGTM");
    const save = screen.getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();

    fireEvent.change(field, { target: { value: "Deployed to prod  \n" } });
    fireEvent.click(save);
    expect(onSave).toHaveBeenCalledWith("Deployed to prod  \n");
  });

  it("adds a note to a commit without one, with nothing to save until text is typed", async () => {
    const { onSave } = renderDialog({ notesRef: "refs/notes/review", message: null });

    await screen.findByRole("dialog", { name: "Add note to abc1234" });
    const save = screen.getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();
    expect(screen.queryByRole("button", { name: "Remove note…" })).toBeNull();
    fireEvent.change(screen.getByLabelText("Note"), { target: { value: "  \n" } });
    expect(save).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Note"), { target: { value: "first" } });
    fireEvent.click(save);
    expect(onSave).toHaveBeenCalledWith("first");
  });

  it("asks before removing the note", async () => {
    const { onRemove } = renderDialog({ notesRef: "refs/notes/commits", message: "old" });
    await screen.findByDisplayValue("old");

    fireEvent.click(screen.getByRole("button", { name: "Remove note…" }));
    expect(onRemove).not.toHaveBeenCalled();
    expect(screen.getByText("Remove the note on abc1234? Undo can bring it back.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Keep note" }));
    expect(screen.queryByText(/Remove the note on/)).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Remove note…" }));
    fireEvent.click(screen.getByRole("button", { name: "Remove note" }));
    expect(onRemove).toHaveBeenCalledTimes(1);
  });

  it("blocks saving and removing while a repository operation runs, saying why", async () => {
    renderDialog(
      { notesRef: "refs/notes/commits", message: "old" },
      { disabled: true, disabledReason: "A transfer is in progress." },
    );
    const field = await screen.findByDisplayValue("old");
    fireEvent.change(field, { target: { value: "new" } });
    const save = screen.getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();
    expect(describedByText(save)).toBe("A transfer is in progress.");
    expect(screen.getByRole("button", { name: "Remove note…" })).toBeDisabled();
  });

  it("shows why the note couldn't be read", async () => {
    renderDialog({ notesRef: "", message: null }, { loadNote: vi.fn(async () => Promise.reject(new Error("boom"))) });
    expect(await screen.findByText("boom")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
  });
});
