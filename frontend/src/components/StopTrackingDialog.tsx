import { useId, useState } from "react";
import type { IgnoreFile, StopTrackingIgnore } from "../ipc/RepoClient";
import { describedBy } from "../lib/ariaDescribedBy";
import { escapeIgnorePattern } from "../lib/ignorePattern";
import { BlockedReason } from "./primitives/BlockedReason";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";
import styles from "./StopTrackingDialog.module.css";

/** A path "Stop tracking…" takes out of the index: a file, or a folder with everything in it. */
export interface StopTrackingTarget {
  path: string;
  folder: boolean;
}

/** `path` without a trailing `/`, as git names a folder in the index. */
const bare = (path: string) => path.replace(/\/+$/, "");

/** The pattern "Ignore file" / "Ignore folder" writes for `target` (#1168). */
function ignorePattern(target: StopTrackingTarget): string {
  const path = escapeIgnorePattern(bare(target.path));
  return target.folder ? `/${path}/` : `/${path}`;
}

const AFTER =
  "stay on disk, but the commit that records this deletes them for everyone else when they pull it. " +
  "Undo tracks them again.";

/**
 * "Stop tracking…" (#1394), `git rm --cached -r`: names what leaves the index, says it stays on
 * disk and goes for everyone who pulls the commit, and adds the same patterns as "Ignore file"
 * to `.gitignore` or `.git/info/exclude` unless "Also ignore" is turned off.
 */
export function StopTrackingDialog({
  targets,
  onConfirm,
  onCancel,
  blockedReason = null,
}: {
  targets: StopTrackingTarget[];
  onConfirm: (paths: string[], ignore: StopTrackingIgnore | null) => void;
  onCancel: () => void;
  /** Why repository actions can't run now, or `null`. */
  blockedReason?: string | null;
}) {
  const reasonId = useId();
  const [ignore, setIgnore] = useState(true);
  const [file, setFile] = useState<IgnoreFile>("Shared");
  const [only] = targets;
  const single = targets.length === 1 && only !== undefined;
  const name = single ? (only.folder ? `${bare(only.path)}/` : only.path) : `${targets.length} files`;
  const message = !single
    ? `These ${targets.length} files ${AFTER}`
    : only.folder
      ? `The folder ${name} and everything in it ${AFTER}`
      : `${name} stays on disk, but the commit that records this deletes it for everyone else when they pull it. ` +
        "Undo tracks it again.";
  const them = single && !only.folder ? "it" : "them";
  const radioName = useId();
  return (
    <FormDialog title={`Stop tracking ${name}`} onCancel={onCancel}>
      <form
        className={styles.body}
        onSubmit={(event) => {
          event.preventDefault();
          if (blockedReason !== null) return;
          onConfirm(
            targets.map((target) => bare(target.path)),
            ignore ? { file, patterns: targets.map(ignorePattern) } : null,
          );
        }}
      >
        <p className={styles.message}>{message}</p>
        {!single && (
          <ul aria-label="Files to stop tracking" className={styles.fileList}>
            {targets.map((target) => (
              <li key={target.path}>{target.path}</li>
            ))}
          </ul>
        )}
        <label className={styles.check}>
          <input type="checkbox" checked={ignore} onChange={(event) => setIgnore(event.target.checked)} />
          {`Also ignore ${them}`}
        </label>
        <fieldset className={styles.where} disabled={!ignore}>
          <legend>Ignore in</legend>
          <label className={styles.check}>
            <input
              type="radio"
              name={radioName}
              checked={file === "Shared"}
              onChange={() => setFile("Shared")}
            />
            .gitignore (shared)
          </label>
          <label className={styles.check}>
            <input type="radio" name={radioName} checked={file === "Local"} onChange={() => setFile("Local")} />
            This computer only (.git/info/exclude)
          </label>
        </fieldset>
        <BlockedReason id={reasonId} reason={blockedReason} />
        <DialogActions>
          <button
            type="submit"
            data-tone="primary"
            disabled={blockedReason !== null}
            title={blockedReason ?? undefined}
            aria-describedby={describedBy(reasonId, blockedReason)}
          >
            Stop tracking
          </button>
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
        </DialogActions>
      </form>
    </FormDialog>
  );
}
