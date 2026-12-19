import { useCallback, useEffect, useLayoutEffect, useReducer, useRef } from "react";
import type { NotRecorded } from "../ipc/RepoClient";
import type { UseAppStateResult } from "./useAppState";
import type { PushToast, ToastAction } from "./useToasts";

/** The info toast when a toast's Undo would now undo something newer than its own operation. */
export const STALE_UNDO_MESSAGE =
  "Not undone: newer changes came after this one. Use Undo in the toolbar to step back through them.";

/** The info toast when a toast's operation recorded no undo step (#1490). */
export const NOT_RECORDED_UNDO_MESSAGE =
  "Not undone: this change wasn't recorded for undo, so Undo can't take it back.";

/** The warning for a command that ran but couldn't be recorded for undo (#1490). */
export function notRecordedMessage({ label, message }: NotRecorded): string {
  return `${label} was done, but couldn't be saved for undo, so Undo can't take it back: ${message}`;
}

// Reported once per occurrence, also across a workspace that unmounts and mounts again.
const reportedNotRecorded = new Set<string>();

/** What a success toast's Undo knows about its step (#662, #1490). */
interface UndoOffer {
  /** `undoVersion.count` once the operation settled; `null` before. */
  version: number | null;
  /** The newest step's id then, if the backend gives ids. */
  id: string | undefined;
  /** False when the operation left the newest step as it was: it recorded none. */
  recorded: boolean;
}

/**
 * `RepoWorkspace`'s Undo/Redo with their toasts, the Undo a success toast offers
 * (`undoToastAction`), and the refresh of the undo state when the window regains focus.
 * `mounted` is true while the workspace is mounted.
 */
export function useUndoRedoActions(appState: UseAppStateResult, active: boolean, pushToast: PushToast) {
  const { undo: undoStep, redo: redoStep, refreshUndoState } = appState;
  const { pending, transfer } = appState.state;
  // The toast stack is app-level and outlives this workspace (a tab switch hides it, and later
  // unmounts it, #642), so a toast action checks it's still mounted, shown and idle, read
  // through refs at click time. The refs (and the offers' versions below) are set in layout
  // effects, which run before the commit that shows a toast ends: a passive effect runs later,
  // and a click in between found the toast's own Undo stale or busy (#769).
  const mounted = useRef(true);
  const shown = useRef(active);
  useLayoutEffect(() => {
    shown.current = active;
  }, [active]);
  const busy = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useLayoutEffect(() => {
    busy.current = pending || transfer !== null;
  }, [pending, transfer]);
  // Each success toast offers the opposite step.
  // The newest step's id on screen: what an Undo without an offer of its own (the toolbar, a
  // toast's Undo after a Redo) means (#1490).
  const undoId = appState.state.undoState.undoId;
  const shownUndoId = useRef(undoId);
  useLayoutEffect(() => {
    shownUndoId.current = undoId;
  }, [undoId]);
  const runUndoStep = useCallback(
    function run(kind: "undo" | "redo", expected?: string) {
      const step = kind === "undo" ? () => undoStep(expected) : redoStep;
      void step().then((outcome) => {
        if (outcome?.kind === "Superseded") {
          pushToast(STALE_UNDO_MESSAGE, { tone: "info" });
          return;
        }
        if (outcome?.kind !== "Done") return;
        const other = kind === "undo" ? "redo" : "undo";
        pushToast(`${kind === "undo" ? "Undid" : "Redid"} ${outcome.label}`, {
          action: {
            label: kind === "undo" ? "Redo" : "Undo",
            run: () => {
              if (mounted.current && shown.current && !busy.current) run(other, shownUndoId.current);
            },
          },
        });
      });
    },
    [undoStep, redoStep, pushToast],
  );
  const handleUndo = useCallback(() => runUndoStep("undo", shownUndoId.current), [runUndoStep]);

  // A success toast's Undo undoes the newest step, so it must still be that toast's own step
  // (#662). `undoVersion` counts changes to the undo stack's labels; each offer records the count
  // in the first commit after it is made in which nothing is pending, so its operation's refresh
  // (and with it its undo step) is on screen, and its Undo runs only while the count is
  // unchanged. With the backend's step ids (#1490) the offer also records the newest step's id
  // then: an id that is still the one from before the operation started means the operation
  // recorded no step (its snapshot failed), and its Undo must not take back the step before; a
  // later id means a newer step. The Undo sends the id, so the backend refuses it too when
  // another window recorded a step meanwhile.
  const { undo: undoLabel, redo: redoLabel } = appState.state.undoState;
  const undoVersion = useRef({ count: 0, undo: undoLabel, redo: redoLabel });
  const offers = useRef<UndoOffer[]>([]);
  // The newest step's id in the last settled commit, and in the last one before the current
  // busy period began (the step before the operation running now).
  const settledIds = useRef({ settled: undoId, beforeBusy: undoId, busy: false });
  const [, commitOffers] = useReducer((n: number) => n + 1, 0);
  useLayoutEffect(() => {
    const seen = undoVersion.current;
    if (seen.undo !== undoLabel || seen.redo !== redoLabel) {
      undoVersion.current = { count: seen.count + 1, undo: undoLabel, redo: redoLabel };
    }
  }, [undoLabel, redoLabel]);
  const settled = !pending && transfer === null;
  useLayoutEffect(() => {
    const ids = settledIds.current;
    if (!settled) {
      if (!ids.busy) settledIds.current = { ...ids, beforeBusy: ids.settled, busy: true };
      return;
    }
    settledIds.current = { settled: undoId, beforeBusy: ids.busy ? ids.beforeBusy : undoId, busy: false };
    if (offers.current.length === 0) return;
    const before = ids.busy ? ids.beforeBusy : ids.settled;
    for (const offer of offers.current) {
      offer.version = undoVersion.current.count;
      offer.id = undoId;
      offer.recorded = undoId === undefined || undoId !== before;
    }
    offers.current = [];
  });
  // Read at click time, so `undoToastAction` stays stable: the outcome toasts' effects list it,
  // and a new identity would show their toast again.
  const latest = useRef({ pushToast, runUndoStep });
  useLayoutEffect(() => {
    latest.current = { pushToast, runUndoStep };
  }, [pushToast, runUndoStep]);
  /** The "Undo" for the toast of an operation that just recorded an undo step. */
  const undoToastAction = useCallback((): ToastAction => {
    const offer: UndoOffer = { version: null, id: undefined, recorded: true };
    offers.current.push(offer);
    commitOffers();
    return {
      label: "Undo",
      run: () => {
        if (!mounted.current || !shown.current || busy.current) return;
        if (offer.version !== null && !offer.recorded) {
          latest.current.pushToast(NOT_RECORDED_UNDO_MESSAGE, { tone: "info" });
          return;
        }
        if (offer.version !== undoVersion.current.count || offer.id !== shownUndoId.current) {
          latest.current.pushToast(STALE_UNDO_MESSAGE, { tone: "info" });
          return;
        }
        latest.current.runUndoStep("undo", offer.id);
      },
    };
  }, []);
  const handleRedo = useCallback(() => runUndoStep("redo"), [runUndoStep]);

  const notRecorded = appState.state.undoState.notRecorded;
  useEffect(() => {
    if (!active || notRecorded === undefined || reportedNotRecorded.has(notRecorded.id)) return;
    reportedNotRecorded.add(notRecorded.id);
    pushToast(notRecordedMessage(notRecorded), { tone: "warning" });
  }, [active, notRecorded, pushToast]);

  useEffect(() => {
    if (!active) return;
    const onFocus = () => void refreshUndoState();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [active, refreshUndoState]);

  return { mounted, handleUndo, handleRedo, undoToastAction };
}
