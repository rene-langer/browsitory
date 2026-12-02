import { useEffect, useState } from "react";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";
import styles from "./EditStagedDialog.module.css";

type Loaded = { kind: "loading" } | { kind: "failed"; message: string } | { kind: "loaded"; original: string };

/**
 * "Edit staged version…" (#1261): the file's staged (index) text in a field; Save writes it as
 * the file's new staged version, one undo step, and the working tree keeps its own text. The save
 * names the text it started from, so a staged version changed meanwhile is refused, not lost.
 */
export function EditStagedDialog({
  path,
  read,
  save,
  onClose,
}: {
  path: string;
  read: (path: string) => Promise<string>;
  /** Resolves `true` once saved; `false` when it failed (the failure shows in the banner). */
  save: (path: string, expected: string, text: string) => Promise<boolean>;
  onClose: () => void;
}) {
  const [loaded, setLoaded] = useState<Loaded>({ kind: "loading" });
  const [text, setText] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let current = true;
    read(path).then(
      (staged) => {
        if (!current) return;
        setLoaded({ kind: "loaded", original: staged });
        setText(staged);
      },
      (error: unknown) => {
        if (current) setLoaded({ kind: "failed", message: error instanceof Error ? error.message : String(error) });
      },
    );
    return () => {
      current = false;
    };
  }, [path, read]);

  const onSave = async () => {
    if (loaded.kind !== "loaded") return;
    setSaving(true);
    const saved = await save(path, loaded.original, text);
    setSaving(false);
    if (saved) onClose();
  };

  return (
    <FormDialog
      title={`Edit staged version of ${path}`}
      description="Saved to the index only: the file in the working tree stays as it is."
      className={styles.dialog}
      onCancel={onClose}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void onSave();
        }}
      >
        {loaded.kind === "loading" && <p role="status">Reading the staged version…</p>}
        {loaded.kind === "failed" && (
          <p role="alert" className={styles.error}>
            {loaded.message}
          </p>
        )}
        {loaded.kind === "loaded" && (
          <textarea
            aria-label={`Staged version of ${path}`}
            className={styles.text}
            spellCheck={false}
            value={text}
            disabled={saving}
            onChange={(event) => setText(event.target.value)}
          />
        )}
        <DialogActions>
          {loaded.kind === "failed" ? (
            <button type="button" onClick={onClose}>
              Close
            </button>
          ) : (
            <>
              <button
                type="submit"
                data-tone="primary"
                disabled={loaded.kind !== "loaded" || saving || text === loaded.original}
              >
                Save to index
              </button>
              <button type="button" onClick={onClose}>
                Cancel
              </button>
            </>
          )}
        </DialogActions>
      </form>
    </FormDialog>
  );
}
