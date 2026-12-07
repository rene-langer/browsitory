import type { ReactNode } from "react";
import type { LineFind } from "./findDocument";
import styles from "./FindScope.module.css";

/**
 * `text`, which starts at `offset` in its line, with the find bar's matches on that line
 * (#1345) wrapped in `<mark>`: `data-find="current"` for the current one. `render` draws each
 * piece (whitespace markers, say), given the piece and its offset in the line. Without matches
 * it is `render(text, offset)`.
 */
export function withFindMarks(
  text: string,
  offset: number,
  find: LineFind | undefined,
  render: (piece: string, pieceOffset: number) => ReactNode = (piece) => piece,
): ReactNode {
  const end = offset + text.length;
  const ranges = find?.ranges.filter((range) => range.end > offset && range.start < end) ?? [];
  if (ranges.length === 0) return render(text, offset);
  const out: ReactNode[] = [];
  let at = offset;
  for (const range of ranges) {
    const start = Math.max(range.start, offset);
    const stop = Math.min(range.end, end);
    if (at < start) out.push(<span key={`p${at}`}>{render(text.slice(at - offset, start - offset), at)}</span>);
    const isCurrent = find?.current?.start === range.start && find.current.end === range.end;
    out.push(
      <mark key={`m${start}`} className={styles.match} data-find={isCurrent ? "current" : "match"}>
        {render(text.slice(start - offset, stop - offset), start)}
      </mark>,
    );
    at = stop;
  }
  if (at < end) out.push(<span key={`p${at}`}>{render(text.slice(at - offset), at)}</span>);
  return out;
}
