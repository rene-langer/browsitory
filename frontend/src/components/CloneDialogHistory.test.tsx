import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { CloneError, type CloneOutcome } from "../ipc/RepoClient";
import { CloneDialog } from "./CloneDialog";
import { fakeRepoClient } from "../test/fakeRepoClient";

function fakeClient(cloneRepo = vi.fn(async (): Promise<CloneOutcome> => ({ path: "/home/me/src/repo", submoduleFailures: [], credentialSaveFailed: false }))) {
  return fakeRepoClient({
    supportsCloneAndInit: true,
    cloneRepo,
    cancelClone: vi.fn(async () => {}),
    subscribeTransferProgress: () => () => {},
  });
}

function fill(url = "https://github.com/org/repo.git") {
  fireEvent.change(screen.getByLabelText("Repository URL"), { target: { value: url } });
  fireEvent.change(screen.getByLabelText("Parent folder"), { target: { value: "/home/me/src" } });
}

describe("CloneDialog history (#1319)", () => {
  it("clones the full history of every branch by default", async () => {
    const client = fakeClient();
    render(<CloneDialog client={client} onCloned={vi.fn()} onCancel={vi.fn()} />);
    fill();
    expect(screen.getByRole("radio", { name: "Full" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Only this branch" })).not.toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: "Clone" }));

    await waitFor(() => expect(client.cloneRepo).toHaveBeenCalled());
    const request = vi.mocked(client.cloneRepo).mock.calls[0][1];
    expect(request.depth).toBeUndefined();
    expect(request.singleBranch ?? false).toBe(false);
  });

  it("clones only the latest commit of one branch, as git clone --depth 1 does", async () => {
    const client = fakeClient();
    render(<CloneDialog client={client} onCloned={vi.fn()} onCancel={vi.fn()} />);
    fill();

    fireEvent.click(screen.getByRole("radio", { name: /Only the latest/ }));
    expect(screen.getByLabelText("Number of commits")).toHaveValue(1);
    expect(screen.getByRole("checkbox", { name: "Only this branch" })).toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Clone" }));

    await waitFor(() => expect(client.cloneRepo).toHaveBeenCalled());
    const request = vi.mocked(client.cloneRepo).mock.calls[0][1];
    expect(request.depth).toBe(1);
    expect(request.singleBranch).toBe(true);
  });

  it("clones the latest N commits of every branch when Only this branch is cleared", async () => {
    const client = fakeClient();
    render(<CloneDialog client={client} onCloned={vi.fn()} onCancel={vi.fn()} />);
    fill();

    fireEvent.click(screen.getByRole("radio", { name: /Only the latest/ }));
    fireEvent.change(screen.getByLabelText("Number of commits"), { target: { value: "50" } });
    fireEvent.click(screen.getByRole("checkbox", { name: "Only this branch" }));
    fireEvent.click(screen.getByRole("button", { name: "Clone" }));

    await waitFor(() => expect(client.cloneRepo).toHaveBeenCalled());
    const request = vi.mocked(client.cloneRepo).mock.calls[0][1];
    expect(request.depth).toBe(50);
    expect(request.singleBranch ?? false).toBe(false);
  });

  it("clones the full history of one branch", async () => {
    const client = fakeClient();
    render(<CloneDialog client={client} onCloned={vi.fn()} onCancel={vi.fn()} />);
    fill();
    fireEvent.change(screen.getByLabelText("Branch (optional)"), { target: { value: "dev" } });

    fireEvent.click(screen.getByRole("checkbox", { name: "Only this branch" }));
    fireEvent.click(screen.getByRole("button", { name: "Clone" }));

    await waitFor(() => expect(client.cloneRepo).toHaveBeenCalled());
    const request = vi.mocked(client.cloneRepo).mock.calls[0][1];
    expect(request.depth).toBeUndefined();
    expect(request.singleBranch).toBe(true);
    expect(request.branch).toBe("dev");
  });

  it("won't clone with fewer than one commit", () => {
    const client = fakeClient();
    render(<CloneDialog client={client} onCloned={vi.fn()} onCancel={vi.fn()} />);
    fill();
    fireEvent.click(screen.getByRole("radio", { name: /Only the latest/ }));
    fireEvent.change(screen.getByLabelText("Number of commits"), { target: { value: "0" } });
    expect(screen.getByRole("button", { name: "Clone" })).toBeDisabled();
  });

  it("explains that a local repository can't be cloned shallow", async () => {
    const client = fakeClient(
      vi.fn(async (): Promise<CloneOutcome> => {
        throw new CloneError("ShallowNeedsServer", "x");
      }),
    );
    render(<CloneDialog client={client} onCloned={vi.fn()} onCancel={vi.fn()} />);
    fill("/home/me/other");
    fireEvent.click(screen.getByRole("radio", { name: /Only the latest/ }));
    fireEvent.click(screen.getByRole("button", { name: "Clone" }));

    expect(
      await screen.findByText(
        "Only a repository on a server can be cloned with part of its history. Choose Full for a local folder or a file:// URL.",
      ),
    ).toBeInTheDocument();
  });
});
