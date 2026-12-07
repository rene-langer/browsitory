import { useEffect, useRef, useState, useId } from "react";
import type { FastForwardMode, MergeOptions, MergePreview } from "../ipc/RepoClient";
import { describedBy } from "../lib/ariaDescribedBy";
import { BlockedReason } from "./primitives/BlockedReason";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";
import styles from "./MergeDialog.module.css";

const FAST_FORWARD_CHOICES: Array<{ mode: FastForwardMode; label: string }> = [
  { mode: "Allow", label: "Fast-forward if possible" },
  { mode: "Never", label: "Always create a merge commit" },
  { mode: "Only", label: "Fast-forward only" },
];

const FALLBACK: MergeOptions = { fastForward: "Allow", squash: false };

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

type PreviewState = { kind: "loading" } | { kind: "failed" } | { kind: "loaded"; preview: MergePreview };

/**
 * What the merge brings in (#1346): the incoming commits, the changed files (collapsible) and
 * the files expected to conflict, or why a part couldn't be checked. Never blocks Merge.
 */
function MergePreviewSummary({
  state,
  branchName,
  squash,
}: {
  state: PreviewState;
  branchName: string;
  squash: boolean;
}) {
  const headingId = useId();
  let body;
  if (state.kind === "loading") {
    body = <p className={styles.previewLine}>Checking…</p>;
  } else if (state.kind === "failed") {
    body = <p className={styles.previewLine}>Couldn&apos;t check what this merge brings in.</p>;
  } else {
    body = <PreviewLines preview={state.preview} branchName={branchName} squash={squash} />;
  }
  return (
    <section className={styles.preview} aria-labelledby={headingId} aria-live="polite">
      {/* Not a heading: the dialog's title is its only one. */}
      <p id={headingId} className={styles.previewHeading}>
        What this merge brings in
      </p>
      {body}
    </section>
  );
}

function PreviewLines({
  preview,
  branchName,
  squash,
}: {
  preview: MergePreview;
  branchName: string;
  squash: boolean;
}) {
  if (preview.upToDate) {
    return <p className={styles.previewLine}>Up to date, nothing to merge</p>;
  }
  const commits =
    preview.incoming === null
      ? `Commits from ${branchName}: couldn't check in time`
      : `${plural(preview.incoming, "commit", "commits")} from ${branchName}` +
        (preview.fastForward ? ", can fast-forward" : "");
  const drivers = (preview.conflicts ?? []).filter((conflict) => conflict.mergeDriver !== null);
  return (
    <>
      <p className={styles.previewLine}>{commits}</p>
      {preview.files === null ? (
        <p className={styles.previewLine}>Changed files: couldn&apos;t check in time</p>
      ) : (
        <FileSummary files={preview.files} squash={squash} />
      )}
      {preview.refusal !== null ? (
        <p className={styles.previewLine}>The merge would be refused: {preview.refusal}</p>
      ) : preview.conflicts === null ? (
        <p className={styles.previewLine}>Conflicts: couldn&apos;t check in time</p>
      ) : preview.conflicts.length === 0 ? (
        <p className={styles.previewLine}>No conflicts expected</p>
      ) : (
        <p className={styles.previewLine}>
          {`${plural(preview.conflicts.length, "file", "files")} will conflict: ` +
            preview.conflicts.map((conflict) => conflict.path).join(", ")}
        </p>
      )}
      {preview.refusal === null &&
        drivers.map((conflict) => (
          <p key={conflict.path} className={styles.hint}>
            {`${conflict.path} uses the merge driver ${conflict.mergeDriver}, which Browsitory doesn't run: you resolve it.`}
          </p>
        ))}
    </>
  );
}

function FileSummary({ files, squash }: { files: MergePreview["files"] & object; squash: boolean }) {
  const listId = useId();
  const insertions = files.reduce((sum, file) => sum + file.insertions, 0);
  const deletions = files.reduce((sum, file) => sum + file.deletions, 0);
  const summary =
    `${plural(files.length, "file", "files")} changed, +${insertions} −${deletions}` +
    (squash ? ", staged, not committed" : "");
  return (
    <>
      <p className={styles.previewLine}>{summary}</p>
      {files.length > 0 && (
        <details className={styles.files}>
          <summary>Show files</summary>
          <ul id={listId} aria-label="Changed files" className={styles.fileList}>
            {files.map((file) => (
              <li key={file.path}>
                <span className={styles.filePath}>{file.path}</span>{" "}
                <span className={styles.fileStats}>
                  {file.binary ? "binary" : `+${file.insertions} −${file.deletions}`}
                </span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </>
  );
}

/**
 * "Merge into current branch…": how to merge `branchName` into the current branch. Preselects
 * `loadOptions()` (the choice remembered for this repo, else `merge.ff`); Merge stays disabled
 * until it resolves. Squash ignores the fast-forward choice, so the radios are disabled then and
 * the hint under Squash says so (#1018).
 * `blockedReason` (`operationBlockers`) disables Merge while it applies: the repository can
 * become busy after the dialog opened (#514).
 * `loadPreview` (#1346) is read once per branch; its answer shows above the choices.
 */
export function MergeDialog({
  branchName,
  currentBranchName,
  loadOptions,
  loadPreview,
  onMerge,
  onCancel,
  blockedReason = null,
}: {
  branchName: string;
  currentBranchName: string;
  loadOptions: () => Promise<MergeOptions>;
  /** What the merge would bring in; without it the dialog shows no preview. */
  loadPreview?: () => Promise<MergePreview>;
  onMerge: (options: MergeOptions) => void;
  onCancel: () => void;
  /** Why repository operations are blocked now, or `null`. */
  blockedReason?: string | null;
}) {
  // The visible reason the submit button is disabled is its description (#664).
  const reasonId = useId();
  const squashHintId = useId();
  const [options, setOptions] = useState<MergeOptions | null>(null);
  const [preview, setPreview] = useState<PreviewState>({ kind: "loading" });
  // The caller may pass a new function on every render; the preview is read once per branch.
  const loadPreviewRef = useRef(loadPreview);
  const hasPreview = loadPreview !== undefined;

  useEffect(() => {
    loadPreviewRef.current = loadPreview;
  });

  useEffect(() => {
    const load = loadPreviewRef.current;
    if (load === undefined) return;
    let ignore = false;
    setPreview({ kind: "loading" });
    load().then(
      (loaded) => {
        if (!ignore) setPreview({ kind: "loaded", preview: loaded });
      },
      () => {
        if (!ignore) setPreview({ kind: "failed" });
      },
    );
    return () => {
      ignore = true;
    };
  }, [branchName]);

  useEffect(() => {
    let ignore = false;
    loadOptions().then(
      (loaded) => {
        if (!ignore) setOptions(loaded);
      },
      () => {
        if (!ignore) setOptions(FALLBACK);
      },
    );
    return () => {
      ignore = true;
    };
  }, [loadOptions]);

  const current = options ?? FALLBACK;

  return (
    <FormDialog title={`Merge ${branchName} into ${currentBranchName}`} onCancel={onCancel}>
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (options !== null && blockedReason === null) onMerge(options);
        }}
      >
        {hasPreview && <MergePreviewSummary state={preview} branchName={branchName} squash={current.squash} />}
        <fieldset className={styles.choices} disabled={options === null || current.squash}>
          <legend>How to merge</legend>
          {FAST_FORWARD_CHOICES.map((choice) => (
            <label key={choice.mode} className={styles.choice}>
              <input
                type="radio"
                name="fast-forward"
                value={choice.mode}
                checked={current.fastForward === choice.mode}
                onChange={() => setOptions({ ...current, fastForward: choice.mode })}
              />
              {choice.label}
            </label>
          ))}
        </fieldset>
        {/* The hint sits right under its checkbox, indented to its text (#1018). */}
        <div className={styles.squash}>
          <label className={styles.choice}>
            <input
              type="checkbox"
              checked={current.squash}
              disabled={options === null}
              aria-describedby={squashHintId}
              onChange={(event) => setOptions({ ...current, squash: event.target.checked })}
            />
            Squash
          </label>
          <p id={squashHintId} className={styles.hint}>
            Stages the combined changes; you write the commit. The choices above don&apos;t apply.
          </p>
        </div>
        <BlockedReason id={reasonId} reason={blockedReason} />
        <DialogActions>
          <button
            type="submit"
            data-tone="primary"
            disabled={options === null || blockedReason !== null}
            title={blockedReason ?? undefined}
            aria-describedby={describedBy(reasonId, blockedReason)}
          >
            Merge
          </button>
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
        </DialogActions>
      </form>
    </FormDialog>
  );
}
