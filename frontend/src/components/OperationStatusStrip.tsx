import type {
  BisectInfo,
  BisectMark,
  OperationKind,
  RebaseInfo,
  SequenceProgress,
  TerminalRebase,
  TerminalSequence,
} from "../ipc/RepoClient";
import {
  bisectLabel,
  bisectTesting,
  bisectText,
  conflictReason,
  leftoverLabel,
  mergeContext,
  leftoverText,
  rebaseInterruption,
  sequenceLabel,
  sequenceNoun,
  terminalRebaseLabel,
  terminalRebaseText,
  terminalSequenceLabel,
  terminalSequenceText,
  isSplitting,
  editStopKind,
} from "../lib/operationStatus";
import { ReasonButton } from "./primitives/ReasonButton";
import styles from "./OperationStatusStrip.module.css";

const BUSY_REASON = "Another action is in progress.";

/**
 * Persistent strip shown for the whole time a merge, cherry-pick, revert or rebase is in progress, so the mode that
 * constrains every other action is never invisible (AUD-2026-09-20-FB-002). A multi-commit
 * cherry-pick/revert shows its step and Continue, also when it stopped on an error rather than a
 * conflict (then git itself has nothing in progress). A stored rebase that no longer matches the
 * repository (changed outside Browsitory while paused) shows as interrupted, with Abort only.
 * A `git cherry-pick A B C` started in a terminal shows too (#258): paused between steps with
 * Abort only (it is continued in the terminal); paused on a step as the step's strip, labelled as
 * started in a terminal. Its Abort ends the whole sequence (`onAbortTerminalSequence`, #253).
 * A `git rebase` or `git am` started in a terminal shows as such, never as the merge its
 * `MERGE_MSG` suggests, with no buttons: it is continued or aborted in the terminal (#263).
 * When none of these is shown, a bisect (started here or in a terminal) shows where it stands; it
 * blocks nothing (#250). While a commit is tested it offers Good, Bad and Skip for HEAD, and
 * Reset always (#1278); one started with options only a terminal continues offers Reset only.
 * A merge, cherry-pick or revert whose changes are already in HEAD but whose state is left
 * (D7-A, or a duplicate pick that stopped as empty) says so, with Abort: the next commit or
 * amend clears it too (#240).
 */
export function OperationStatusStrip({
  merging,
  operation,
  operationLeftover = false,
  rebaseProgress,
  rebase = null,
  sequence = null,
  bisect = null,
  terminalSequence = null,
  terminalRebase = null,
  conflictCount,
  pending = false,
  onAbortMerge,
  onAbortRebase,
  onContinueSequence,
  onAbortSequence,
  onAbortTerminalSequence,
  mergeMessage = null,
  currentBranch = null,
  onGoToConflict,
  onContinueRebase,
  splittingCommit = null,
  editingCommit = null,
  rebaseOnto = null,
  continueBlockedReason = null,
  headId = null,
  onBisectMark,
  onBisectReset,
}: {
  merging: boolean;
  operation: OperationKind | null;
  /** `operation`'s changes are already in HEAD; only git's state files are left (#240). */
  operationLeftover?: boolean;
  rebaseProgress: { currentStep: number; totalSteps: number } | null;
  /** The stored rebase with its health (`HeadInfo.rebase`). */
  rebase?: RebaseInfo | null;
  sequence?: SequenceProgress | null;
  /** A `git bisect` started in a terminal (`HeadInfo.bisect`). */
  bisect?: BisectInfo | null;
  /** A cherry-pick/revert started in a terminal (`HeadInfo.terminalSequence`). */
  terminalSequence?: TerminalSequence | null;
  /** A rebase or `git am` started in a terminal (`HeadInfo.terminalRebase`). */
  terminalRebase?: TerminalRebase | null;
  conflictCount: number;
  /** An action is running: Continue/Abort are disabled so a second click can't double-submit. */
  pending?: boolean;
  onAbortMerge: () => void;
  onAbortRebase: () => void;
  onContinueSequence?: () => void;
  onAbortSequence?: () => void;
  onAbortTerminalSequence?: () => void;
  /** git's `MERGE_MSG`, for what a merge merges (#665). */
  mergeMessage?: string | null;
  /** The checked-out branch, for "into main" / "onto main" (#665). */
  currentBranch?: string | null;
  /** Shows the first conflicted file (#665); offered while there are conflicts. */
  onGoToConflict?: () => void;
  /** Continues a rebase paused here (#665), once its conflicts are resolved. */
  onContinueRebase?: () => void;
  /** The commit Split commit… stopped at in this session (#884): the stop says "Splitting". */
  splittingCommit?: string | null;
  /** The commit Edit commit… stopped at in this session (#994): its controls say "editing". */
  editingCommit?: string | null;
  /** What the stored rebase is rebased onto, by name (#995); its short id when not given. */
  rebaseOnto?: string | null;
  /** Why a rebase's Continue can't run besides conflicts: an edit stop's empty message (#995). */
  continueBlockedReason?: string | null;
  /** The commit checked out: what the bisect's Good, Bad and Skip mark (#1278). */
  headId?: string | null;
  onBisectMark?: (mark: BisectMark, commitId: string) => void;
  onBisectReset?: () => void;
}) {
  const reason = conflictReason(conflictCount);
  // Why a strip button can't run while another action is pending (#748): visible, not a title.
  const pendingReason = pending ? BUSY_REASON : null;
  const goToConflict =
    onGoToConflict !== undefined && conflictCount > 0 ? (
      <button type="button" onClick={onGoToConflict}>
        Go to conflict
      </button>
    ) : null;
  if (sequence !== null) {
    return (
      <div role="status" aria-label="Operation status" className={styles.strip}>
        <strong>{sequenceLabel(sequence)}</strong>
        <span>{reason ?? "No conflicts remaining"}</span>
        <span className={styles.spacer} />
        {goToConflict}
        <ReasonButton reason={pendingReason ?? reason ?? null} onClick={onContinueSequence}>
          Continue {sequenceNoun(sequence.kind)}
        </ReasonButton>
        <ReasonButton reason={pendingReason} onClick={onAbortSequence}>
          Abort {sequenceNoun(sequence.kind)}
        </ReasonButton>
      </div>
    );
  }
  const interruption = rebaseInterruption(rebase);
  if (rebase !== null && interruption !== undefined) {
    return (
      <div role="status" aria-label="Operation status" className={styles.strip}>
        <strong>Rebase of {rebase.branch} interrupted</strong>
        <span>{interruption}</span>
        <span className={styles.spacer} />
        <ReasonButton
          reason={pendingReason}
          data-tone="danger"
          title="Stops the rebase. HEAD stays where it is."
          onClick={onAbortRebase}
        >
          Abort rebase
        </ReasonButton>
      </div>
    );
  }
  if (terminalRebase !== null) {
    return (
      <div role="status" aria-label="Operation status" className={styles.strip}>
        <strong>{terminalRebaseLabel(terminalRebase)}</strong>
        <span>{terminalRebaseText(terminalRebase, conflictCount)}</span>
      </div>
    );
  }
  if (!merging && rebaseProgress === null && terminalSequence !== null) {
    const noun = sequenceNoun(terminalSequence.kind);
    return (
      <div role="status" aria-label="Operation status" className={styles.strip}>
        <strong>{terminalSequenceLabel(terminalSequence)}</strong>
        <span>
          {terminalSequence.pausedOnConflict
            ? (reason ?? "No conflicts remaining")
            : terminalSequenceText(terminalSequence.kind)}
        </span>
        <span className={styles.spacer} />
        {terminalSequence.pausedOnConflict && goToConflict}
        <ReasonButton reason={pendingReason} onClick={onAbortTerminalSequence}>
          Abort {noun}
        </ReasonButton>
      </div>
    );
  }
  if (!merging && rebaseProgress === null) {
    if (bisect === null) return null;
    const testing = bisectTesting(bisect) && headId !== null;
    const markButton = (mark: BisectMark, term: string) => (
      <ReasonButton reason={pendingReason} onClick={() => headId !== null && onBisectMark?.(mark, headId)}>
        {capitalized(term)}
      </ReasonButton>
    );
    return (
      <div role="status" aria-label="Operation status" className={styles.strip}>
        <strong>{bisectLabel(bisect)}</strong>
        <span>{bisectText(bisect, headId)}</span>
        <span className={styles.spacer} />
        {testing && onBisectMark !== undefined && (
          <>
            {markButton("Good", bisect.termGood)}
            {markButton("Bad", bisect.termBad)}
            {markButton("Skip", "skip")}
          </>
        )}
        {onBisectReset !== undefined && (
          <ReasonButton
            reason={pendingReason}
            title="Ends the bisect and returns to where it started."
            onClick={onBisectReset}
          >
            Reset bisect
          </ReasonButton>
        )}
      </div>
    );
  }
  const mergeLabel =
    operation === "CherryPick" ? "Cherry-picking" : operation === "Revert" ? "Reverting" : "Merging";
  const abortLabel =
    operation === "CherryPick" ? "Abort cherry-pick" : operation === "Revert" ? "Abort revert" : "Abort merge";
  // A terminal sequence's paused step: its Abort ends the whole sequence, as git's `--abort`.
  const terminalStep = terminalSequence !== null && (operation === "CherryPick" || operation === "Revert");
  // The operation's changes are already in HEAD; only git's state files are left (#240).
  const leftover = operationLeftover && operation !== null && rebaseProgress === null && !terminalStep;
  // What and where (#665): "Merging feature/x into main", "Cherry-picking onto main".
  const context =
    operation === "CherryPick" || operation === "Revert"
      ? currentBranch === null
        ? null
        : `onto ${currentBranch}`
      : mergeContext(mergeMessage, currentBranch);
  // An Edit step's stop (Edit commit…, #882) says which commit is being edited and what to do.
  const editing = rebaseProgress !== null && rebase !== null ? rebase.editing : null;
  // Split a commit (#884): parts committed, or the stop Split commit… made.
  const splitting = editing !== null && isSplitting(rebase ?? null, splittingCommit);
  // Edit commit… and Split commit… name their controls after the edit (#994); a planner's Edit
  // step stays a rebase.
  const editKind = rebaseProgress === null ? null : editStopKind(rebase, splittingCommit, editingCommit);
  // "Rebasing main onto feature/x, step 1 of 2" (#995); a single step has none to count (#994).
  const rebaseLabel =
    rebaseProgress === null
      ? ""
      : [
          "Rebasing",
          rebase === null ? "" : ` ${rebase.branch} onto ${rebaseOnto ?? rebase.onto.slice(0, 7)}`,
          rebaseProgress.totalSteps > 1 || rebase === null
            ? `, step ${rebaseProgress.currentStep} of ${rebaseProgress.totalSteps}`
            : "",
        ].join("");
  const label =
    editing !== null
      ? `${splitting ? "Splitting" : "Editing"} ${editing.slice(0, 7)}:`
      : rebaseProgress !== null
      ? rebaseLabel
      : terminalStep
        ? terminalSequenceLabel({ ...terminalSequence, pausedOnConflict: true })
        : leftover
          ? leftoverLabel(operation)
          : context === null
            ? mergeLabel
            : `${mergeLabel} ${context}`;
  return (
    <div role="status" aria-label="Operation status" className={styles.strip}>
      <strong>{label}</strong>
      {/* A space for the text (screen readers, copying); the flex gap spaces it on screen. */}
      {editing !== null && " "}
      <span>
        {editing !== null
          ? splitting
            ? `commit each part, then ${editKind === "Split" ? "Finish split" : "Continue rebase"}`
            : `change the files, then ${editKind === "Edit" ? "Finish editing" : "Continue rebase"}`
          : leftover
            ? leftoverText(operation)
            : (reason ?? "No conflicts remaining")}
      </span>
      <span className={styles.spacer} />
      {!leftover && goToConflict}
      {rebaseProgress !== null && onContinueRebase !== undefined && (
        // Continue next to Abort (#665), once no conflict is left: "Continue rebase", the
        // palette's name for it (#990).
        <ReasonButton
          reason={pendingReason ?? reason ?? continueBlockedReason ?? null}
          onClick={onContinueRebase}
        >
          {editKind === "Edit" ? "Finish editing" : editKind === "Split" ? "Finish split" : "Continue rebase"}
        </ReasonButton>
      )}
      <button
        type="button"
        data-tone="danger"
        onClick={rebaseProgress !== null ? onAbortRebase : terminalStep ? onAbortTerminalSequence : onAbortMerge}
      >
        {editKind === "Edit"
          ? "Cancel edit"
          : editKind === "Split"
            ? "Cancel split"
            : rebaseProgress !== null
              ? "Abort rebase"
              : abortLabel}
      </button>
    </div>
  );
}

function capitalized(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}
