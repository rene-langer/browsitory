import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { SshPrompt, TransferProgress } from "../ipc/RepoClient";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { SshPromptDialog, SshPromptWatcher } from "./SshPromptDialog";

const unknown: SshPrompt = {
  kind: "UnknownHostKey",
  host: "git.example.org",
  port: 2222,
  keyType: "ssh-ed25519",
  fingerprint: "SHA256:abcdef",
};

const changed: SshPrompt = {
  kind: "ChangedHostKey",
  host: "git.example.org",
  port: 22,
  keyType: "ssh-ed25519",
  fingerprint: "SHA256:newkey",
  knownHosts: "/home/u/.ssh/known_hosts",
  line: 7,
};

const passphrase: SshPrompt = { kind: "Passphrase", key: "/home/u/.ssh/id_ed25519", again: false };

function failed(errorKind: TransferProgress["errorKind"], operation: TransferProgress["operation"] = "Fetch"): TransferProgress {
  return {
    operationId: "op-1",
    operation,
    phase: "Failed",
    errorKind,
    current: 0,
    total: 0,
    receivedBytes: 0,
    message: null,
    hookOutput: null,
  };
}

describe("SshPromptDialog", () => {
  it("shows an unknown host's fingerprint and trusts it only when asked", async () => {
    const onAcceptHostKey = vi.fn(async () => {});
    const onClose = vi.fn();
    render(<SshPromptDialog prompt={unknown} onAcceptHostKey={onAcceptHostKey} onUnlock={vi.fn()} onClose={onClose} />);

    const dialog = screen.getByRole("dialog", { name: "Unknown SSH host" });
    expect(dialog).toHaveTextContent("git.example.org:2222");
    expect(dialog).toHaveTextContent("SHA256:abcdef");
    expect(dialog).toHaveTextContent("ssh-ed25519");
    expect(onAcceptHostKey).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Trust host" }));

    await waitFor(() => expect(onAcceptHostKey).toHaveBeenCalledWith("git.example.org", 2222, "SHA256:abcdef"));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("names port 22 hosts without the port", () => {
    render(
      <SshPromptDialog prompt={{ ...unknown, port: 22 }} onAcceptHostKey={vi.fn()} onUnlock={vi.fn()} onClose={vi.fn()} />,
    );
    expect(screen.getByRole("dialog", { name: "Unknown SSH host" })).not.toHaveTextContent("git.example.org:22");
  });

  it("shows why trusting failed and stays open", async () => {
    const onClose = vi.fn();
    render(
      <SshPromptDialog
        prompt={unknown}
        onAcceptHostKey={async () => {
          throw new Error("disk full");
        }}
        onUnlock={vi.fn()}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Trust host" }));

    expect(await screen.findByText(/disk full/)).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("warns about a changed host key and offers no way to accept it", () => {
    const onClose = vi.fn();
    render(<SshPromptDialog prompt={changed} onAcceptHostKey={vi.fn()} onUnlock={vi.fn()} onClose={onClose} />);

    const dialog = screen.getByRole("dialog", { name: "SSH host key changed" });
    expect(dialog).toHaveTextContent("/home/u/.ssh/known_hosts");
    expect(dialog).toHaveTextContent("line 7");
    expect(dialog).toHaveTextContent("SHA256:newkey");
    expect(dialog).toHaveTextContent(/attack/i);
    expect(screen.queryByRole("button", { name: "Trust host" })).toBeNull();
    expect(screen.getAllByRole("button")).toHaveLength(1);

    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalled();
  });

  it("asks for a key's passphrase and hands it over once", async () => {
    const onUnlock = vi.fn(async () => {});
    const onClose = vi.fn();
    render(<SshPromptDialog prompt={passphrase} onAcceptHostKey={vi.fn()} onUnlock={onUnlock} onClose={onClose} />);

    expect(screen.getByRole("dialog", { name: "SSH key passphrase" })).toHaveTextContent("/home/u/.ssh/id_ed25519");
    const field = screen.getByLabelText("Passphrase");
    expect(field).toHaveAttribute("type", "password");
    expect(screen.getByRole("button", { name: "Unlock" })).toBeDisabled();

    fireEvent.change(field, { target: { value: "secret phrase" } });
    fireEvent.click(screen.getByRole("button", { name: "Unlock" }));

    await waitFor(() => expect(onUnlock).toHaveBeenCalledWith("/home/u/.ssh/id_ed25519", "secret phrase"));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("says when the passphrase given before didn't work", () => {
    render(
      <SshPromptDialog prompt={{ ...passphrase, again: true }} onAcceptHostKey={vi.fn()} onUnlock={vi.fn()} onClose={vi.fn()} />,
    );
    expect(screen.getByRole("dialog", { name: "SSH key passphrase" })).toHaveTextContent(/didn't work/);
  });
});

describe("SshPromptWatcher", () => {
  function watch(prompt: SshPrompt | null) {
    let listener: ((progress: TransferProgress) => void) | null = null;
    const sshPrompt = vi.fn(async () => prompt);
    const client = fakeRepoClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {
          listener = null;
        };
      },
      sshPrompt,
      acceptSshHostKey: vi.fn(async () => {}),
      unlockSshKey: vi.fn(async () => {}),
    });
    render(<SshPromptWatcher client={client} />);
    const emit = (progress: TransferProgress) => act(() => listener?.(progress));
    return { client, sshPrompt, emit };
  }

  it("opens the prompt a transfer that failed on the host key left", async () => {
    const { sshPrompt, emit } = watch(unknown);

    emit(failed("SshHostKey"));

    expect(await screen.findByRole("dialog", { name: "Unknown SSH host" })).toBeInTheDocument();
    expect(sshPrompt).toHaveBeenCalledTimes(1);
  });

  it("opens the passphrase prompt after a failed Fetch all remote", async () => {
    const { emit } = watch(passphrase);

    emit({ ...failed("SshKeyPassphrase", "FetchAll"), phase: "RemoteFailed", remoteName: "origin" });

    expect(await screen.findByRole("dialog", { name: "SSH key passphrase" })).toBeInTheDocument();
  });

  it("stays quiet for other failures and for the background fetch", async () => {
    const { sshPrompt, emit } = watch(unknown);

    emit(failed("SshAgentFailure"));
    emit(failed("SshHostKey", "BackgroundFetch"));
    await Promise.resolve();

    expect(sshPrompt).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("opens nothing when no prompt is waiting", async () => {
    const { sshPrompt, emit } = watch(null);

    emit(failed("SshHostKey"));

    await waitFor(() => expect(sshPrompt).toHaveBeenCalled());
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
