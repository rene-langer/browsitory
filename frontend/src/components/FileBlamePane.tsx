import { useEffect, useState } from "react";
import { X } from "lucide-react";
import type { Blame, RepoClient } from "../ipc/RepoClient";
import { blameFailure, type BlameFailure } from "../lib/blame";
import { useEscapeToClose } from "../lib/escapeToClose";
import type { SelectedRow } from "../state/useAppState";
import { BlameHistory } from "./BlameHistory";
import { BlameUnavailableNote } from "./BlameView";
import { InlineError } from "./primitives/InlineError";
import styles from "./FileBlamePane.module.css";
import compareStyles from "./CompareDiffPane.module.css";

/** A blame to show (#1322); `id` tells a repeated request for the same file and line apart. */
export interface FileBlameRequest {
  id: number;
  path: string;
  line?: number;
  /** The commit to blame the file at (#1340); HEAD without one. */
  commitId?: string;
}

/**
 * A file's blame at HEAD, or at `commitId`, in place of the diff pane (#1322): as "Show Blame in
 * Browsitory" from VSCode's editor and Explorer asks, scrolled to and marking `line` (the
 * editor's cursor line), or as the palette's "Blame of current file" asks, at the selected
 * commit (#1340). With "Blame before this change" (`BlameHistory`). Closes with its button or
 * Escape.
 */
export function FileBlamePane({
  client,
  repoPath,
  path,
  line,
  commitId,
  onClose,
  onSelectRow,
}: {
  client: RepoClient;
  repoPath: string;
  /** Relative to the work tree, with "/". */
  path: string;
  /** 1-based; none marks no line. */
  line?: number;
  /** None blames HEAD. */
  commitId?: string;
  onClose: () => void;
  onSelectRow: (row: SelectedRow) => void;
}) {
  const [blame, setBlame] = useState<Blame | null>(null);
  const [error, setError] = useState<BlameFailure | null>(null);
  const [attempt, setAttempt] = useState(0);
  const { containerRef, onKeyDown, close } = useEscapeToClose<HTMLDivElement>({ onClose });

  // Another file drops the old blame in the same render, so its lines never show under this name.
  const [shownFor, setShownFor] = useState({ repoPath, path });
  if (shownFor.repoPath !== repoPath || shownFor.path !== path) {
    setShownFor({ repoPath, path });
    setBlame(null);
    setError(null);
  }

  useEffect(() => {
    let ignore = false;
    client.getBlame(repoPath, commitId ?? "HEAD", path).then(
      (next) => {
        if (!ignore) setBlame(next);
      },
      (failure: unknown) => {
        if (!ignore) setError(blameFailure(failure));
      },
    );
    return () => {
      ignore = true;
    };
  }, [client, repoPath, path, commitId, attempt]);

  const retry = () => {
    setError(null);
    setAttempt((n) => n + 1);
  };

  let body;
  if (error !== null) {
    body = error.retry ? (
      <InlineError message={error.message} hint={error.hint} onRetry={retry} onDismiss={close} />
    ) : (
      <BlameUnavailableNote message={error.message} />
    );
  } else if (blame === null) {
    body = <p className={styles.loading}>Loading blame…</p>;
  } else {
    body = (
      <BlameHistory
        // A new line scrolls to it, even in the blame already shown.
        key={line ?? 0}
        client={client}
        repoPath={repoPath}
        blame={blame}
        path={path}
        onSelectRow={onSelectRow}
        highlightLine={line}
      />
    );
  }

  return (
    <div ref={containerRef} onKeyDown={onKeyDown}>
      <section className={compareStyles.header} aria-label="Blame">
        <div className={compareStyles.titleRow}>
          <h2 className={compareStyles.title}>{commitId === undefined ? `Blame of ${path}` : `Blame of ${path} at ${commitId.slice(0, 7)}`}</h2>
          <button type="button" aria-label="Close blame" title="Close (Escape)" onClick={close}>
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      </section>
      <div className={styles.body}>{body}</div>
    </div>
  );
}
