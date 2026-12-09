import { useCallback, useEffect, useRef, useState } from "react";
import type { CompareRange, RepoClient } from "../ipc/RepoClient";
import { describeError, type DescribedError } from "../lib/errorMessages";
import { rowsEqual, type SelectedRow } from "./useAppState";

export type CompareTarget =
  | { kind: "commits"; fromId: string; toId: string }
  | { kind: "branch"; refName: string; label: string }
  | { kind: "workingTree"; commitId: string };

export interface CompareState {
  target: CompareTarget;
  /** `toId === null` means the working tree. `null` while a branch compare resolves or failed. */
  range: { fromId: string; toId: string | null } | null;
  error: DescribedError | null;
}

/** What a branch or two-commit compare shows (#1397): the combined diff or each side's commits. */
export type CompareView = "files" | "commits";

export interface UseCompareResult {
  /** `null` while the diff pane shows the selected row as usual. */
  compare: CompareState | null;
  compareCommits(fromId: string, toId: string): void;
  compareBranch(refName: string, label: string): void;
  compareWorkingTree(commitId: string): void;
  swap(): void;
  close(): void;
  retry(): void;
  /** The view picked last, kept for the next compare. */
  view: CompareView;
  setView(view: CompareView): void;
  /** A branch compare's commit list shows the current branch's side first. */
  sidesSwapped: boolean;
  /**
   * Keeps the compare for when its row is selected again (Back), as `commitId`, one of its
   * commits, is selected; nothing when `commitId` is the compare's own row.
   */
  park(commitId: string): void;
}

interface Opened {
  target: CompareTarget;
  // The selection the compare was opened under; selecting anything else closes it.
  row: SelectedRow;
  // Increases on every open, so a result resolved for an earlier (closed) compare of the same
  // ref is never shown for this one.
  openId: number;
  // A branch compare's commit list shows the current branch's side first (#1397).
  sidesSwapped: boolean;
  // Kept while one of its commits is shown (#1397): `left` once the selection moved away, so
  // selecting `row` again (Back) shows the compare once more.
  parked?: { left: boolean };
}

interface Resolved {
  refName: string;
  openId: number;
  // The `retryToken` this result was produced under; an older error is hidden while a retry runs.
  token: number;
  range: CompareRange | null;
  error: DescribedError | null;
}

export function useCompare(
  client: RepoClient,
  repoPath: string,
  /** `AppState.historyGeneration` (#1118): a branch's range changes only with the refs. */
  historyGeneration: number,
  selectedRow: SelectedRow,
): UseCompareResult {
  const [opened, setOpened] = useState<Opened | null>(null);
  const [resolved, setResolved] = useState<Resolved | null>(null);
  const [retryToken, setRetryToken] = useState(0);
  const [view, setView] = useState<CompareView>("files");
  const nextOpenId = useRef(0);
  // `open` runs from event handlers (menus, buttons), which only fire after a render has
  // committed, so this ref always holds the selection the user sees. Do not call the openers
  // during render.
  const selectedRowRef = useRef(selectedRow);
  useEffect(() => {
    selectedRowRef.current = selectedRow;
  }, [selectedRow]);

  // A different selection closes the compare for good (it must not come back when the user
  // returns to that row). Adjusted during render, not in an effect: `react-hooks/set-state-in-effect`
  // forbids a synchronous setState there, and this also hides it in the same render.
  if (opened !== null && !rowsEqual(opened.row, selectedRow)) {
    if (opened.parked === undefined) setOpened(null);
    else if (!opened.parked.left) setOpened({ ...opened, parked: { left: true } });
  } else if (opened?.parked?.left === true) {
    setOpened({ ...opened, parked: undefined });
  }
  const active = opened !== null && rowsEqual(opened.row, selectedRow) ? opened : null;

  const branchRef = active?.target.kind === "branch" ? active.target.refName : null;
  const openId = active?.openId ?? null;
  useEffect(() => {
    if (branchRef === null || openId === null) return;
    let ignore = false;
    // No synchronous reset here: a result for another ref is ignored below, and a range already
    // shown for this ref stays up while it re-resolves after a refresh.
    client.getBranchCompareRange(repoPath, branchRef).then(
      (range) => {
        if (!ignore) setResolved({ refName: branchRef, openId, token: retryToken, range, error: null });
      },
      (err: unknown) => {
        if (!ignore) {
          setResolved({ refName: branchRef, openId, token: retryToken, range: null, error: describeError(err) });
        }
      },
    );
    return () => {
      ignore = true;
    };
  }, [client, repoPath, branchRef, openId, historyGeneration, retryToken]);

  const open = useCallback((target: CompareTarget) => {
    nextOpenId.current += 1;
    setOpened({ target, row: selectedRowRef.current, openId: nextOpenId.current, sidesSwapped: false });
  }, []);
  const compareCommits = useCallback((fromId: string, toId: string) => open({ kind: "commits", fromId, toId }), [open]);
  const compareBranch = useCallback((refName: string, label: string) => open({ kind: "branch", refName, label }), [open]);
  const compareWorkingTree = useCallback((commitId: string) => open({ kind: "workingTree", commitId }), [open]);
  const swap = useCallback(
    () =>
      setOpened((prev) => {
        if (prev?.target.kind === "commits") {
          return { ...prev, target: { kind: "commits", fromId: prev.target.toId, toId: prev.target.fromId } };
        }
        return prev?.target.kind === "branch" ? { ...prev, sidesSwapped: !prev.sidesSwapped } : prev;
      }),
    [],
  );
  // A parked compare stays: the commit it parked for is selected through a row click, which
  // closes compares.
  const close = useCallback(() => setOpened((prev) => (prev?.parked !== undefined ? prev : null)), []);
  const park = useCallback(
    (commitId: string) =>
      setOpened((prev) => (prev === null || rowsEqual(prev.row, { commitId }) ? prev : { ...prev, parked: { left: false } })),
    [],
  );
  const retry = useCallback(() => setRetryToken((token) => token + 1), []);

  let compare: CompareState | null = null;
  if (active !== null) {
    const { target } = active;
    if (target.kind === "commits") {
      compare = { target, range: { fromId: target.fromId, toId: target.toId }, error: null };
    } else if (target.kind === "workingTree") {
      compare = { target, range: { fromId: target.commitId, toId: null }, error: null };
    } else {
      const current = resolved?.refName === target.refName && resolved.openId === active.openId ? resolved : null;
      const error = current !== null && current.token === retryToken ? current.error : null;
      compare = { target, range: current?.range ?? null, error };
    }
  }

  return {
    compare,
    compareCommits,
    compareBranch,
    compareWorkingTree,
    swap,
    close,
    retry,
    view,
    setView,
    sidesSwapped: active?.sidesSwapped ?? false,
    park,
  };
}
