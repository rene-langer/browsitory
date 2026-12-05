import { useId, useState } from "react";
import type { StashEntry } from "../ipc/RepoClient";
import { stashTitle } from "../lib/actions/stashActions";
import { describedBy } from "../lib/ariaDescribedBy";
import { branchNameProblem } from "../lib/refName";
import { refNameClash, takenNameMessage } from "../lib/takenNames";
import { BlockedReason } from "./primitives/BlockedReason";
import { DialogActions } from "./primitives/DialogActions";
import { Field } from "./primitives/Field";
import { FormDialog } from "./primitives/FormDialog";
import { InlineError } from "./primitives/InlineError";
import styles from "./PushBranchDialog.module.css";

/**
 * The name the dialog starts with: the branch the stash was made on, or while that one exists
 * `<branch>-stash`, `<branch>-stash-2`, … up to the first free one. Empty for a stash made on a
 * detached HEAD or whose message names no branch.
 */
function suggestedName(branch: string | null, branchNames: readonly string[]): string {
  if (branch === null || branch === "(no branch)" || branchNameProblem(branch) !== null) return "";
  const free = (name: string) => refNameClash(branchNames, name) === null;
  if (free(branch)) return branch;
  for (let n = 1; ; n++) {
    const name = n === 1 ? `${branch}-stash` : `${branch}-stash-${n}`;
    if (free(name)) return name;
  }
}

/**
 * Branch from stash (#1300), `git stash branch`: asks for the new branch's name, checked as you
 * type as in Rename branch (an invalid or taken name never reaches the backend). The backend
 * then creates the branch at the commit the stash was made on, switches to it and pops the stash
 * there. A failure stays in the dialog with the name typed.
 */
export function BranchFromStashDialog({
  stash,
  branchNames,
  disabled,
  disabledReason,
  onCreate,
  onCancel,
}: {
  stash: StashEntry;
  /** Every local branch's name, for the taken-name check. */
  branchNames: readonly string[];
  /** A repository operation is running: creating waits until it ends. */
  disabled: boolean;
  disabledReason: string | null;
  /** Resolves to `null` once done (the dialog closes), or to the failure, shown inline. */
  onCreate: (name: string) => Promise<string | null>;
  onCancel: () => void;
}) {
  const reasonId = useId();
  const [value, setValue] = useState(() => suggestedName(stash.branch, branchNames));
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const busyReason = disabled ? disabledReason : null;

  const name = value.trim();
  const clash = name === "" ? null : refNameClash(branchNames, name);
  const problem =
    name === "" ? null : (branchNameProblem(name) ?? (clash === null ? null : takenNameMessage("branch", name, clash)));
  const blocked = disabled || submitting || name === "" || problem !== null;
  const reason = busyReason ?? (name === "" ? "Enter a branch name." : null);

  return (
    <FormDialog
      title="Branch from stash"
      description={
        <>
          <code>{stashTitle(stash)}</code>: the new branch starts at the commit the stash was made on, and the stash is
          applied there with its staged changes and dropped.
        </>
      }
      onCancel={onCancel}
    >
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          if (blocked) return;
          setSubmitting(true);
          void onCreate(name).then((failure) => {
            setSubmitting(false);
            setError(failure);
          });
        }}
      >
        <Field label="Branch name" error={problem}>
          {(props) => (
            <input
              {...props}
              data-autofocus
              value={value}
              autoComplete="off"
              spellCheck={false}
              onFocus={(event) => event.currentTarget.select()}
              onChange={(event) => {
                setValue(event.target.value);
                setError(null);
              }}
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
            Create branch
          </button>
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
        </DialogActions>
      </form>
    </FormDialog>
  );
}
