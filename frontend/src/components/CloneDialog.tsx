import { useEffect, useRef, useState } from "react";
import type { CloneOutcome, RepoClient, SshPrompt, TransferProgress } from "../ipc/RepoClient";
import { CloneError } from "../ipc/RepoClient";
import { deriveRepoName, joinPath, looksLikeToken, splitHttpsUserName } from "../lib/cloneNames";
import { describeError } from "../lib/errorMessages";
import { progressThrottle, type ProgressThrottle } from "../lib/progressThrottle";
import { SSH_HOST_KEY, SSH_KEY_PASSPHRASE } from "../lib/transferSession";
import { SshPromptDialog } from "./SshPromptDialog";
import { FormDialog } from "./primitives/FormDialog";
import { InlineError } from "./primitives/InlineError";
import { DialogActions } from "./primitives/DialogActions";
import styles from "./CloneDialog.module.css";

type Progress = { phase: "Receiving"; current: number; total: number } | { phase: "Updating" } | null;

// https only: the backend refuses to send a token over plain http.
const isHttpsUrl = (url: string) => /^https:\/\//i.test(url.trim());

// `/…`, `\\…` (UNC) or a drive root like `C:\` / `C:/`; `~` and relative paths are not.
const isAbsolutePath = (path: string) => /^([/\\]|[A-Za-z]:[/\\])/.test(path);

function messageFor(error: CloneError, dest: string, branch: string, https: boolean): string | null {
  switch (error.kind) {
    case "Cancelled":
      return null;
    case "DestNotEmpty":
      return `${dest} already exists and isn't empty.`;
    case "BranchNotFound":
      return `Branch ${branch} not found on the remote.`;
    case "ShallowNeedsServer":
      return "Only a repository on a server can be cloned with part of its history. Choose Full for a local folder or a file:// URL.";
    case "InvalidUrl":
      return "Unsupported URL. Use https://, ssh://, git@host:path or a local path.";
    case "CredentialBearingUrl":
      return "Remove the password or token from the URL and put it in the token field.";
    case "MissingCredential":
      return https ? "This repository needs a username and token." : "Use an https:// URL to sign in with a token.";
    case "SshAgentFailure":
      return "SSH agent unavailable or has no matching key.";
    case "SshHostKey":
      return SSH_HOST_KEY;
    case "SshKeyPassphrase":
      return SSH_KEY_PASSPHRASE;
    default:
      return error.message;
  }
}

export function CloneDialog({
  client,
  onCloned,
  onCancel,
  onRunningChange,
}: {
  client: RepoClient;
  onCloned: (outcome: CloneOutcome, name: string) => void;
  onCancel: () => void;
  /** Lets the host refuse to dismiss the dialog while a clone is in flight. */
  onRunningChange?: (running: boolean) => void;
}) {
  const [url, setUrl] = useState("");
  const [parent, setParent] = useState("");
  const [name, setName] = useState("");
  const [nameEdited, setNameEdited] = useState(false);
  const [branch, setBranch] = useState("");
  const [recurseSubmodules, setRecurseSubmodules] = useState(true);
  // History (#1319): `null` is the full history, else `git clone --depth`'s commit count as typed.
  const [depth, setDepth] = useState<string | null>(null);
  const [singleBranch, setSingleBranch] = useState(false);
  const [httpsOpen, setHttpsOpen] = useState(false);
  const [username, setUsername] = useState("");
  const [token, setToken] = useState("");
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<Progress>(null);
  const [error, setError] = useState<string | null>(null);
  // What the built-in SSH needs answered after a failed clone (#1467).
  const [sshPrompt, setSshPrompt] = useState<SshPrompt | null>(null);
  const operationId = useRef<string | null>(null);
  // The progress shown at a bounded rate (#1496).
  const shownProgress = useRef<ProgressThrottle<TransferProgress> | null>(null);

  const parentTrimmed = parent.trim();
  const parentRelative = parentTrimmed !== "" && !isAbsolutePath(parentTrimmed);
  const dest = parentTrimmed !== "" && !parentRelative && name.trim() !== "" ? joinPath(parent.trim(), name.trim()) : "";
  const showHttps = isHttpsUrl(url);
  const depthCount = depth === null ? null : Number(depth);
  const depthValid = depthCount === null || (Number.isInteger(depthCount) && depthCount >= 1);

  useEffect(() => {
    const shown = progressThrottle<TransferProgress>(
      (event) => {
        if (event.phase === "Receiving") setProgress({ phase: "Receiving", current: event.current, total: event.total });
        else setProgress({ phase: "Updating" });
      },
      (event) => event.phase,
    );
    shownProgress.current = shown;
    const unsubscribe = client.subscribeTransferProgress((event) => {
      if (event.operationId !== operationId.current) return;
      if (event.phase === "Receiving" || event.phase === "Updating") shown.offer(event);
    });
    return () => {
      unsubscribe();
      shown.cancel();
    };
  }, [client]);

  const changeUrl = (value: string) => {
    setUrl(value);
    if (!nameEdited) setName(deriveRepoName(value));
  };

  const browse = () => {
    client.pickRepoFolder().then(
      (path) => {
        if (path !== null) setParent(path);
      },
      (err: unknown) => setError(`Couldn't open the folder picker: ${describeError(err).message}`),
    );
  };

  const submit = () => {
    // The backend refuses a user name in an https URL (#1052): it moves to the Username field.
    const split = splitHttpsUserName(url);
    let user = username.trim();
    // A token there (#1092) is taken out of the URL but never put on screen: refused instead.
    if (split !== null && user === "" && looksLikeToken(split.username)) {
      setUrl(split.url);
      setHttpsOpen(true);
      setError(
        "The URL's user name looks like an access token, so it was taken out of the URL. Enter your username, and the token in the Token field.",
      );
      return;
    }
    const id = crypto.randomUUID();
    operationId.current = id;
    setRunning(true);
    onRunningChange?.(true);
    shownProgress.current?.cancel();
    setProgress(null);
    setError(null);
    const trimmedBranch = branch.trim();
    if (split !== null) {
      setUrl(split.url);
      if (user === "") {
        user = split.username;
        setUsername(user);
      }
      setHttpsOpen(true);
    }
    const https = showHttps && user !== "" && token !== "" ? { username: user, token } : null;
    client
      .cloneRepo(id, {
        url: split?.url ?? url.trim(),
        dest,
        branch: trimmedBranch === "" ? null : trimmedBranch,
        recurseSubmodules,
        https,
        ...(depthCount !== null ? { depth: depthCount } : {}),
        ...(singleBranch ? { singleBranch: true } : {}),
      })
      .then((outcome) => onCloned(outcome, name.trim()))
      .catch((raw: unknown) => {
        const failure = raw instanceof CloneError ? raw : new CloneError("TransferFailed", String(raw));
        if (failure.kind === "MissingCredential" || failure.kind === "CredentialBearingUrl") setHttpsOpen(true);
        if (failure.kind === "SshHostKey" || failure.kind === "SshKeyPassphrase") {
          client.sshPrompt().then(setSshPrompt, () => {});
        }
        setError(messageFor(failure, dest, trimmedBranch, showHttps));
      })
      .finally(() => {
        operationId.current = null;
        setRunning(false);
        onRunningChange?.(false);
        shownProgress.current?.cancel();
        setProgress(null);
      });
  };

  return (
    <FormDialog title="Clone repository" onCancel={running ? () => {} : onCancel}>
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (!running && url.trim() !== "" && dest !== "" && depthValid) submit();
        }}
      >
        <label>
          Repository URL
          {/* eslint-disable-next-line jsx-a11y/no-autofocus -- the dialog just opened: focus its first field */}
          <input value={url} disabled={running} onChange={(e) => changeUrl(e.target.value)} autoFocus />
        </label>
        <div className={styles.row}>
          <label className={styles.grow}>
            Parent folder
            <input value={parent} disabled={running} onChange={(e) => setParent(e.target.value)} />
          </label>
          <button type="button" disabled={running} onClick={browse}>
            Browse…
          </button>
        </div>
        {parentRelative && <p className={styles.hint}>Use an absolute folder path, or Browse…</p>}
        <label>
          Folder name
          <input
            value={name}
            disabled={running}
            onChange={(e) => {
              setName(e.target.value);
              setNameEdited(true);
            }}
          />
        </label>
        {dest !== "" && <p className={styles.dest}>{dest}</p>}
        <label>
          Branch (optional)
          <input value={branch} disabled={running} onChange={(e) => setBranch(e.target.value)} />
        </label>
        <fieldset className={styles.history}>
          <legend>History</legend>
          <label className={styles.check}>
            <input
              type="radio"
              name="clone-history"
              checked={depth === null}
              disabled={running}
              onChange={() => setDepth(null)}
            />
            Full
          </label>
          <label className={styles.check}>
            <input
              type="radio"
              name="clone-history"
              checked={depth !== null}
              disabled={running}
              onChange={() => {
                setDepth("1");
                // As `git clone --depth`, which fetches one branch unless told otherwise.
                setSingleBranch(true);
              }}
            />
            Only the latest
          </label>
          {depth !== null && (
            <label className={styles.depth}>
              <input
                type="number"
                min={1}
                aria-label="Number of commits"
                value={depth}
                disabled={running}
                onChange={(e) => setDepth(e.target.value)}
              />
              commits
            </label>
          )}
        </fieldset>
        <label className={styles.check}>
          <input
            type="checkbox"
            checked={singleBranch}
            disabled={running}
            onChange={(e) => setSingleBranch(e.target.checked)}
          />
          Only this branch
        </label>
        {depth !== null && (
          <p className={styles.hint}>Fetch more history or the full history later from the commit graph.</p>
        )}
        <label className={styles.check}>
          <input
            type="checkbox"
            checked={recurseSubmodules}
            disabled={running}
            onChange={(e) => setRecurseSubmodules(e.target.checked)}
          />
          Include submodules
        </label>
        {showHttps && (
          <section className={styles.https}>
            <button type="button" aria-expanded={httpsOpen} onClick={() => setHttpsOpen((open) => !open)}>
              HTTPS credentials (optional)
            </button>
            {httpsOpen && (
              <>
                <label>
                  Username
                  <input value={username} disabled={running} onChange={(e) => setUsername(e.target.value)} autoComplete="off" />
                </label>
                <label>
                  Token
                  <input type="password" value={token} disabled={running} onChange={(e) => setToken(e.target.value)} autoComplete="off" />
                </label>
                <p className={styles.hint}>Saved to your system keychain only if the clone succeeds.</p>
              </>
            )}
          </section>
        )}
        {error !== null && <InlineError message={error} onDismiss={() => setError(null)} />}
        {running && (
          <p className={styles.progress} aria-live="polite">
            {progress?.phase === "Updating"
              ? "Checking out…"
              : progress?.phase === "Receiving" && progress.total > 0
                ? `Receiving objects ${progress.current}/${progress.total}`
                : "Connecting…"}
          </p>
        )}
        <DialogActions>
          {running ? (
            <button type="button" onClick={() => operationId.current !== null && void client.cancelClone(operationId.current)}>
              Cancel clone
            </button>
          ) : (
            <>
              <button type="submit" data-tone="primary" disabled={url.trim() === "" || dest === "" || !depthValid}>
                Clone
              </button>
              <button type="button" onClick={onCancel}>
                Cancel
              </button>
            </>
          )}
        </DialogActions>
      </form>
      {sshPrompt !== null && (
        <SshPromptDialog
          prompt={sshPrompt}
          onAcceptHostKey={(host, port, fingerprint) => client.acceptSshHostKey(host, port, fingerprint)}
          onUnlock={(key, passphrase) => client.unlockSshKey(key, passphrase)}
          onClose={() => setSshPrompt(null)}
        />
      )}
    </FormDialog>
  );
}
