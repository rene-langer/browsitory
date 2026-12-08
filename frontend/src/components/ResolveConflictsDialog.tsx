import { useId } from "react";
import type { ConflictSide } from "../ipc/RepoClient";
import { describedBy } from "../lib/ariaDescribedBy";
import { BlockedReason } from "./primitives/BlockedReason";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";
import { resolveSideLabel } from "../lib/resolveConflicts";
import styles from "./ResolveConflictsDialog.module.css";

const SIDE_DETAIL: Record<ConflictSide, string> = {
  Ours: "the current branch's version (HEAD)",
  Theirs: "the incoming version",
};

/**
 * One confirmation for whole-file resolution of several conflicts (#1395): a selection's
 * "Use ours/theirs for N files" (one side) or the conflicts' "Resolve all…" (both sides, `all`).
 * It lists the files and says Undo can't bring them back, as no conflict resolution is an undo
 * step; aborting the merge or rebase does.
 */
export function ResolveConflictsDialog({
  paths,
  sides,
  all = false,
  onResolve,
  onCancel,
  blockedReason = null,
}: {
  paths: string[];
  sides: ConflictSide[];
  all?: boolean;
  onResolve: (side: ConflictSide) => void;
  onCancel: () => void;
  blockedReason?: string | null;
}) {
  const reasonId = useId();
  const [only] = sides;
  const title = sides.length === 1 && only !== undefined ? resolveSideLabel(only, paths.length, all) : "Resolve all conflicts";
  const replaced =
    sides.length === 1 && only !== undefined
      ? `Replace each of these files with ${SIDE_DETAIL[only]} and mark it resolved.`
      : `Replace each of these files with one side's version and mark it resolved: ours is ${SIDE_DETAIL.Ours}, ` +
        `theirs ${SIDE_DETAIL.Theirs}.`;
  return (
    <FormDialog title={title} onCancel={onCancel}>
      <div className={styles.body}>
        <p className={styles.message}>{replaced}</p>
        <ul aria-label="Conflicted files" className={styles.fileList}>
          {paths.map((path) => (
            <li key={path}>{path}</li>
          ))}
        </ul>
        <p className={styles.message}>
          Undo can&apos;t bring them back. Abort the merge or rebase to undo everything since it started.
        </p>
        <BlockedReason id={reasonId} reason={blockedReason} />
        <DialogActions>
          {sides.map((side) => (
            <button
              key={side}
              type="button"
              data-tone={sides.length === 1 ? "primary" : undefined}
              disabled={blockedReason !== null}
              title={blockedReason ?? undefined}
              aria-describedby={describedBy(reasonId, blockedReason)}
              onClick={() => {
                if (blockedReason === null) onResolve(side);
              }}
            >
              {resolveSideLabel(side, paths.length, all)}
            </button>
          ))}
          <button type="button" data-autofocus onClick={onCancel}>
            Cancel
          </button>
        </DialogActions>
      </div>
    </FormDialog>
  );
}
