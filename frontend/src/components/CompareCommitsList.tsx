import { useEffect, useState } from "react";
import type { CommitComparison, ComparedCommit, CompareSide, RepoClient } from "../ipc/RepoClient";
import { describeError, type DescribedError } from "../lib/errorMessages";
import { formatAbsoluteDate, formatShortDate } from "../lib/formatDate";
import { useDateFormat } from "../state/useDateFormat";
import { InlineError } from "./primitives/InlineError";
import { ReasonButton } from "./primitives/ReasonButton";
import styles from "./CompareCommitsList.module.css";

/** Commits a side loads at first and with each "Show more", as search results do. */
export const COMPARE_COMMITS_STEP = 100;

/**
 * The commits on each side of a compare (#1397), `git rev-list --left-right --cherry-mark
 * left...right`: the right side's first unless `rightFirst` is false. With `pickOnto`, the right
 * side's commits can be checked and cherry-picked onto that branch.
 */
export function CompareCommitsList({
  client,
  repoPath,
  left,
  right,
  leftLabel,
  rightLabel,
  rightFirst,
  reloadKey,
  pickOnto,
  onRevealCommit,
  onCherryPickMany,
  blockedReason,
}: {
  client: RepoClient;
  repoPath: string;
  /** Revisions: commit ids, full ref names or `HEAD`. */
  left: string;
  right: string;
  leftLabel: string;
  rightLabel: string;
  rightFirst: boolean;
  /** Changes when the sides may have moved. */
  reloadKey: number;
  /** The current branch's name, when the right side's commits can be cherry-picked onto it. */
  pickOnto: string | null;
  onRevealCommit?: (commitId: string) => void;
  onCherryPickMany?: (commitIds: string[]) => void;
  blockedReason: string | null;
}) {
  const dateFormat = useDateFormat();
  const [cherryMark, setCherryMark] = useState(true);
  const [limit, setLimit] = useState(COMPARE_COMMITS_STEP);
  const [result, setResult] = useState<CommitComparison | null>(null);
  const [error, setError] = useState<DescribedError | null>(null);
  const [retryToken, setRetryToken] = useState(0);
  const [checked, setChecked] = useState<Set<string>>(new Set());

  // Other sides start over, in the same render (see CompareDiffPane's file list).
  const sidesKey = `${left}...${right}`;
  const [shownFor, setShownFor] = useState(sidesKey);
  if (shownFor !== sidesKey) {
    setShownFor(sidesKey);
    setResult(null);
    setError(null);
    setLimit(COMPARE_COMMITS_STEP);
    setChecked(new Set());
  }

  useEffect(() => {
    let ignore = false;
    client.getCompareCommits(repoPath, left, right, cherryMark, limit).then(
      (next) => {
        if (ignore) return;
        setResult(next);
        setError(null);
      },
      (err: unknown) => {
        if (!ignore) setError(describeError(err));
      },
    );
    return () => {
      ignore = true;
    };
  }, [client, repoPath, left, right, cherryMark, limit, reloadKey, retryToken]);

  const canPick = pickOnto !== null && onCherryPickMany !== undefined;
  const toggle = (id: string) =>
    setChecked((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const row = (entry: ComparedCommit, otherLabel: string, pickable: boolean) => {
    const { commit } = entry;
    const merge = commit.parentIds.length > 1;
    return (
      <li key={commit.id} className={styles.row} aria-label={`${commit.shortId} ${commit.summary}`}>
        {pickable && (
          <input
            type="checkbox"
            aria-label={`Select ${commit.shortId}`}
            checked={checked.has(commit.id)}
            disabled={merge}
            title={merge ? "A merge commit can't be cherry-picked from here." : undefined}
            onChange={() => toggle(commit.id)}
          />
        )}
        <button
          type="button"
          className={styles.commit}
          aria-label={`Show commit ${commit.shortId} ${commit.summary}`}
          onClick={() => onRevealCommit?.(commit.id)}
        >
          <span className={styles.sha}>{commit.shortId}</span> {commit.summary}
        </button>
        {entry.equivalent !== null && (
          <span className={styles.mark} title="The same change is on the other side (git's cherry mark).">
            also on {otherLabel} as {entry.equivalent.slice(0, 7)}
          </span>
        )}
        <span className={styles.author} title={commit.authorEmail}>
          {commit.authorName}
        </span>
        <span className={styles.date} title={formatAbsoluteDate(commit.timestamp, dateFormat)}>
          {formatShortDate(commit.timestamp, dateFormat)}
        </span>
      </li>
    );
  };

  const group = (side: CompareSide, own: string, other: string, pickable: boolean) => (
    <section key={own} role="group" aria-label={`On ${own}, not on ${other} (${side.total})`} className={styles.group}>
      <h3 className={styles.groupHeading}>
        On {own}, not on {other} ({side.total})
      </h3>
      {side.commits.length > 0 && <ul className={styles.list}>{side.commits.map((entry) => row(entry, other, pickable))}</ul>}
    </section>
  );

  let body;
  if (error !== null) {
    body = (
      <InlineError
        message={error.message}
        hint={error.hint}
        onRetry={() => setRetryToken((token) => token + 1)}
        onDismiss={() => setError(null)}
      />
    );
  } else if (result === null) {
    body = null;
  } else if (result.left.total === 0 && result.right.total === 0) {
    body = <p className={styles.status}>Both sides have the same commits.</p>;
  } else {
    const rightGroup = group(result.right, rightLabel, leftLabel, canPick);
    const leftGroup = group(result.left, leftLabel, rightLabel, false);
    const more = result.left.total > result.left.commits.length || result.right.total > result.right.commits.length;
    // Picked oldest first, as the graph's multi-selection picks them.
    const picked = result.right.commits
      .filter((entry) => checked.has(entry.commit.id))
      .map((entry) => entry.commit.id)
      .reverse();
    body = (
      <>
        {canPick && picked.length > 0 && (
          <div className={styles.pickBar}>
            <ReasonButton reason={blockedReason} onClick={() => {
              onCherryPickMany?.(picked);
              setChecked(new Set());
            }}>
              {`Cherry-pick ${picked.length} ${picked.length === 1 ? "commit" : "commits"} onto ${pickOnto}`}
            </ReasonButton>
          </div>
        )}
        {rightFirst ? [rightGroup, leftGroup] : [leftGroup, rightGroup]}
        {more && (
          <button type="button" className={styles.more} onClick={() => setLimit((n) => n + COMPARE_COMMITS_STEP)}>
            {`Show ${COMPARE_COMMITS_STEP} more commits`}
          </button>
        )}
      </>
    );
  }

  return (
    <div className={styles.commits}>
      <label className={styles.option}>
        <input type="checkbox" checked={cherryMark} onChange={(event) => setCherryMark(event.target.checked)} />
        Mark equivalent commits
      </label>
      {body}
    </div>
  );
}
