import { startTransition, useEffect, useMemo, useState } from "react";
import { History } from "lucide-react";
import type { Blame, BlameCommit } from "../ipc/RepoClient";
import { formatAbsoluteDate, formatShortDate } from "../lib/formatDate";
import { HIGHLIGHT_LINE_LIMIT, highlightLines, type Token } from "../lib/highlight";
import { isAbortError } from "../lib/highlightWorkerProtocol";
import { languageForPath, type HighlightLanguage } from "../lib/languageForPath";
import { logFailure } from "../lib/logger";
import { markRuns } from "../lib/wordDiff";
import { menuAnchor } from "../lib/menuKeys";
import { ContextMenu, type ContextMenuItem } from "./primitives/ContextMenu";
import { useForgeLinks } from "../state/forgeLinksContext";
import { lineUrl } from "../lib/forgeLinks";
import type { SelectedRow } from "../state/useAppState";
import { useDateFormat } from "../state/useDateFormat";
import { useDiffSettingsContext } from "../state/useDiffSettings";
import styles from "./BlameView.module.css";
import { useVirtualRows } from "./useVirtualRows";
import { useFindDocument } from "./findDocument";
import { withFindMarks } from "./findMarks";
import { SHALLOW_END } from "../lib/shallowHistory";

/** Why a file has no blame (#1158): it is over the size limit, or binary. */
export function BlameUnavailableNote({ message }: { message: string }) {
  return <p className={styles.unavailable}>{message}</p>;
}

/**
 * The file's lines colored like the diff (#986): the whole file is tokenized as one block, so
 * multi-line strings and comments come out right. `null` while loading, when highlighting is
 * off, over the diff's line cap, for an unknown language, or on failure (plain text then).
 */
function useBlameTokens(blame: Blame, lang: HighlightLanguage | null, enabled: boolean): Token[][] | null {
  const [tokens, setTokens] = useState<{ blame: Blame; tokens: Token[][] } | null>(null);
  const { lines } = blame;
  useEffect(() => {
    if (!enabled || lang === null || lines.length === 0 || lines.length > HIGHLIGHT_LINE_LIMIT) return;
    let cancelled = false;
    const controller = new AbortController();
    highlightLines(lang, lines.map((line) => line.content).join("\n"), controller.signal).then(
      (next) => {
        // A transition: rendering a long file's tokens yields to input instead of blocking it.
        if (!cancelled) startTransition(() => setTokens({ blame, tokens: next }));
      },
      (error: unknown) => {
        if (!cancelled && !isAbortError(error)) logFailure("Syntax highlighting failed", error);
      },
    );
    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [blame, lines, lang, enabled]);
  return enabled && tokens !== null && tokens.blame === blame ? tokens.tokens : null;
}

/** Where run `index` starts in its line. */
function runOffset(runs: readonly { text: string }[], index: number): number {
  let offset = 0;
  for (let i = 0; i < index; i++) offset += runs[i].text.length;
  return offset;
}

// The table's rows, from the element around it that carries the window's padding.
const ROW_SELECTOR = ":scope > table > tbody > tr";

/**
 * "Blame before this change" (#1302): the blame to open, of `path` at `commitId` (the line's
 * commit's first parent), at `line` (the line's number in its commit's version, the nearest the
 * parent has), before the commit `before` names (its short id).
 */
export interface BlameBefore {
  commitId: string;
  path: string;
  line: number;
  before: string;
}

/** Why "Blame before this change" can't run for a commit with nothing before it. */
export const NOTHING_BEFORE = "This commit added the file, so there is nothing before it to blame.";

/** Why a shallow boundary commit's lines have nothing before them (#1319). */
function nothingBefore(commit: BlameCommit): string {
  return commit.boundary === true ? SHALLOW_END : NOTHING_BEFORE;
}

function blameBefore(commit: BlameCommit, line: number): BlameBefore | null {
  return commit.previous === null
    ? null
    : { commitId: commit.previous.commitId, path: commit.previous.path, line, before: commit.shortId };
}

/**
 * A file's blame (#986): line number and code (indentation kept, colored like the diff), with
 * the commit's short id, author and date once at the start of each run of lines from the same
 * commit. Only the short id is a link: it selects that commit. Only the lines in view render
 * (#1158); padding around the table stands in for the others.
 */
export function BlameView({
  blame,
  path,
  onSelectRow,
  onBlameBefore,
  highlightLine,
  linkAt,
}: {
  blame: Blame;
  /** The file's path, for its syntax highlighting; without it the code is plain text. */
  path?: string;
  /** The commit id the blame is at: a line's menu links to it on the forge (#1347). */
  linkAt?: string;
  onSelectRow: (row: SelectedRow) => void;
  /**
   * "Blame before this change" (#1302): a button after each run's commit id and an item in each
   * line's menu (right-click); omit to leave both out.
   */
  onBlameBefore?: (target: BlameBefore) => void;
  /** A line (1-based) to scroll to and mark, the one "Blame before" or Back came from. */
  highlightLine?: number;
}) {
  const dateFormat = useDateFormat();
  const { settings } = useDiffSettingsContext();
  const tokens = useBlameTokens(blame, path === undefined ? null : languageForPath(path), settings.syntaxHighlight);
  const { commits, lines } = blame;
  const [list, setList] = useState<HTMLDivElement | null>(null);
  const { start, end, padTop, padBottom, scrollToIndex } = useVirtualRows(list, lines.length, ROW_SELECTOR);
  const [menu, setMenu] = useState<{ x: number; y: number; index: number } | null>(null);
  // The find bar searches every line (#1345); the current match's line scrolls into the window.
  const findLines = useMemo(() => lines.map((line) => line.content), [lines]);
  const findAt = useFindDocument({ lines: findLines, element: list, reveal: scrollToIndex });
  useEffect(() => {
    if (highlightLine !== undefined && highlightLine >= 1 && highlightLine <= lines.length) scrollToIndex(highlightLine - 1);
    // Once per blame shown: scrolling away afterwards stays.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [blame, highlightLine]);
  const forgeLinks = useForgeLinks();
  const lineLinkItems = (index: number): ContextMenuItem[] => {
    if (forgeLinks === null || linkAt === undefined || path === undefined) return [];
    const url = lineUrl(forgeLinks.web, linkAt, path, index + 1);
    return [
      { label: `Open line on ${forgeLinks.name}`, onSelect: () => forgeLinks.open(url) },
      { label: "Copy link to line", onSelect: () => forgeLinks.copy(url, "link to line") },
    ];
  };
  const menuItems = (index: number): ContextMenuItem[] => {
    const line = lines[index];
    const commit = commits[line.commit];
    const target = blameBefore(commit, line.origLine);
    return [
      { label: `Go to commit ${commit.shortId}`, onSelect: () => onSelectRow({ commitId: commit.commitId }) },
      {
        label: "Blame before this change",
        disabled: target === null,
        title: target === null ? nothingBefore(commit) : `Blame ${target.path} as it was before ${commit.shortId}`,
        onSelect: () => {
          if (target !== null) onBlameBefore?.(target);
        },
      },
      ...lineLinkItems(index),
    ];
  };
  return (
    <div ref={setList} style={{ paddingTop: padTop, paddingBottom: padBottom }}>
      <table className={styles.table}>
        <tbody>
          {lines.slice(start, end).map((line, offset) => {
            const index = start + offset;
            const lineNumber = index + 1;
            const commit = commits[line.commit];
            const runStart = index === 0 || lines[index - 1].commit !== line.commit;
            const lineTokens = tokens?.[index];
            const current = highlightLine === lineNumber;
            const target = blameBefore(commit, line.origLine);
            const lineFind = findAt(index);
            const rowClass = runStart && index > 0 ? `${styles.row} ${styles.runStart}` : styles.row;
            return (
              <tr
                key={lineNumber}
                data-line-number={lineNumber}
                aria-current={current ? "true" : undefined}
                className={current ? `${rowClass} ${styles.current}` : rowClass}
                onContextMenu={
                  onBlameBefore === undefined
                    ? undefined
                    : (event) => {
                        event.preventDefault();
                        setMenu({ ...menuAnchor(event, event.currentTarget), index });
                      }
                }
              >
                <td className={styles.commit}>
                  {runStart && (
                    <button
                      type="button"
                      className={styles.hash}
                      title={commit.boundary === true ? `Go to commit ${commit.shortId}. ${SHALLOW_END}` : `Go to commit ${commit.shortId}`}
                      onClick={() => onSelectRow({ commitId: commit.commitId })}
                    >
                      {commit.shortId}
                    </button>
                  )}
                  {runStart && onBlameBefore !== undefined && (
                    <button
                      type="button"
                      className={styles.before}
                      aria-label={`Blame before ${commit.shortId}`}
                      title={target === null ? nothingBefore(commit) : `Blame ${target.path} as it was before ${commit.shortId}`}
                      disabled={target === null}
                      onClick={() => {
                        if (target !== null) onBlameBefore(target);
                      }}
                    >
                      <History size={12} aria-hidden="true" />
                    </button>
                  )}
                </td>
                <td className={styles.author} title={runStart ? commit.authorName : undefined}>
                  {runStart && <span className={styles.authorName}>{commit.authorName}</span>}
                </td>
                <td className={styles.date}>
                  {runStart && (
                    <span title={formatAbsoluteDate(commit.timestamp, dateFormat)}>
                      {formatShortDate(commit.timestamp, dateFormat)}
                    </span>
                  )}
                </td>
                <td className={styles.lineNumber}>{lineNumber}</td>
                <td className={styles.code} data-blame-code="">
                  {lineTokens === undefined
                    ? withFindMarks(line.content, 0, lineFind)
                    : markRuns(line.content, lineTokens, undefined).map((run, i, runs) => (
                        <span key={i} style={run.color === undefined ? undefined : { color: run.color }}>
                          {withFindMarks(run.text, runOffset(runs, i), lineFind)}
                        </span>
                      ))}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {menu !== null && menu.index < lines.length && (
        <ContextMenu x={menu.x} y={menu.y} items={menuItems(menu.index)} onClose={() => setMenu(null)} />
      )}
    </div>
  );
}
