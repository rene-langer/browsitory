import { useEffect, useState } from "react";
import type { RepoClient, SshPrompt, TransferProgress } from "../ipc/RepoClient";
import { ConfirmDialog } from "./primitives/ConfirmDialog";
import { DialogActions } from "./primitives/DialogActions";
import { Field } from "./primitives/Field";
import { FormDialog } from "./primitives/FormDialog";
import { InlineError } from "./primitives/InlineError";
import styles from "./PushBranchDialog.module.css";

function hostName(host: string, port: number): string {
  return port === 22 ? host : `${host}:${port}`;
}

function failureText(failure: unknown): string {
  return failure instanceof Error ? failure.message : String(failure);
}

/**
 * What the built-in SSH transport needs answered (#1467): trust an unknown host key (written to
 * `~/.ssh/known_hosts` as OpenSSH does), a loud refusal of a changed one, or a key file's
 * passphrase for the next connection. The user retries the transfer afterwards.
 */
export function SshPromptDialog({
  prompt,
  onAcceptHostKey,
  onUnlock,
  onClose,
}: {
  prompt: SshPrompt;
  onAcceptHostKey: (host: string, port: number, fingerprint: string) => Promise<void>;
  onUnlock: (key: string, passphrase: string) => Promise<void>;
  onClose: () => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [passphrase, setPassphrase] = useState("");

  if (prompt.kind === "UnknownHostKey") {
    const name = hostName(prompt.host, prompt.port);
    return (
      <ConfirmDialog
        title="Unknown SSH host"
        message={
          <>
            <p>
              Browsitory hasn't connected to <strong>{name}</strong> before: no known_hosts file lists it. Its {prompt.keyType} host
              key has this fingerprint:
            </p>
            <p>
              <code>{prompt.fingerprint}</code>
            </p>
            <p>
              Trust it only if it matches the fingerprint the server's owner publishes. Trusting adds it to your
              ~/.ssh/known_hosts, as OpenSSH does; then try again.
            </p>
            {error !== null && <InlineError message={error} onDismiss={() => setError(null)} />}
          </>
        }
        confirmLabel="Trust host"
        confirmDisabled={busy}
        onConfirm={() => {
          setBusy(true);
          onAcceptHostKey(prompt.host, prompt.port, prompt.fingerprint).then(onClose, (failure: unknown) => {
            setBusy(false);
            setError(`Couldn't trust the host: ${failureText(failure)}`);
          });
        }}
        onCancel={onClose}
      />
    );
  }

  if (prompt.kind === "ChangedHostKey") {
    const name = hostName(prompt.host, prompt.port);
    return (
      <ConfirmDialog
        title="SSH host key changed"
        message={
          <>
            <p role="alert">
              <strong>
                The host key of {name} isn't the one recorded in {prompt.knownHosts} (line {prompt.line}). Someone could be
                intercepting the connection (an attack), or the server's key was replaced. Browsitory refused to connect.
              </strong>
            </p>
            <p>
              The server now shows this {prompt.keyType} key: <code>{prompt.fingerprint}</code>
            </p>
            <p>
              If the server's owner confirms the new key, remove line {prompt.line} from {prompt.knownHosts} and try again.
            </p>
          </>
        }
        confirmLabel=""
        hideConfirm
        cancelLabel="Close"
        onConfirm={onClose}
        onCancel={onClose}
      />
    );
  }

  return (
    <FormDialog title="SSH key passphrase" description={<span title={prompt.key}>{prompt.key}</span>} onCancel={onClose}>
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (busy || passphrase === "") return;
          setBusy(true);
          onUnlock(prompt.key, passphrase).then(onClose, (failure: unknown) => {
            setBusy(false);
            setError(`Couldn't hand over the passphrase: ${failureText(failure)}`);
          });
        }}
      >
        <p className={styles.message}>
          {prompt.again
            ? "The passphrase given for this key didn't work, or the server refused the key. Enter it again."
            : "This key is protected by a passphrase."}{" "}
          Browsitory uses it for the next connection only and doesn't store it; try again after unlocking. To keep keys
          unlocked, load them into your SSH agent (ssh-add).
        </p>
        <Field label="Passphrase">
          {(props) => (
            <input
              {...props}
              data-autofocus
              type="password"
              autoComplete="off"
              spellCheck={false}
              value={passphrase}
              onChange={(event) => {
                setPassphrase(event.target.value);
                setError(null);
              }}
            />
          )}
        </Field>
        {error !== null && <InlineError message={error} onDismiss={() => setError(null)} />}
        <DialogActions>
          <button type="submit" data-tone="primary" disabled={busy || passphrase === ""}>
            Unlock
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </DialogActions>
      </form>
    </FormDialog>
  );
}

const PROMPTING_KINDS = new Set(["SshHostKey", "SshKeyPassphrase"]);

function leftAPrompt(progress: TransferProgress): boolean {
  return (
    (progress.phase === "Failed" || progress.phase === "RemoteFailed") &&
    progress.operation !== "BackgroundFetch" &&
    progress.errorKind !== null &&
    PROMPTING_KINDS.has(progress.errorKind)
  );
}

/**
 * Opens [`SshPromptDialog`] whenever a transfer the user started fails on the built-in SSH's
 * host key or key passphrase: for every repository tab and the clone dialog alike.
 */
export function SshPromptWatcher({ client }: { client: RepoClient }) {
  const [prompt, setPrompt] = useState<SshPrompt | null>(null);

  useEffect(() => {
    let live = true;
    const unsubscribe = client.subscribeTransferProgress((progress) => {
      if (!leftAPrompt(progress)) return;
      client.sshPrompt().then(
        (next) => {
          if (live && next !== null) setPrompt(next);
        },
        () => {},
      );
    });
    return () => {
      live = false;
      unsubscribe();
    };
  }, [client]);

  if (prompt === null) return null;
  return (
    <SshPromptDialog
      // A new prompt starts with an empty field.
      key={JSON.stringify(prompt)}
      prompt={prompt}
      onAcceptHostKey={(host, port, fingerprint) => client.acceptSshHostKey(host, port, fingerprint)}
      onUnlock={(key, passphrase) => client.unlockSshKey(key, passphrase)}
      onClose={() => setPrompt(null)}
    />
  );
}
