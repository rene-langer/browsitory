import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ArchiveOutcome, ArchiveProgress, ArchiveRequest, RepoClient } from "../ipc/RepoClient";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { ExportArchiveDialog } from "./ExportArchiveDialog";

const COMMIT = "abc1234def5678abc1234def5678abc1234def56";

/** A client whose export waits until the test settles it, and whose progress the test sends. */
function exportingClient() {
  const listeners = new Set<(progress: ArchiveProgress) => void>();
  let settle: { resolve: (outcome: ArchiveOutcome | null) => void; reject: (error: unknown) => void } | null = null;
  const exportArchive = vi.fn(
    (_repoPath: string, _request: ArchiveRequest) =>
      new Promise<ArchiveOutcome | null>((resolve, reject) => {
        settle = { resolve, reject };
      }),
  );
  const client: RepoClient = fakeRepoClient({
    exportArchive,
    subscribeArchiveProgress: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  });
  return {
    client,
    exportArchive,
    listeners,
    progress: (progress: ArchiveProgress) => act(() => listeners.forEach((listener) => listener(progress))),
    resolve: (outcome: ArchiveOutcome | null) => act(async () => settle?.resolve(outcome)),
    reject: (error: unknown) => act(async () => settle?.reject(error)),
  };
}

function renderDialog(
  client: RepoClient,
  overrides: Partial<Parameters<typeof ExportArchiveDialog>[0]> = {},
) {
  const props = {
    repoPath: "/home/me/projects/browsitory",
    client,
    commitId: COMMIT,
    label: null as string | null,
    folder: null as string | null,
    onExported: vi.fn(),
    onCancel: vi.fn(),
    ...overrides,
  };
  render(<ExportArchiveDialog {...props} />);
  return props;
}

const exportButton = () => screen.getByRole("button", { name: "Export…" });

describe("ExportArchiveDialog", () => {
  it("offers a zip of the commit in a folder named after the repository and the short id", async () => {
    const fake = exportingClient();
    renderDialog(fake.client);

    const dialog = screen.getByRole("dialog", { name: "Export as archive" });
    expect(dialog).toHaveTextContent("Commit abc1234");
    expect(screen.getByRole("radio", { name: "Zip (.zip)" })).toBeChecked();
    expect(screen.getByRole("radio", { name: "Gzipped tar (.tar.gz)" })).not.toBeChecked();
    expect(screen.getByLabelText("Folder in the archive")).toHaveValue("browsitory-abc1234/");

    fireEvent.click(exportButton());
    await waitFor(() => expect(fake.exportArchive).toHaveBeenCalledTimes(1));
    const [repoPath, request] = fake.exportArchive.mock.calls[0];
    expect(repoPath).toBe("/home/me/projects/browsitory");
    expect(request).toEqual({
      operationId: expect.any(String),
      commitId: COMMIT,
      folder: null,
      prefix: "browsitory-abc1234/",
      format: "Zip",
      suggestedName: "browsitory-abc1234.zip",
    });
  });

  it("names a tag's export after the tag, with folders in its name as dashes, and offers tar.gz", async () => {
    const fake = exportingClient();
    renderDialog(fake.client, { label: "release/1.0" });

    expect(screen.getByRole("dialog", { name: "Export as archive" })).toHaveTextContent("Tag release/1.0");
    fireEvent.click(screen.getByRole("radio", { name: "Gzipped tar (.tar.gz)" }));
    fireEvent.click(exportButton());

    await waitFor(() => expect(fake.exportArchive).toHaveBeenCalledTimes(1));
    expect(fake.exportArchive.mock.calls[0][1]).toMatchObject({
      prefix: "browsitory-release-1.0/",
      format: "TarGz",
      suggestedName: "browsitory-release-1.0.tar.gz",
    });
  });

  it("exports one folder, named after it, and without a folder in the archive when the field is cleared", async () => {
    const fake = exportingClient();
    renderDialog(fake.client, { folder: "src/lib" });

    expect(screen.getByRole("dialog", { name: "Export as archive" })).toHaveTextContent("Folder src/lib of commit abc1234");
    fireEvent.change(screen.getByLabelText("Folder in the archive"), { target: { value: "  " } });
    fireEvent.click(exportButton());

    await waitFor(() => expect(fake.exportArchive).toHaveBeenCalledTimes(1));
    expect(fake.exportArchive.mock.calls[0][1]).toMatchObject({
      folder: "src/lib",
      prefix: "",
      suggestedName: "browsitory-abc1234-lib.zip",
    });
  });

  it("refuses a folder name that leaves the archive", () => {
    const fake = exportingClient();
    renderDialog(fake.client);

    for (const value of ["../up", "a/../../b", "/abs", "C:\\x"]) {
      fireEvent.change(screen.getByLabelText("Folder in the archive"), { target: { value } });
      expect(exportButton()).toBeDisabled();
      expect(screen.getByText("Enter a folder name inside the archive, or leave it empty.")).toBeInTheDocument();
    }
    fireEvent.change(screen.getByLabelText("Folder in the archive"), { target: { value: "name/sub/" } });
    expect(exportButton()).toBeEnabled();
  });

  it("shows this export's progress, and reports the archive written", async () => {
    const fake = exportingClient();
    const { onExported, onCancel } = renderDialog(fake.client);
    fireEvent.click(exportButton());
    await waitFor(() => expect(fake.exportArchive).toHaveBeenCalledTimes(1));
    const operationId = fake.exportArchive.mock.calls[0][1].operationId;

    expect(exportButton()).toBeDisabled();
    fake.progress({ operationId: "someone-else", done: 9, total: 10 });
    expect(screen.queryByText(/of 10 files/)).toBeNull();
    fake.progress({ operationId, done: 3, total: 10 });
    expect(screen.getByText("Writing 3 of 10 files…")).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: "Export progress" })).toHaveAttribute("value", "3");

    const outcome: ArchiveOutcome = { path: "/home/me/release.zip", format: "Zip", files: 10 };
    await fake.resolve(outcome);
    expect(onExported).toHaveBeenCalledWith(outcome);
    expect(onCancel).not.toHaveBeenCalled();
    expect(fake.listeners.size).toBe(0);
  });

  it("stays open, ready again, when the save dialog is cancelled", async () => {
    const fake = exportingClient();
    const { onExported } = renderDialog(fake.client);
    fireEvent.click(exportButton());
    await waitFor(() => expect(fake.exportArchive).toHaveBeenCalledTimes(1));

    await fake.resolve(null);
    expect(onExported).not.toHaveBeenCalled();
    expect(exportButton()).toBeEnabled();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows a failure and lets the user try again", async () => {
    const fake = exportingClient();
    const { onExported } = renderDialog(fake.client);
    fireEvent.click(exportButton());
    await waitFor(() => expect(fake.exportArchive).toHaveBeenCalledTimes(1));

    await fake.reject({ kind: "Other", message: "Couldn't write the archive: No space left on device" });
    expect(onExported).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent("Couldn't write the archive: No space left on device");
    expect(exportButton()).toBeEnabled();
  });

  it("can't be cancelled while the archive is written, and cancels before", async () => {
    const fake = exportingClient();
    const { onCancel } = renderDialog(fake.client);
    fireEvent.click(exportButton());
    await waitFor(() => expect(fake.exportArchive).toHaveBeenCalledTimes(1));
    expect(screen.getByRole("button", { name: "Cancel" })).toBeDisabled();
    fireEvent(screen.getByRole("dialog"), new Event("cancel", { cancelable: true }));
    expect(onCancel).not.toHaveBeenCalled();

    await fake.resolve(null);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});
