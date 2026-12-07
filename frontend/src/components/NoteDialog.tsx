import { useEffect, useId, useState } from "react";
import type { EditableNote } from "../ipc/RepoClient";
import { Field } from "./primitives/Field";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";
import { InlineError } from "./primitives/InlineError";
import styles from "./PushBranchDialog.module.css";
import { BlockedReason } from "./primitives/BlockedReason";
import { describedBy } from "../lib/ariaDescribedBy";

/**
 * "Add or edit note…" of a commit (#1352): the note in the notes ref Browsitory writes
 * (`core.notesRef`, else `refs/notes/commits`), as a multi-line message like Reword…. Save writes
 * it as `git notes add -f` does (the backend cleans it up; an empty note removes it); Remove
 * note… asks first.
 */
export function NoteDialog({
  shortId,
  loadNote,
  disabled,
  disabledReason,
  onSave,
  onRemove,
  onCancel,
}: {
  shortId: string;
  /** The commit's note, to start from. */
  loadNote: () => Promise<EditableNote>;
  /** A repository operation is running: saving is blocked until it ends. */
  disabled: boolean;
  disabledReason: string | null;
  /** Called with the text as typed. */
  onSave: (message: string) => void;
  onRemove: () => void;
  onCancel: () => void;
}) {
  const reasonId = useId();
  const busyReason = disabled ? disabledReason : null;
  const [note, setNote] = useState<EditableNote | null>(null);
  const [message, setMessage] = useState("");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);

  useEffect(() => {
    let ignore = false;
    loadNote().then(
      (loaded) => {
        if (ignore) return;
        setNote(loaded);
        setMessage(loaded.message ?? "");
      },
      (error: unknown) => {
        if (!ignore) setLoadError(error instanceof Error ? error.message : String(error));
      },
    );
    return () => {
      ignore = true;
    };
  }, [loadNote]);

  const existing = note?.message ?? null;
  const unchanged = message.trimEnd() === (existing ?? "").trimEnd();
  // Without a note, a blank one would change nothing.
  const blocked = disabled || note === null || unchanged || (existing === null && message.trim() === "");
  const title = note === null ? `Note on ${shortId}` : existing === null ? `Add note to ${shortId}` : `Edit note on ${shortId}`;

  return (
    <FormDialog
      title={title}
      description={
        note === null
          ? "Loading the note…"
          : `Saved in ${note.notesRef}. An empty note removes it. Notes are pushed only when you push them.`
      }
      onCancel={onCancel}
    >
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (!blocked) onSave(message);
        }}
      >
        <Field label="Note">
          {(props) => (
            <textarea
              {...props}
              data-autofocus
              rows={8}
              value={message}
              // Read-only, not disabled, while loading: the dialog focuses it when it opens.
              readOnly={note === null}
              spellCheck
              onChange={(event) => setMessage(event.target.value)}
            />
          )}
        </Field>
        {loadError !== null && <InlineError message={loadError} onDismiss={() => setLoadError(null)} />}
        <BlockedReason id={reasonId} reason={busyReason} />
        {confirmRemove && (
          <div role="group" aria-label="Remove note">
            <p>Remove the note on {shortId}? Undo can bring it back.</p>
            <DialogActions>
              <button type="button" data-tone="danger" disabled={disabled} onClick={onRemove}>
                Remove note
              </button>
              <button type="button" onClick={() => setConfirmRemove(false)}>
                Keep note
              </button>
            </DialogActions>
          </div>
        )}
        <DialogActions>
          <button
            type="submit"
            data-tone="primary"
            disabled={blocked}
            title={busyReason ?? undefined}
            aria-describedby={describedBy(reasonId, busyReason)}
          >
            Save
          </button>
          {existing !== null && (
            <button
              type="button"
              disabled={disabled}
              title={busyReason ?? undefined}
              aria-describedby={describedBy(reasonId, busyReason)}
              onClick={() => setConfirmRemove(true)}
            >
              Remove note…
            </button>
          )}
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
        </DialogActions>
      </form>
    </FormDialog>
  );
}
