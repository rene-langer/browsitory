import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { RemoteAuthMode, RemoteInfo } from "../ipc/RepoClient";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";
import styles from "./BranchTree.module.css";
import { BlockedReason } from "./primitives/BlockedReason";
import { describedBy } from "../lib/ariaDescribedBy";

/**
 * Choose how a remote authenticates (HTTPS token or SSH agent) and save or forget its HTTPS
 * credential. Opened from a remote folder's menu in `BranchTree` or the palette's "Manage
 * credentials for <name>…" (via `AppState.dialog`). The fields start from `remote` when the
 * dialog mounts; the token is never held in React state and is cleared after every attempt.
 * `blockedReason` (`operationBlockers`) disables saving and forgetting while it applies: the
 * repository can become busy after the dialog opened (#561).
 *
 * "Forget HTTPS credential" shows when `onCheckHttpsCredential` says a credential is saved, and
 * asks again after a Forget (#1031). Until it answers, Forget is hidden. When it can't tell
 * (`null`, a failure, or no callback) the remote's mode decides, as below.
 */
export function RemoteCredentialsDialog({
  remote,
  onSetAuthMode,
  onSaveHttpsCredential,
  onForgetHttpsCredential,
  onCheckHttpsCredential,
  onClose,
  blockedReason = null,
}: {
  remote: RemoteInfo;
  onSetAuthMode: (remoteName: string, mode: RemoteAuthMode, username: string | null) => Promise<boolean>;
  onSaveHttpsCredential: (remoteName: string, username: string, token: string) => Promise<void>;
  onForgetHttpsCredential: (remoteName: string) => Promise<void>;
  /** Whether a credential is saved for the remote: `null` when that can't be told. */
  onCheckHttpsCredential?: (remoteName: string) => Promise<boolean | null>;
  onClose: () => void;
  /** Why repository operations are blocked now, or `null`. */
  blockedReason?: string | null;
}) {
  const [mode, setMode] = useState<RemoteAuthMode>(remote.authMode ?? "HttpsToken");
  const [username, setUsername] = useState(remote.authUsername ?? "");
  const accessTokenRef = useRef<HTMLInputElement>(null);
  const remoteName = remote.name;
  // The app saves an HTTPS credential only together with the HTTPS mode and its username, so a
  // remote without them has none it saved (#1014): the guess when the store can't say.
  const savedByMode = remote.authMode === "HttpsToken" && remote.authUsername !== null;
  // `undefined` while asking.
  const [storeSays, setStoreSays] = useState<boolean | null | undefined>(
    onCheckHttpsCredential === undefined ? null : undefined,
  );
  const checkRef = useRef(onCheckHttpsCredential);
  useEffect(() => {
    checkRef.current = onCheckHttpsCredential;
  });
  const askStore = useCallback(async () => {
    const check = checkRef.current;
    if (check === undefined) return null;
    try {
      return await check(remoteName);
    } catch {
      return null;
    }
  }, [remoteName]);
  useEffect(() => {
    let current = true;
    void askStore().then((answer) => {
      if (current) setStoreSays(answer);
    });
    return () => {
      current = false;
    };
  }, [askStore]);
  const credentialSaved = storeSays === undefined ? false : (storeSays ?? savedByMode);
  const blocked = blockedReason !== null;
  const blockedTitle = blockedReason ?? undefined;
  // The visible reason is the buttons' description (#748).
  const reasonId = useId();
  const reasonRef = describedBy(reasonId, blockedReason);

  return (
    <FormDialog title={`Credentials for ${remoteName}`} onCancel={onClose}>
      <form
        onSubmit={async (event) => {
          event.preventDefault();
          // Not an attempt: the typed token stays for when the repository is free again.
          if (blocked) return;
          const trimmedUsername = username.trim();
          const token = accessTokenRef.current?.value ?? "";
          try {
            if (mode === "SshAgent") {
              await onSetAuthMode(remoteName, "SshAgent", null);
              onClose();
            } else if (trimmedUsername !== "" && token !== "") {
              const configured = await onSetAuthMode(remoteName, "HttpsToken", trimmedUsername);
              if (configured) {
                await onSaveHttpsCredential(remoteName, trimmedUsername, token);
                onClose();
              }
            }
          } catch {
            // The application state owns remediation messages for failed credential operations.
          } finally {
            if (accessTokenRef.current !== null) accessTokenRef.current.value = "";
          }
        }}
      >
        <label className={styles.label}>
          Authentication for {remoteName}
          <select value={mode} onChange={(event) => setMode(event.target.value as RemoteAuthMode)}>
            <option value="HttpsToken">HTTPS token</option>
            <option value="SshAgent">SSH agent</option>
          </select>
        </label>
        {mode === "HttpsToken" ? (
          <>
            <label className={styles.label}>
              HTTPS username
              <input value={username} onChange={(event) => setUsername(event.target.value)} autoComplete="off" />
            </label>
            <label className={styles.label}>
              Access token
              <input ref={accessTokenRef} type="password" autoComplete="off" />
            </label>
            <BlockedReason id={reasonId} reason={blockedReason} />
            <DialogActions>
              <button type="submit" data-tone="primary" disabled={blocked} title={blockedTitle} aria-describedby={reasonRef}>
                Save HTTPS credential
              </button>
              {credentialSaved && (
                <button
                  type="button"
                  disabled={blocked}
                  title={blockedTitle}
                  aria-describedby={reasonRef}
                  onClick={() => {
                    if (blocked) return;
                    void Promise.resolve(onForgetHttpsCredential(remoteName))
                      .catch(() => undefined)
                      .then(askStore)
                      .then(setStoreSays);
                  }}
                >
                  Forget HTTPS credential
                </button>
              )}
              <button type="button" onClick={onClose}>
                Cancel
              </button>
            </DialogActions>
          </>
        ) : (
          <>
            <p className={styles.helperText}>
              Uses your system's SSH agent to authenticate — make sure one is running (for example via{" "}
              <code>ssh-add</code>) before fetching or pushing.
            </p>
            <BlockedReason id={reasonId} reason={blockedReason} />
            <DialogActions>
              <button type="submit" data-tone="primary" disabled={blocked} title={blockedTitle} aria-describedby={reasonRef}>
                Use SSH agent
              </button>
              <button type="button" onClick={onClose}>
                Cancel
              </button>
            </DialogActions>
          </>
        )}
      </form>
    </FormDialog>
  );
}
