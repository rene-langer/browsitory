import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { RepoError } from "../ipc/RepoClient";
import { EditStagedDialog } from "./EditStagedDialog";

const field = () => screen.findByRole("textbox", { name: "Staged version of src/a.txt" });
const saveButton = () => screen.getByRole("button", { name: "Save to index" });

describe("EditStagedDialog (#1261)", () => {
  it("shows the staged text read for the file, and nothing to save until it changes", async () => {
    const read = vi.fn(async () => "one\ntwo\n");
    render(<EditStagedDialog path="src/a.txt" read={read} save={vi.fn()} onClose={vi.fn()} />);

    expect(screen.getByRole("dialog", { name: "Edit staged version of src/a.txt" })).toBeInTheDocument();
    expect(await field()).toHaveValue("one\ntwo\n");
    expect(read).toHaveBeenCalledWith("src/a.txt");
    expect(saveButton()).toBeDisabled();
  });

  it("saves the edited text against the text it read, then closes", async () => {
    const save = vi.fn(async () => true);
    const onClose = vi.fn();
    render(<EditStagedDialog path="src/a.txt" read={async () => "one\n"} save={save} onClose={onClose} />);

    fireEvent.change(await field(), { target: { value: "ONE\n" } });
    fireEvent.click(saveButton());

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(save).toHaveBeenCalledWith("src/a.txt", "one\n", "ONE\n");
  });

  it("stays open with the edit when the save fails", async () => {
    const save = vi.fn(async () => false);
    const onClose = vi.fn();
    render(<EditStagedDialog path="src/a.txt" read={async () => "one\n"} save={save} onClose={onClose} />);

    fireEvent.change(await field(), { target: { value: "ONE\n" } });
    fireEvent.click(saveButton());

    await waitFor(() => expect(save).toHaveBeenCalled());
    await waitFor(() => expect(saveButton()).toBeEnabled());
    expect(onClose).not.toHaveBeenCalled();
    expect(await field()).toHaveValue("ONE\n");
  });

  it("shows why the staged version can't be edited, with no field and no Save", async () => {
    const read = vi.fn(async () => {
      throw new RepoError("Other", "The staged version of 'src/a.txt' isn't UTF-8 text, so it can't be edited here.");
    });
    const onClose = vi.fn();
    render(<EditStagedDialog path="src/a.txt" read={read} save={vi.fn()} onClose={onClose} />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The staged version of 'src/a.txt' isn't UTF-8 text, so it can't be edited here.",
    );
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Save to index" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalled();
  });

  it("Cancel closes without saving", async () => {
    const save = vi.fn();
    const onClose = vi.fn();
    render(<EditStagedDialog path="src/a.txt" read={async () => "one\n"} save={save} onClose={onClose} />);

    fireEvent.change(await field(), { target: { value: "ONE\n" } });
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(onClose).toHaveBeenCalled();
    expect(save).not.toHaveBeenCalled();
  });
});
