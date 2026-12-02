import { useId, useState } from "react";
import { describedBy } from "../lib/ariaDescribedBy";
import { deriveRepoName } from "../lib/cloneNames";
import { BlockedReason } from "./primitives/BlockedReason";
import { DialogActions } from "./primitives/DialogActions";
import { Field } from "./primitives/Field";
import { FormDialog } from "./primitives/FormDialog";
import { InlineError } from "./primitives/InlineError";
import styles from "./PushBranchDialog.module.css";

/**
 * Add submodule (#1258), from the Submodules section's + and the palette: clones the URL into
 * the folder, as `git submodule add [-b branch]` does. The folder follows the URL (the
 * repository's name) until the user types one. A failure stays in the dialog with what was
 * typed; the caller closes it once the submodule is added.
 */
export function AddSubmoduleDialog({
  disabled,
  disabledReason,
  onAdd,
  onCancel,
}: {
  /** A repository operation is running: adding waits until it ends. */
  disabled: boolean;
  disabledReason: string | null;
  /** Resolves to `null` once added (the dialog closes), or to the failure, shown inline. */
  onAdd: (url: string, path: string, branch: string | null) => Promise<string | null>;
  onCancel: () => void;
}) {
  const reasonId = useId();
  const [url, setUrl] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  const [branch, setBranch] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const busyReason = disabled ? disabledReason : null;

  const path = folder ?? deriveRepoName(url);
  const values = { url: url.trim(), path: path.trim(), branch: branch.trim() };
  const missing = values.url === "" || values.path === "";
  const blocked = disabled || submitting || missing;
  const reason = busyReason ?? (missing ? "Enter the repository's URL and the folder to put it in." : null);
  const edited = (set: (value: string) => void) => (value: string) => {
    set(value);
    setError(null);
  };

  return (
    <FormDialog title="Add submodule" onCancel={onCancel}>
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (blocked) return;
          setSubmitting(true);
          void onAdd(values.url, values.path, values.branch === "" ? null : values.branch).then((failure) => {
            setSubmitting(false);
            setError(failure);
          });
        }}
      >
        <Field label="URL" hint="https://, ssh://, git@host:path, or a path relative to this repository's remote (../lib.git).">
          {(props) => (
            <input
              {...props}
              data-autofocus
              value={url}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => edited(setUrl)(event.target.value)}
            />
          )}
        </Field>
        <Field label="Folder" hint="Where it goes, from this repository's root, such as libs/core.">
          {(props) => (
            <input
              {...props}
              value={path}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => edited(setFolder)(event.target.value)}
            />
          )}
        </Field>
        <Field label="Branch" hint="Optional: the branch to check out and record in .gitmodules. Empty: the remote's default.">
          {(props) => (
            <input
              {...props}
              value={branch}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => edited(setBranch)(event.target.value)}
            />
          )}
        </Field>
        {error !== null && <InlineError message={error} onDismiss={() => setError(null)} />}
        <BlockedReason id={reasonId} reason={reason} />
        <DialogActions>
          <button
            type="submit"
            data-tone="primary"
            disabled={blocked}
            title={busyReason ?? undefined}
            aria-describedby={describedBy(reasonId, reason)}
          >
            Add submodule
          </button>
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
        </DialogActions>
      </form>
    </FormDialog>
  );
}
