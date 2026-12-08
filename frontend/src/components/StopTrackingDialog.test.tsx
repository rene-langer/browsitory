import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { StopTrackingDialog } from "./StopTrackingDialog";

describe("StopTrackingDialog (#1394)", () => {
  it("names the file, says it stays on disk and goes for the others, and ignores it in .gitignore by default", () => {
    const onConfirm = vi.fn();
    render(<StopTrackingDialog targets={[{ path: ".env", folder: false }]} onConfirm={onConfirm} onCancel={vi.fn()} />);

    const dialog = screen.getByRole("dialog", { name: "Stop tracking .env" });
    expect(dialog).toHaveTextContent(
      ".env stays on disk, but the commit that records this deletes it for everyone else when they pull it. " +
        "Undo tracks it again.",
    );
    const ignore = within(dialog).getByRole("checkbox", { name: "Also ignore it" });
    expect(ignore).toBeChecked();
    expect(within(dialog).getByRole("radio", { name: ".gitignore (shared)" })).toBeChecked();
    expect(within(dialog).getByRole("radio", { name: "This computer only (.git/info/exclude)" })).not.toBeChecked();

    fireEvent.click(within(dialog).getByRole("button", { name: "Stop tracking" }));

    expect(onConfirm).toHaveBeenCalledWith([".env"], { file: "Shared", patterns: ["/.env"] });
  });

  it("ignores it on this computer only, or not at all", () => {
    const onConfirm = vi.fn();
    const { unmount } = render(
      <StopTrackingDialog targets={[{ path: "notes/[draft].md", folder: false }]} onConfirm={onConfirm} onCancel={vi.fn()} />,
    );
    fireEvent.click(screen.getByRole("radio", { name: "This computer only (.git/info/exclude)" }));
    fireEvent.click(screen.getByRole("button", { name: "Stop tracking" }));
    // The pattern is escaped as Ignore file's is (#1168).
    expect(onConfirm).toHaveBeenLastCalledWith(["notes/[draft].md"], { file: "Local", patterns: ["/notes/\\[draft].md"] });
    unmount();

    render(<StopTrackingDialog targets={[{ path: ".env", folder: false }]} onConfirm={onConfirm} onCancel={vi.fn()} />);
    fireEvent.click(screen.getByRole("checkbox", { name: "Also ignore it" }));
    // Where to write means nothing then.
    expect(screen.getByRole("radio", { name: ".gitignore (shared)" })).toBeDisabled();
    expect(screen.getByRole("radio", { name: "This computer only (.git/info/exclude)" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Stop tracking" }));
    expect(onConfirm).toHaveBeenLastCalledWith([".env"], null);
  });

  it("names a folder and everything in it, with a folder pattern", () => {
    const onConfirm = vi.fn();
    render(<StopTrackingDialog targets={[{ path: "build", folder: true }]} onConfirm={onConfirm} onCancel={vi.fn()} />);

    const dialog = screen.getByRole("dialog", { name: "Stop tracking build/" });
    expect(dialog).toHaveTextContent(
      "The folder build/ and everything in it stay on disk, but the commit that records this deletes them for " +
        "everyone else when they pull it. Undo tracks them again.",
    );
    fireEvent.click(within(dialog).getByRole("checkbox", { name: "Also ignore them" }));
    fireEvent.click(within(dialog).getByRole("checkbox", { name: "Also ignore them" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop tracking" }));

    expect(onConfirm).toHaveBeenCalledWith(["build"], { file: "Shared", patterns: ["/build/"] });
  });

  it("lists several files and stops tracking all of them", () => {
    const onConfirm = vi.fn();
    render(
      <StopTrackingDialog
        targets={[
          { path: "a.env", folder: false },
          { path: "config/b.env", folder: false },
        ]}
        onConfirm={onConfirm}
        onCancel={vi.fn()}
      />,
    );

    const dialog = screen.getByRole("dialog", { name: "Stop tracking 2 files" });
    expect(dialog).toHaveTextContent(
      "These 2 files stay on disk, but the commit that records this deletes them for everyone else when they " +
        "pull it. Undo tracks them again.",
    );
    const list = within(dialog).getByRole("list", { name: "Files to stop tracking" });
    expect(within(list).getAllByRole("listitem").map((item) => item.textContent)).toEqual(["a.env", "config/b.env"]);
    fireEvent.click(within(dialog).getByRole("radio", { name: "This computer only (.git/info/exclude)" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop tracking" }));

    expect(onConfirm).toHaveBeenCalledWith(["a.env", "config/b.env"], { file: "Local", patterns: ["/a.env", "/config/b.env"] });
  });

  it("cancels, and can't confirm while repository actions are blocked", () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();
    render(
      <StopTrackingDialog
        targets={[{ path: ".env", folder: false }]}
        onConfirm={onConfirm}
        onCancel={onCancel}
        blockedReason="Another action is in progress."
      />,
    );
    const confirm = screen.getByRole("button", { name: "Stop tracking" });
    expect(confirm).toBeDisabled();
    expect(confirm).toHaveAttribute("title", "Another action is in progress.");
    fireEvent.click(confirm);
    expect(onConfirm).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalled();
  });
});
