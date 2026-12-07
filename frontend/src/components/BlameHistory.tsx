import { useEffect, useState } from "react";
import type { Blame, RepoClient } from "../ipc/RepoClient";
import { blameFailure, isBlameRefusal, type BlameFailure } from "../lib/blame";
import type { SelectedRow } from "../state/useAppState";
import { BlameUnavailableNote, BlameView, type BlameBefore } from "./BlameView";
import { InlineError } from "./primitives/InlineError";
import styles from "./BlameHistory.module.css";

/** An older blame "Blame before this change" opened, and the line it was opened from. */
interface Step {
  target: BlameBefore;
  /** The line (1-based) in the blame below this one, marked again on Back. */
  from: number;
  blame: Blame | null;
  error: BlameFailure | null;
  /** Bumped by Retry. */
  attempt: number;
}

/**
 * A file's blame with "Blame before this change" (#1302): it opens the blame of the line
 * commit's first parent, at the file's path there (renames followed, as `git blame` reports it),
 * in place of this one, at the line nearest the one chosen, and again from there. Back returns
 * one step and marks the line it came from. `blame` (the file's own) is loaded by the owner; a
 * new path starts over.
 */
export function BlameHistory({
  client,
  repoPath,
  blame,
  path,
  onSelectRow,
  highlightLine,
  rootRevision,
}: {
  client: RepoClient;
  repoPath: string;
  blame: Blame;
  path: string;
  onSelectRow: (row: SelectedRow) => void;
  /** The commit id `blame` is at, for a line's permalink (#1347); absent: no line links there. */
  rootRevision?: string;
  /** A line (1-based) of `blame` to scroll to and mark while it shows (#1322). */
  highlightLine?: number;
}) {
  const [steps, setSteps] = useState<Step[]>([]);
  const [returnedTo, setReturnedTo] = useState<number | undefined>(undefined);
  const [shownFor, setShownFor] = useState({ repoPath, path });
  if (shownFor.repoPath !== repoPath || shownFor.path !== path) {
    setShownFor({ repoPath, path });
    setSteps([]);
    setReturnedTo(undefined);
  }
  const top = steps.at(-1);
  const depth = steps.length;
  const loading = top !== undefined && top.blame === null && top.error === null;
  const revision = top?.target.commitId;
  const targetPath = top?.target.path;
  const attempt = top?.attempt;

  useEffect(() => {
    if (!loading || revision === undefined || targetPath === undefined) return;
    let ignore = false;
    const settle = (change: Partial<Step>) => {
      if (ignore) return;
      setSteps((current) =>
        current.length === depth ? [...current.slice(0, -1), { ...current[depth - 1], ...change }] : current,
      );
    };
    client.getBlame(repoPath, revision, targetPath).then(
      (next) => settle({ blame: next, error: null }),
      (error: unknown) => settle({ error: blameFailure(error) }),
    );
    return () => {
      ignore = true;
    };
  }, [client, repoPath, loading, revision, targetPath, attempt, depth]);

  const open = (target: BlameBefore, from: number) => {
    setReturnedTo(undefined);
    setSteps((current) => [...current, { target, from, blame: null, error: null, attempt: 0 }]);
  };
  const back = () => {
    if (top === undefined) return;
    setReturnedTo(top.from);
    setSteps((current) => current.slice(0, -1));
  };
  const retry = () =>
    setSteps((current) =>
      current.length === 0
        ? current
        : [...current.slice(0, -1), { ...current[current.length - 1], error: null, attempt: current[current.length - 1].attempt + 1 }],
    );

  const shown = top === undefined ? blame : top.blame;
  const shownPath = top === undefined ? path : top.target.path;
  // The line the newest step opened at, or after Back the line it came from; on the file's own
  // blame before any step, the one asked for.
  const highlight =
    top !== undefined && returnedTo === undefined ? top.target.line : (returnedTo ?? (top === undefined ? highlightLine : undefined));
  const lineOf = (target: BlameBefore) => {
    if (shown === null) return 1;
    // The chosen line's place in the blame shown: the first line of its commit with that number there.
    const index = shown.lines.findIndex(
      (line) => line.origLine === target.line && shown.commits[line.commit].previous?.commitId === target.commitId,
    );
    return index < 0 ? 1 : index + 1;
  };

  return (
    <>
      {top !== undefined && (
        <div className={styles.bar}>
          <button type="button" onClick={back}>
            Back
          </button>
          <span className={styles.label}>{`Blame of ${top.target.path} before ${top.target.before}`}</span>
        </div>
      )}
      {top !== undefined && isBlameRefusal(top.error) ? (
        <BlameUnavailableNote message={top.error.message} />
      ) : top !== undefined && top.error !== null ? (
        // Dismissing goes back, as there is nothing else to show here.
        <InlineError message={top.error.message} hint={top.error.hint} onRetry={retry} onDismiss={back} />
      ) : shown === null ? (
        <p className={styles.loading}>Loading blame…</p>
      ) : (
        <BlameView
          // A new blame starts at its own top, scrolled to the marked line.
          key={depth}
          blame={shown}
          path={shownPath}
          linkAt={top === undefined ? rootRevision : top.target.commitId}
          onSelectRow={onSelectRow}
          onBlameBefore={(target) => open(target, lineOf(target))}
          highlightLine={highlight}
        />
      )}
    </>
  );
}
