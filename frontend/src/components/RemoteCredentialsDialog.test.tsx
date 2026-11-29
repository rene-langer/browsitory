import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { RemoteInfo } from "../ipc/RepoClient";
import { RemoteCredentialsDialog } from "./RemoteCredentialsDialog";
import { describedByText } from "../test/describedBy";

const origin: RemoteInfo = {
  name: "origin",
  fetchUrl: "https://example.com/repo.git",
  pushUrl: null,
  authMode: null,
  authUsername: null,
};

/** `origin` with an HTTPS credential saved through the app (the mode is set when it is). */
const saved: RemoteInfo = { ...origin, authMode: "HttpsToken", authUsername: "rene" };

function renderDialog(overrides: Partial<Parameters<typeof RemoteCredentialsDialog>[0]> = {}) {
  const props: Parameters<typeof RemoteCredentialsDialog>[0] = {
    remote: origin,
    onSetAuthMode: vi.fn().mockResolvedValue(true),
    onSaveHttpsCredential: vi.fn().mockResolvedValue(undefined),
    onForgetHttpsCredential: vi.fn().mockResolvedValue(undefined),
    onClose: vi.fn(),
    ...overrides,
  };
  render(<RemoteCredentialsDialog {...props} />);
  return { props, dialog: screen.getByRole("dialog", { name: "Credentials for origin", hidden: true }) };
}

function fillHttps(dialog: HTMLElement, username: string, token: string) {
  fireEvent.change(within(dialog).getByLabelText("HTTPS username"), { target: { value: username } });
  fireEvent.change(within(dialog).getByLabelText("Access token"), { target: { value: token } });
  fireEvent.click(within(dialog).getByRole("button", { name: "Save HTTPS credential", hidden: true }));
}

describe("RemoteCredentialsDialog", () => {
  it("starts from the remote's saved mode and username", () => {
    const { dialog } = renderDialog({ remote: { ...origin, authMode: "HttpsToken", authUsername: "rene" } });
    expect(within(dialog).getByLabelText("HTTPS username")).toHaveValue("rene");
  });

  it("saves an HTTPS credential after configuring the mode, then closes", async () => {
    const { props, dialog } = renderDialog();
    fillHttps(dialog, " me ", "tok");
    await waitFor(() => expect(props.onSaveHttpsCredential).toHaveBeenCalledWith("origin", "me", "tok"));
    expect(props.onSetAuthMode).toHaveBeenCalledWith("origin", "HttpsToken", "me");
    await waitFor(() => expect(props.onClose).toHaveBeenCalled());
  });

  it("uses the SSH agent without rendering a token input, and explains it", async () => {
    const { props, dialog } = renderDialog();
    fireEvent.change(within(dialog).getByLabelText("Authentication for origin"), { target: { value: "SshAgent" } });
    expect(within(dialog).queryByLabelText("Access token")).toBeNull();
    expect(within(dialog).getByText(/uses your system's ssh agent/i)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Use SSH agent", hidden: true }));
    await waitFor(() => expect(props.onSetAuthMode).toHaveBeenCalledWith("origin", "SshAgent", null));
    await waitFor(() => expect(props.onClose).toHaveBeenCalled());
  });

  it("clears the token after a failed save, keeping the dialog open", async () => {
    const { props, dialog } = renderDialog({
      onSaveHttpsCredential: vi.fn().mockRejectedValue(new Error("keychain unavailable")),
    });
    fillHttps(dialog, "rene", "token-123");
    await waitFor(() => expect(within(dialog).getByLabelText("Access token")).toHaveValue(""));
    expect(props.onClose).not.toHaveBeenCalled();
  });

  it("does not save a token when HTTPS setup fails", async () => {
    const { props, dialog } = renderDialog({ onSetAuthMode: vi.fn().mockResolvedValue(false) });
    fillHttps(dialog, "rene", "token-123");
    await waitFor(() => expect(props.onSetAuthMode).toHaveBeenCalledWith("origin", "HttpsToken", "rene"));
    expect(props.onSaveHttpsCredential).not.toHaveBeenCalled();
    await waitFor(() => expect(within(dialog).getByLabelText("Access token")).toHaveValue(""));
  });

  it("disables saving and forgetting with the reason while the repository is busy (#561)", () => {
    // Forget shows only for a remote with a saved HTTPS credential (#1014).
    const { props, dialog } = renderDialog({ remote: saved, blockedReason: "A merge is in progress." });
    expect(within(dialog).getByText("A merge is in progress.")).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Forget HTTPS credential", hidden: true }));
    expect(props.onForgetHttpsCredential).not.toHaveBeenCalled();
    fireEvent.change(within(dialog).getByLabelText("Authentication for origin"), { target: { value: "SshAgent" } });
    const useAgent = within(dialog).getByRole("button", { name: "Use SSH agent", hidden: true });
    expect(useAgent).toBeDisabled();
    expect(useAgent).toHaveAttribute("title", "A merge is in progress.");
    expect(describedByText(useAgent)).toBe("A merge is in progress.");
    fireEvent.submit(useAgent.closest("form")!);
    expect(props.onSetAuthMode).not.toHaveBeenCalled();
    expect(props.onClose).not.toHaveBeenCalled();
  });

  it("forgets the HTTPS credential", () => {
    const { props, dialog } = renderDialog({ remote: saved });
    fireEvent.click(within(dialog).getByRole("button", { name: "Forget HTTPS credential", hidden: true }));
    expect(props.onForgetHttpsCredential).toHaveBeenCalledWith("origin");
  });

  describe("whether a credential is saved (#1031)", () => {
    const forget = (dialog: HTMLElement) =>
      within(dialog).queryByRole("button", { name: "Forget HTTPS credential", hidden: true });

    it("offers Forget when one is saved, though the remote's mode isn't HTTPS", async () => {
      const onCheckHttpsCredential = vi.fn().mockResolvedValue(true);
      const { dialog } = renderDialog({ remote: origin, onCheckHttpsCredential });
      await waitFor(() => expect(forget(dialog)).not.toBeNull());
      expect(onCheckHttpsCredential).toHaveBeenCalledWith("origin");
    });

    it("hides Forget while asking and when none is saved, though the mode is HTTPS", async () => {
      let answer: (saved: boolean | null) => void = () => {};
      const onCheckHttpsCredential = vi.fn(
        () =>
          new Promise<boolean | null>((resolve) => {
            answer = resolve;
          }),
      );
      const { dialog } = renderDialog({ remote: saved, onCheckHttpsCredential });
      expect(onCheckHttpsCredential).toHaveBeenCalledWith("origin");
      expect(forget(dialog)).toBeNull();
      await act(async () => answer(false));
      expect(forget(dialog)).toBeNull();
    });

    it("goes by the remote's mode when it can't be told without asking to unlock the store", async () => {
      const { dialog } = renderDialog({ remote: saved, onCheckHttpsCredential: vi.fn().mockResolvedValue(null) });
      await waitFor(() => expect(forget(dialog)).not.toBeNull());
    });

    it("goes by the remote's mode when asking fails", async () => {
      const onCheckHttpsCredential = vi.fn().mockRejectedValue(new Error("worker gone"));
      const { dialog } = renderDialog({ remote: saved, onCheckHttpsCredential });
      await waitFor(() => expect(forget(dialog)).not.toBeNull());
    });

    it("offers no Forget for an unknown answer on a remote without the HTTPS mode", async () => {
      const onCheckHttpsCredential = vi.fn().mockResolvedValue(null);
      const { dialog } = renderDialog({ remote: origin, onCheckHttpsCredential });
      await waitFor(() => expect(onCheckHttpsCredential).toHaveBeenCalled());
      await act(async () => {});
      expect(forget(dialog)).toBeNull();
    });

    it("asks again after Forget, and then hides it", async () => {
      const onCheckHttpsCredential = vi.fn().mockResolvedValueOnce(true).mockResolvedValueOnce(false);
      const { props, dialog } = renderDialog({ remote: saved, onCheckHttpsCredential });
      await waitFor(() => expect(forget(dialog)).not.toBeNull());
      fireEvent.click(forget(dialog)!);
      expect(props.onForgetHttpsCredential).toHaveBeenCalledWith("origin");
      await waitFor(() => expect(onCheckHttpsCredential).toHaveBeenCalledTimes(2));
      await waitFor(() => expect(forget(dialog)).toBeNull());
    });
  });
});
