import { useEffect, useId, useState } from "react";
import type { BranchCleanup } from "../ipc/RepoClient";
import { describedBy } from "../lib/ariaDescribedBy";
import { shortRefName } from "../lib/shortRefName";
import { BlockedReason } from "./primitives/BlockedReason";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";
import { InlineError } from "./primitives/InlineError";
import styles from "./CleanUpBranchesDialog.module.css";

function errorText(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) return String(error.message);
  return String(error);
}

/** Checked at first: every merged branch, and a gone one only when deleting it loses no commit. */
function initiallyChecked(cleanup: BranchCleanup): Set<string> {
  return new Set([...cleanup.merged, ...cleanup.gone.filter((branch) => branch.commitsOnly === 0).map((branch) => branch.name)]);
}

/**
 * Clean up branches (#1318): the local branches merged into the default branch (or another target
 * picked), as `git branch --merged`, and those whose upstream is gone, as `[gone]` in
 * `git branch -vv`, each with a checkbox. The backend leaves out the current branch, branches
 * other worktrees use, the default branch and the target. Delete removes the checked ones in one
 * step, which one Undo brings back.
 */
export function CleanUpBranchesDialog({
  onLoad,
  onDelete,
  blockedReason,
  onCancel,
}: {
  /** The candidates against `target` (a full ref name; null: the default branch). */
  onLoad: (target: string | null) => Promise<BranchCleanup>;
  /** Deletes the checked branches; the dialog's owner closes it. */
  onDelete: (names: string[]) => void;
  /** Why nothing can be deleted now (an operation runs), `null` when it can. */
  blockedReason: string | null;
  onCancel: () => void;
}) {
  const reasonId = useId();
  const idPrefix = useId();
  const [requested, setRequested] = useState<string | null>(null);
  const [cleanup, setCleanup] = useState<BranchCleanup | null>(null);
  const [checked, setChecked] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    onLoad(requested).then(
      (loaded) => {
        if (!current) return;
        setCleanup(loaded);
        setChecked(initiallyChecked(loaded));
      },
      (failure: unknown) => {
        if (current) setError(`Couldn't list the branches: ${errorText(failure)}`);
      },
    );
    return () => {
      current = false;
    };
    // Only a newly picked target reads again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requested]);

  const pickTarget = (target: string) => {
    setCleanup(null);
    setError(null);
    setRequested(target);
  };
  const toggle = (name: string) =>
    setChecked((prev) => {
      const next = new Set(prev);
      if (!next.delete(name)) next.add(name);
      return next;
    });

  const candidates = cleanup === null ? [] : [...cleanup.merged, ...cleanup.gone.map((branch) => branch.name)];
  const chosen = candidates.filter((name) => checked.has(name));
  const reason = blockedReason;
  const disabled = reason !== null || chosen.length === 0;
  const deleteLabel = `Delete ${chosen.length} ${chosen.length === 1 ? "branch" : "branches"}`;

  const checkbox = (name: string, description: string | null) => {
    const descriptionId = `${idPrefix}-${encodeURIComponent(name)}`;
    return (
      <li key={name} className={styles.row}>
        <label className={styles.choice}>
          <input
            type="checkbox"
            aria-label={name}
            aria-describedby={description === null ? undefined : descriptionId}
            checked={checked.has(name)}
            onChange={() => toggle(name)}
          />
          <span className={styles.name}>{name}</span>
        </label>
        {description !== null && (
          <span id={descriptionId} className={styles.description}>
            {description}
          </span>
        )}
      </li>
    );
  };

  return (
    <FormDialog
      title="Clean up branches"
      description="Delete local branches that are merged or whose upstream was deleted on the remote."
      onCancel={onCancel}
    >
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (disabled) return;
          onDelete(chosen);
        }}
      >
        {error !== null && <InlineError message={error} onDismiss={() => setError(null)} />}
        {cleanup === null && error === null && <p className={styles.message}>Loading…</p>}
        {cleanup !== null && (
          <>
            {cleanup.targets.length > 0 && (
              <label className={styles.target}>
                Merged into
                <select
                  aria-label="Merged into"
                  value={cleanup.target ?? ""}
                  onChange={(event) => pickTarget(event.target.value)}
                >
                  {cleanup.target === null && <option value="">Choose a branch</option>}
                  {cleanup.targets.map((target) => (
                    <option key={target} value={target}>
                      {shortRefName(target)}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {candidates.length === 0 ? (
              <p className={styles.message}>No branches to clean up.</p>
            ) : (
              <>
                {cleanup.merged.length > 0 && cleanup.target !== null && (
                  <fieldset className={styles.group}>
                    <legend>Merged into {shortRefName(cleanup.target)}</legend>
                    <ul className={styles.list}>{cleanup.merged.map((name) => checkbox(name, null))}</ul>
                  </fieldset>
                )}
                {cleanup.gone.length > 0 && (
                  <fieldset className={styles.group}>
                    <legend>Upstream gone</legend>
                    <ul className={styles.list}>
                      {cleanup.gone.map((branch) =>
                        checkbox(
                          branch.name,
                          `${branch.upstream} was deleted on the remote.` +
                            (branch.commitsOnly === 0
                              ? ""
                              : ` ${branch.commitsOnly} ${branch.commitsOnly === 1 ? "commit" : "commits"} on no other branch.`),
                        ),
                      )}
                    </ul>
                  </fieldset>
                )}
                <p className={styles.message}>Undo brings them back.</p>
              </>
            )}
          </>
        )}
        <BlockedReason id={reasonId} reason={candidates.length === 0 ? null : reason} />
        <DialogActions>
          {candidates.length > 0 && (
            <button
              type="submit"
              data-tone="primary"
              disabled={disabled}
              title={reason ?? undefined}
              aria-describedby={describedBy(reasonId, reason)}
            >
              {deleteLabel}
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
