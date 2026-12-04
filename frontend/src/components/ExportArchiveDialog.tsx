import { useEffect, useState } from "react";
import { toRepoError, type ArchiveFormat, type ArchiveOutcome, type ArchiveProgress, type RepoClient } from "../ipc/RepoClient";
import { describeError, type DescribedError } from "../lib/errorMessages";
import { repoNameOf } from "../lib/repoName";
import { DialogActions } from "./primitives/DialogActions";
import { Field } from "./primitives/Field";
import { FormDialog } from "./primitives/FormDialog";
import { InlineError } from "./primitives/InlineError";
import styles from "./PushBranchDialog.module.css";

const EXTENSIONS: Record<ArchiveFormat, string> = { Zip: "zip", TarGz: "tar.gz" };

const UNSAFE_FOLDER = "Enter a folder name inside the archive, or leave it empty.";

/** `name` as one file name part: its folders (`release/1.0`) as dashes. */
function namePart(name: string): string {
  return name.replace(/[\\/:]+/g, "-");
}

/**
 * The folder every path goes in, trimmed with a trailing `/`, `""` for none, or `null` when it
 * would leave the archive (`..`, an absolute or drive path).
 */
function prefixOf(input: string): string | null {
  const trimmed = input.trim();
  if (trimmed === "") return "";
  if (/^[\\/]/.test(trimmed) || /^[A-Za-z]:/.test(trimmed) || trimmed.includes("\\")) return null;
  const parts = trimmed.split("/").filter((part) => part !== "");
  if (parts.length === 0 || parts.some((part) => part === "." || part === "..")) return null;
  return `${parts.join("/")}/`;
}

/**
 * "Export as archive…" (#1303): a commit's tree, or one of its folders, as a `.zip` or
 * `.tar.gz`, like `git archive`. The format and the folder the files go in are chosen here; the
 * host's save dialog then asks where to write it (and before replacing a file). While the
 * archive is written the dialog shows its progress and can't be cancelled; it reports the archive
 * written through `onExported`.
 */
export function ExportArchiveDialog({
  repoPath,
  client,
  commitId,
  label,
  folder,
  onExported,
  onCancel,
}: {
  repoPath: string;
  client: RepoClient;
  commitId: string;
  /** A tag's name, for the names offered; `null` for a commit, named by its short id. */
  label: string | null;
  /** One folder of the commit; `null` for the whole tree. */
  folder: string | null;
  onExported: (outcome: ArchiveOutcome) => void;
  onCancel: () => void;
}) {
  const shortId = commitId.slice(0, 7);
  const base = `${namePart(repoNameOf(repoPath))}-${namePart(label ?? shortId)}`;
  const [format, setFormat] = useState<ArchiveFormat>("Zip");
  const [prefixInput, setPrefixInput] = useState(`${base}/`);
  const [running, setRunning] = useState<{ operationId: string; progress: ArchiveProgress | null } | null>(null);
  const [error, setError] = useState<DescribedError | null>(null);
  const operationId = running?.operationId ?? null;

  useEffect(() => {
    if (operationId === null) return;
    return client.subscribeArchiveProgress((progress) => {
      if (progress.operationId !== operationId) return;
      setRunning((current) => (current?.operationId === operationId ? { operationId, progress } : current));
    });
  }, [client, operationId]);

  const prefix = prefixOf(prefixInput);
  const folderName = folder === null ? null : folder.split("/").filter((part) => part !== "").pop() ?? null;
  const suggestedName = `${base}${folderName === null ? "" : `-${namePart(folderName)}`}.${EXTENSIONS[format]}`;
  // An unsafe folder says why at its field.
  const blocked = running !== null || prefix === null;

  const start = () => {
    if (blocked) return;
    const id = crypto.randomUUID();
    setError(null);
    setRunning({ operationId: id, progress: null });
    client
      .exportArchive(repoPath, { operationId: id, commitId, folder, prefix, format, suggestedName })
      .then(
        (outcome) => {
          setRunning(null);
          if (outcome !== null) onExported(outcome);
        },
        (err: unknown) => {
          setRunning(null);
          setError(describeError(toRepoError(err)));
        },
      );
  };

  const subject =
    folder !== null ? (
      <>
        Folder <code>{folder}</code> of commit <code>{shortId}</code>
      </>
    ) : label !== null ? (
      <>
        Tag <code>{label}</code>
      </>
    ) : (
      <>
        Commit <code>{shortId}</code>
      </>
    );
  const progress = running?.progress ?? null;

  return (
    <FormDialog title="Export as archive" description={subject} onCancel={running === null ? onCancel : () => {}}>
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          start();
        }}
      >
        <fieldset className={styles.choices} disabled={running !== null}>
          <legend className={styles.legend}>Format</legend>
          <label className={styles.checkbox}>
            <input type="radio" name="archive-format" checked={format === "Zip"} onChange={() => setFormat("Zip")} />
            Zip (.zip)
          </label>
          <label className={styles.checkbox}>
            <input type="radio" name="archive-format" checked={format === "TarGz"} onChange={() => setFormat("TarGz")} />
            Gzipped tar (.tar.gz)
          </label>
        </fieldset>
        <Field
          label="Folder in the archive"
          hint="Every file goes in this folder. Leave it empty to put the files at the top."
          error={prefix === null ? UNSAFE_FOLDER : null}
        >
          {(props) => (
            <input
              {...props}
              value={prefixInput}
              disabled={running !== null}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setPrefixInput(event.target.value)}
            />
          )}
        </Field>
        {running !== null && (
          <div role="status">
            {progress === null ? (
              <p className={styles.message}>Choose where to save the archive…</p>
            ) : (
              <>
                <p className={styles.message}>
                  Writing {progress.done} of {progress.total} files…
                </p>
                <progress aria-label="Export progress" value={progress.done} max={Math.max(progress.total, 1)} />
              </>
            )}
          </div>
        )}
        {error !== null && <InlineError message={error.message} hint={error.hint} onDismiss={() => setError(null)} />}
        <DialogActions>
          <button type="submit" data-tone="primary" disabled={blocked}>
            Export…
          </button>
          <button type="button" onClick={onCancel} disabled={running !== null}>
            Cancel
          </button>
        </DialogActions>
      </form>
    </FormDialog>
  );
}
