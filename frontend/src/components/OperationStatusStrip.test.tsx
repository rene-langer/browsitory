import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { BisectInfo, RebaseInfo, TerminalRebase, TerminalSequence } from "../ipc/RepoClient";
import { OperationStatusStrip } from "./OperationStatusStrip";
import { describedByText } from "../test/describedBy";

const noop = () => {};

describe("OperationStatusStrip", () => {
  it("renders nothing when idle", () => {
    const { container } = render(
      <OperationStatusStrip merging={false} operation={null} rebaseProgress={null} conflictCount={0} onAbortMerge={noop} onAbortRebase={noop} />,
    );
    expect(container).toBeEmptyDOMElement();
  });

  it("shows merge state with conflict reason and abort", () => {
    const onAbortMerge = vi.fn();
    render(
      <OperationStatusStrip merging operation="Merge" rebaseProgress={null} conflictCount={1} onAbortMerge={onAbortMerge} onAbortRebase={noop} />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Merging");
    expect(screen.getByText("Resolve 1 conflict to continue")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Abort merge" }));
    expect(onAbortMerge).toHaveBeenCalled();
  });

  it("shows rebase step and plural conflicts", () => {
    const onAbortRebase = vi.fn();
    render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={{ currentStep: 2, totalSteps: 5 }}
        conflictCount={3}
        onAbortMerge={noop}
        onAbortRebase={onAbortRebase}
      />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Rebasing, step 2 of 5");
    expect(screen.getByText("Resolve 3 conflicts to continue")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Abort rebase" }));
    expect(onAbortRebase).toHaveBeenCalled();
  });

  it.each([
    ["CherryPick", "Cherry-picking", "Abort cherry-pick"],
    ["Revert", "Reverting", "Abort revert"],
    ["Merge", "Merging", "Abort merge"],
  ] as const)("labels a paused %s", (operation, label, abort) => {
    const onAbortMerge = vi.fn();
    render(
      <OperationStatusStrip
        merging
        operation={operation}
        rebaseProgress={null}
        conflictCount={1}
        onAbortMerge={onAbortMerge}
        onAbortRebase={() => {}}
      />,
    );
    expect(screen.getByText(label)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: abort }));
    expect(onAbortMerge).toHaveBeenCalled();
  });

  it.each([
    ["CherryPick", "Cherry-pick already applied", "This cherry-pick's", "Abort cherry-pick"],
    ["Revert", "Revert already applied", "This revert's", "Abort revert"],
    ["Merge", "Merge already applied", "This merge's", "Abort merge"],
  ] as const)("says a leftover %s is already applied (#240)", (operation, label, noun, abort) => {
    const onAbortMerge = vi.fn();
    render(
      <OperationStatusStrip
        merging
        operation={operation}
        operationLeftover
        rebaseProgress={null}
        conflictCount={0}
        onAbortMerge={onAbortMerge}
        onAbortRebase={noop}
      />,
    );
    const strip = screen.getByRole("status");
    expect(within(strip).getByText(label)).toBeInTheDocument();
    expect(strip).toHaveTextContent(
      `${noun} changes are already in the last commit. Git's state for it was left behind. Your next commit or amend clears it, and so does Abort.`,
    );
    fireEvent.click(within(strip).getByRole("button", { name: abort }));
    expect(onAbortMerge).toHaveBeenCalled();
  });

  it("shows sequence progress with Continue and Abort", () => {
    const onContinueSequence = vi.fn();
    const onAbortSequence = vi.fn();
    const onAbortMerge = vi.fn();
    render(
      <OperationStatusStrip
        merging
        operation="CherryPick"
        rebaseProgress={null}
        sequence={{ kind: "CherryPick", currentStep: 2, totalSteps: 5, currentCommit: "c" }}
        conflictCount={1}
        onAbortMerge={onAbortMerge}
        onAbortRebase={noop}
        onContinueSequence={onContinueSequence}
        onAbortSequence={onAbortSequence}
      />,
    );
    const strip = screen.getByRole("status", { name: "Operation status" });
    expect(strip).toHaveTextContent("Cherry-picking 2/5");
    const cont = within(strip).getByRole("button", { name: "Continue cherry-pick" });
    expect(cont).toHaveAttribute("aria-disabled", "true");
    expect(cont).toHaveAccessibleDescription("Resolve 1 conflict to continue");
    fireEvent.click(within(strip).getByRole("button", { name: "Abort cherry-pick" }));
    expect(onAbortSequence).toHaveBeenCalled();
    expect(onAbortMerge).not.toHaveBeenCalled();
    expect(onContinueSequence).not.toHaveBeenCalled();
  });

  it("shows a sequence stopped by an error (no merge state) and enables Continue", () => {
    const onContinueSequence = vi.fn();
    render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={null}
        sequence={{ kind: "Revert", currentStep: 3, totalSteps: 3, currentCommit: "c" }}
        conflictCount={0}
        onAbortMerge={noop}
        onAbortRebase={noop}
        onContinueSequence={onContinueSequence}
        onAbortSequence={noop}
      />,
    );
    expect(screen.getByRole("status", { name: "Operation status" })).toHaveTextContent("Reverting 3/3");
    fireEvent.click(screen.getByRole("button", { name: "Continue revert" }));
    expect(onContinueSequence).toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Abort revert" })).toBeInTheDocument();
  });

  it("disables sequence Continue and Abort while an action is pending", () => {
    render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={null}
        sequence={{ kind: "CherryPick", currentStep: 1, totalSteps: 2, currentCommit: "c" }}
        conflictCount={0}
        pending
        onAbortMerge={noop}
        onAbortRebase={noop}
        onContinueSequence={noop}
        onAbortSequence={noop}
      />,
    );
    expect(screen.getByRole("button", { name: "Continue cherry-pick" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("button", { name: "Abort cherry-pick" })).toHaveAttribute("aria-disabled", "true");
  });

  it("says why sequence Continue and Abort can't run while an action is pending, and ignores clicks (#748)", () => {
    const onContinueSequence = vi.fn();
    const onAbortSequence = vi.fn();
    render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={null}
        sequence={{ kind: "CherryPick", currentStep: 1, totalSteps: 2, currentCommit: "c" }}
        conflictCount={0}
        pending
        onAbortMerge={noop}
        onAbortRebase={noop}
        onContinueSequence={onContinueSequence}
        onAbortSequence={onAbortSequence}
      />,
    );
    for (const name of ["Continue cherry-pick", "Abort cherry-pick"]) {
      const button = screen.getByRole("button", { name });
      expect(describedByText(button)).toBe("Another action is in progress.");
      fireEvent.click(button);
    }
    expect(onContinueSequence).not.toHaveBeenCalled();
    expect(onAbortSequence).not.toHaveBeenCalled();
  });

  it("says why an interrupted rebase's and a terminal sequence's Abort can't run while pending (#748)", () => {
    const onAbortRebase = vi.fn();
    const { unmount } = render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={{ currentStep: 1, totalSteps: 2 }}
        rebase={{ branch: "topic", onto: "o", currentStep: 1, totalSteps: 2, editing: null, splitParts: 0, health: { kind: "Diverged", reason: "HeadMoved" } }}
        conflictCount={0}
        pending
        onAbortMerge={noop}
        onAbortRebase={onAbortRebase}
      />,
    );
    const abortRebase = screen.getByRole("button", { name: "Abort rebase" });
    expect(abortRebase).toHaveAttribute("aria-disabled", "true");
    expect(describedByText(abortRebase)).toBe("Another action is in progress.");
    fireEvent.click(abortRebase);
    expect(onAbortRebase).not.toHaveBeenCalled();
    unmount();

    const onAbortTerminalSequence = vi.fn();
    render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={null}
        terminalSequence={{ kind: "CherryPick", pausedOnConflict: false, startedAt: "abc", startedAtSummary: "X", rewinds: true, commitsToRemove: 1 }}
        conflictCount={0}
        pending
        onAbortMerge={noop}
        onAbortRebase={noop}
        onAbortTerminalSequence={onAbortTerminalSequence}
      />,
    );
    const abort = screen.getByRole("button", { name: "Abort cherry-pick" });
    expect(describedByText(abort)).toBe("Another action is in progress.");
    fireEvent.click(abort);
    expect(onAbortTerminalSequence).not.toHaveBeenCalled();
  });

  describe("a stored rebase", () => {
    const rebase = (health: RebaseInfo["health"]): RebaseInfo => ({ branch: "topic", onto: "o", currentStep: 1, totalSteps: 2, health, editing: null, splitParts: 0 });

    it("keeps \"Rebasing <branch> onto <target>, step N of M\" while paused", () => {
      render(
        <OperationStatusStrip
          merging
          operation="CherryPick"
          rebaseProgress={{ currentStep: 1, totalSteps: 2 }}
          rebase={rebase({ kind: "Paused" })}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      expect(screen.getByRole("status")).toHaveTextContent("Rebasing topic onto o, step 1 of 2");
      expect(screen.queryByText(/interrupted/)).toBeNull();
    });

    it("says which commit an edit stop is editing, with Continue and Abort (#882)", () => {
      const onContinueRebase = vi.fn();
      const onAbortRebase = vi.fn();
      render(
        <OperationStatusStrip
          merging
          operation="CherryPick"
          rebaseProgress={{ currentStep: 1, totalSteps: 2 }}
          rebase={{ ...rebase({ kind: "Paused" }), editing: "1a2b3c4d5e6f7081", splitParts: 0 }}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={onAbortRebase}
          onContinueRebase={onContinueRebase}
        />,
      );
      const strip = screen.getByRole("status");
      expect(strip).toHaveTextContent("Editing 1a2b3c4: change the files, then Continue rebase");
      expect(strip).not.toHaveTextContent("Rebasing");
      fireEvent.click(within(strip).getByRole("button", { name: "Continue rebase" }));
      fireEvent.click(within(strip).getByRole("button", { name: "Abort rebase" }));
      expect(onContinueRebase).toHaveBeenCalledTimes(1);
      expect(onAbortRebase).toHaveBeenCalledTimes(1);
    });

    it("names the branch and what it is rebased onto, and the step (#995)", () => {
      const { rerender } = render(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={{ currentStep: 1, totalSteps: 2 }}
          rebase={{ ...rebase({ kind: "Paused" }), branch: "main" }}
          rebaseOnto="feature/x"
          conflictCount={1}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      expect(screen.getByRole("status")).toHaveTextContent("Rebasing main onto feature/x, step 1 of 2");
      // A one-step rebase has no step to count (#994).
      rerender(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={{ currentStep: 1, totalSteps: 1 }}
          rebase={{ ...rebase({ kind: "Paused" }), branch: "main", totalSteps: 1 }}
          rebaseOnto="feature/x"
          conflictCount={1}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      expect(screen.getByText("Rebasing main onto feature/x")).toBeInTheDocument();
      expect(screen.getByRole("status")).not.toHaveTextContent("step");
    });

    it("names an Edit commit… stop's controls after the edit (#994)", () => {
      const onContinueRebase = vi.fn();
      const onAbortRebase = vi.fn();
      render(
        <OperationStatusStrip
          merging
          operation="CherryPick"
          rebaseProgress={{ currentStep: 1, totalSteps: 1 }}
          rebase={{ ...rebase({ kind: "Paused" }), editing: "1a2b3c4d5e6f7081", totalSteps: 1 }}
          editingCommit="1a2b3c4d5e6f7081"
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={onAbortRebase}
          onContinueRebase={onContinueRebase}
        />,
      );
      const strip = screen.getByRole("status");
      expect(strip).toHaveTextContent("Editing 1a2b3c4: change the files, then Finish editing");
      expect(within(strip).queryByRole("button", { name: /^Continue/ })).toBeNull();
      expect(within(strip).queryByRole("button", { name: "Abort rebase" })).toBeNull();
      fireEvent.click(within(strip).getByRole("button", { name: "Finish editing" }));
      fireEvent.click(within(strip).getByRole("button", { name: "Cancel edit" }));
      expect(onContinueRebase).toHaveBeenCalledTimes(1);
      expect(onAbortRebase).toHaveBeenCalledTimes(1);
    });

    it("names a Split commit… stop's controls after the split (#994)", () => {
      render(
        <OperationStatusStrip
          merging
          operation="CherryPick"
          rebaseProgress={{ currentStep: 1, totalSteps: 1 }}
          rebase={{ ...rebase({ kind: "Paused" }), editing: "1a2b3c4d5e6f7081", totalSteps: 1 }}
          splittingCommit="1a2b3c4d5e6f7081"
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
          onContinueRebase={noop}
        />,
      );
      const strip = screen.getByRole("status");
      expect(strip).toHaveTextContent("Splitting 1a2b3c4: commit each part, then Finish split");
      expect(within(strip).getByRole("button", { name: "Finish split" })).toBeInTheDocument();
      expect(within(strip).getByRole("button", { name: "Cancel split" })).toBeInTheDocument();
    });

    it("says why an edit stop can't go on without a message, as the dock did (#995)", () => {
      const onContinueRebase = vi.fn();
      render(
        <OperationStatusStrip
          merging
          operation="CherryPick"
          rebaseProgress={{ currentStep: 1, totalSteps: 1 }}
          rebase={{ ...rebase({ kind: "Paused" }), editing: "1a2b3c4d5e6f7081", totalSteps: 1 }}
          editingCommit="1a2b3c4d5e6f7081"
          continueBlockedReason="Write a commit message."
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
          onContinueRebase={onContinueRebase}
        />,
      );
      const finish = screen.getByRole("button", { name: "Finish editing" });
      expect(finish).toHaveAttribute("aria-disabled", "true");
      expect(finish).toHaveAccessibleDescription("Write a commit message.");
      fireEvent.click(finish);
      expect(onContinueRebase).not.toHaveBeenCalled();
    });

    it("shows the interrupted label and reason for a diverged rebase", () => {
      const onAbortRebase = vi.fn();
      const reasons = [
        ["HeadMoved", "HEAD was moved outside Browsitory."],
        ["BranchMoved", "topic was changed outside Browsitory."],
        ["BranchMissing", "topic was deleted outside Browsitory."],
        ["OtherOperation", "Another git operation is in progress."],
      ] as const;
      for (const [reason, text] of reasons) {
        const { unmount } = render(
          <OperationStatusStrip
            merging={false}
            operation={null}
            rebaseProgress={{ currentStep: 1, totalSteps: 2 }}
            rebase={rebase({ kind: "Diverged", reason })}
            conflictCount={0}
            onAbortMerge={noop}
            onAbortRebase={onAbortRebase}
          />,
        );
        const strip = screen.getByRole("status");
        expect(strip).toHaveTextContent("Rebase of topic interrupted");
        expect(strip).toHaveTextContent(text);
        expect(within(strip).queryByRole("button", { name: /continue/i })).toBeNull();
        const abort = within(strip).getByRole("button", { name: "Abort rebase" });
        expect(abort).toHaveAttribute("title", "Stops the rebase. HEAD stays where it is.");
        fireEvent.click(abort);
        unmount();
      }
      expect(onAbortRebase).toHaveBeenCalledTimes(4);
    });
  });

  describe("a rebase or git am started in a terminal (#263)", () => {
    const rebase: TerminalRebase = { kind: "Rebase", branch: "topic", onto: "abc", currentStep: 2, totalSteps: 3 };

    it("shows a rebase paused on a conflict as a rebase, not a merge, with no buttons", () => {
      // git wrote MERGE_MSG for the conflicted step, so `merging` is true.
      render(
        <OperationStatusStrip
          merging
          operation={null}
          rebaseProgress={null}
          terminalRebase={rebase}
          conflictCount={1}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      const strip = screen.getByRole("status");
      expect(strip).toHaveTextContent("Rebasing topic, step 2 of 3 (started in a terminal)");
      expect(strip).toHaveTextContent("Resolve 1 conflict, then run git rebase --continue in the terminal.");
      expect(strip).not.toHaveTextContent("Merging");
      expect(within(strip).queryByRole("button")).toBeNull();
    });

    it("shows a rebase stopped without conflicts, and git am", () => {
      const { rerender } = render(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={null}
          terminalRebase={rebase}
          bisect={{ startedFrom: "main", termBad: "bad", termGood: "good", bad: null, good: [], skipped: [], firstBad: null, possibleFirstBad: [], progress: null, terminalOnly: false }}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      expect(screen.getByRole("status")).toHaveTextContent(
        "Continue or abort it there with git rebase --continue or git rebase --abort.",
      );
      rerender(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={null}
          terminalRebase={{ kind: "Am", branch: "", onto: "", currentStep: 1, totalSteps: 2 }}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      const strip = screen.getByRole("status");
      expect(strip).toHaveTextContent("Applying patches, 1 of 2 (started in a terminal)");
      expect(strip).toHaveTextContent("Continue or abort it there with git am --continue or git am --abort.");
      expect(within(strip).queryByRole("button")).toBeNull();
    });
  });

  describe("a bisect started in a terminal (#250)", () => {
    it("shows a bisect only a terminal continues with Reset only (#1278)", () => {
      const onBisectReset = vi.fn();
      render(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={null}
          bisect={{ startedFrom: "main", termBad: "bad", termGood: "good", bad: null, good: [], skipped: [], firstBad: null, possibleFirstBad: [], progress: null, terminalOnly: true }}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
          onBisectMark={vi.fn()}
          onBisectReset={onBisectReset}
        />,
      );
      const strip = screen.getByRole("status");
      expect(within(strip).getByText("Bisecting (started from main)")).toBeInTheDocument();
      expect(strip).toHaveTextContent("Started with options only git bisect in a terminal continues.");
      expect(within(strip).getAllByRole("button").map((button) => button.textContent)).toEqual(["Reset bisect"]);
      fireEvent.click(within(strip).getByRole("button", { name: "Reset bisect" }));
      expect(onBisectReset).toHaveBeenCalled();
    });

    it("names a commit it started from by its short id", () => {
      render(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={null}
          bisect={{ startedFrom: "0123456789abcdef0123456789abcdef01234567", termBad: "bad", termGood: "good", bad: null, good: [], skipped: [], firstBad: null, possibleFirstBad: [], progress: null, terminalOnly: false }}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      expect(screen.getByText("Bisecting (started from 0123456)")).toBeInTheDocument();
    });

    it("says only Bisecting when the start is unknown", () => {
      render(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={null}
          bisect={{ startedFrom: "", termBad: "bad", termGood: "good", bad: null, good: [], skipped: [], firstBad: null, possibleFirstBad: [], progress: null, terminalOnly: false }}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      expect(screen.getByText("Bisecting")).toBeInTheDocument();
    });

    it("a merge during a bisect shows the merge", () => {
      const onAbortMerge = vi.fn();
      render(
        <OperationStatusStrip
          merging
          operation="Merge"
          rebaseProgress={null}
          bisect={{ startedFrom: "main", termBad: "bad", termGood: "good", bad: null, good: [], skipped: [], firstBad: null, possibleFirstBad: [], progress: null, terminalOnly: false }}
          conflictCount={1}
          onAbortMerge={onAbortMerge}
          onAbortRebase={noop}
        />,
      );
      const strip = screen.getByRole("status");
      expect(strip).toHaveTextContent("Merging");
      expect(strip).not.toHaveTextContent("Bisecting");
      fireEvent.click(within(strip).getByRole("button", { name: "Abort merge" }));
      expect(onAbortMerge).toHaveBeenCalled();
    });
  });

  describe("a sequence started in a terminal (#258, #253)", () => {
    const terminal = (overrides: Partial<TerminalSequence> = {}): TerminalSequence => ({
      kind: "CherryPick",
      pausedOnConflict: false,
      startedAt: "abc",
      startedAtSummary: "X",
      rewinds: true,
      commitsToRemove: 1,
      ...overrides,
    });

    it("between steps: label, text and Abort", () => {
      const onAbortTerminalSequence = vi.fn();
      render(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={null}
          terminalSequence={terminal()}
          bisect={{ startedFrom: "main", termBad: "bad", termGood: "good", bad: null, good: [], skipped: [], firstBad: null, possibleFirstBad: [], progress: null, terminalOnly: false }}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
          onAbortTerminalSequence={onAbortTerminalSequence}
        />,
      );
      const strip = screen.getByRole("status");
      expect(within(strip).getByText("Cherry-pick paused in a terminal")).toBeInTheDocument();
      expect(strip).toHaveTextContent("Run git cherry-pick --continue there to apply the remaining commits.");
      expect(within(strip).queryByRole("button", { name: /^Continue/ })).toBeNull();
      fireEvent.click(within(strip).getByRole("button", { name: "Abort cherry-pick" }));
      expect(onAbortTerminalSequence).toHaveBeenCalledTimes(1);
    });

    it("a revert between steps says revert", () => {
      render(
        <OperationStatusStrip
          merging={false}
          operation={null}
          rebaseProgress={null}
          terminalSequence={terminal({ kind: "Revert" })}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
          onAbortTerminalSequence={noop}
        />,
      );
      expect(screen.getByText("Revert paused in a terminal")).toBeInTheDocument();
      expect(screen.getByRole("status")).toHaveTextContent("Run git revert --continue there");
      expect(screen.getByRole("button", { name: "Abort revert" })).toBeInTheDocument();
    });

    it("paused on a conflict: the step's strip, its Abort ends the whole sequence", () => {
      const onAbortMerge = vi.fn();
      const onAbortTerminalSequence = vi.fn();
      render(
        <OperationStatusStrip
          merging
          operation="CherryPick"
          rebaseProgress={null}
          terminalSequence={terminal({ pausedOnConflict: true })}
          conflictCount={1}
          onAbortMerge={onAbortMerge}
          onAbortRebase={noop}
          onAbortTerminalSequence={onAbortTerminalSequence}
        />,
      );
      const strip = screen.getByRole("status");
      expect(within(strip).getByText("Cherry-picking (started in a terminal)")).toBeInTheDocument();
      expect(strip).toHaveTextContent("Resolve 1 conflict to continue");
      fireEvent.click(within(strip).getByRole("button", { name: "Abort cherry-pick" }));
      expect(onAbortTerminalSequence).toHaveBeenCalledTimes(1);
      expect(onAbortMerge).not.toHaveBeenCalled();
    });

    it("a merge during a terminal sequence shows the merge", () => {
      const onAbortMerge = vi.fn();
      render(
        <OperationStatusStrip
          merging
          operation="Merge"
          rebaseProgress={null}
          terminalSequence={terminal()}
          conflictCount={1}
          onAbortMerge={onAbortMerge}
          onAbortRebase={noop}
          onAbortTerminalSequence={noop}
        />,
      );
      const strip = screen.getByRole("status");
      expect(strip).toHaveTextContent("Merging");
      fireEvent.click(within(strip).getByRole("button", { name: "Abort merge" }));
      expect(onAbortMerge).toHaveBeenCalled();
    });

    it("a stored sequence still wins", () => {
      render(
        <OperationStatusStrip
          merging
          operation="CherryPick"
          rebaseProgress={null}
          sequence={{ kind: "CherryPick", currentStep: 2, totalSteps: 3, currentCommit: "c" }}
          terminalSequence={terminal({ pausedOnConflict: true })}
          conflictCount={0}
          onAbortMerge={noop}
          onAbortRebase={noop}
          onAbortTerminalSequence={noop}
        />,
      );
      expect(screen.getByText("Cherry-picking 2/3")).toBeInTheDocument();
      expect(screen.queryByText(/started in a terminal/)).toBeNull();
    });
  });

  describe("context and next steps (#665)", () => {
    it("names what a merge merges into which branch, with Go to conflict", () => {
      const onGoToConflict = vi.fn();
      render(
        <OperationStatusStrip
          merging
          operation="Merge"
          mergeMessage={"Merge branch 'feature/x'\n\n# Conflicts:\n#\ta.txt\n"}
          currentBranch="main"
          rebaseProgress={null}
          conflictCount={2}
          onGoToConflict={onGoToConflict}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      expect(screen.getByText("Merging feature/x into main")).toBeInTheDocument();
      fireEvent.click(screen.getByRole("button", { name: "Go to conflict" }));
      expect(onGoToConflict).toHaveBeenCalledOnce();
    });

    it("says where a cherry-pick lands, and offers Go to conflict only while there are conflicts", () => {
      render(
        <OperationStatusStrip
          merging
          operation="CherryPick"
          currentBranch="main"
          rebaseProgress={null}
          conflictCount={0}
          onGoToConflict={noop}
          onAbortMerge={noop}
          onAbortRebase={noop}
        />,
      );
      expect(screen.getByText("Cherry-picking onto main")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Go to conflict" })).toBeNull();
    });

    it("offers Continue next to Abort rebase, unavailable with the reason while conflicts remain", () => {
      const onContinueRebase = vi.fn();
      const props = {
        merging: false,
        operation: null,
        rebaseProgress: { currentStep: 1, totalSteps: 2 },
        onContinueRebase,
        onAbortMerge: noop,
        onAbortRebase: noop,
      };
      const { rerender } = render(<OperationStatusStrip {...props} conflictCount={1} />);
      const blocked = screen.getByRole("button", { name: "Continue rebase" });
      expect(blocked).toHaveAttribute("aria-disabled", "true");
      expect(blocked).toHaveAccessibleDescription("Resolve 1 conflict to continue");
      fireEvent.click(blocked);
      expect(onContinueRebase).not.toHaveBeenCalled();

      rerender(<OperationStatusStrip {...props} conflictCount={0} />);
      fireEvent.click(screen.getByRole("button", { name: "Continue rebase" }));
      expect(onContinueRebase).toHaveBeenCalledOnce();
      expect(screen.getByRole("button", { name: "Abort rebase" })).toBeInTheDocument();
    });
  });
});

describe("Continue names what it continues, as the palette does (#990)", () => {
  const stored: RebaseInfo = {
    branch: "topic",
    onto: "o",
    currentStep: 1,
    totalSteps: 2,
    health: { kind: "Paused" },
    editing: null,
    splitParts: 0,
  };

  it.each([
    ["CherryPick", "Continue cherry-pick"],
    ["Revert", "Continue revert"],
  ] as const)("a %s sequence's Continue is %s", (kind, name) => {
    const onContinueSequence = vi.fn();
    render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={null}
        sequence={{ kind, currentStep: 1, totalSteps: 2, currentCommit: "c" }}
        conflictCount={0}
        onAbortMerge={noop}
        onAbortRebase={noop}
        onContinueSequence={onContinueSequence}
        onAbortSequence={noop}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name }));
    expect(onContinueSequence).toHaveBeenCalledOnce();
  });

  it("a rebase's Continue is Continue rebase, also at a planner's edit stop", () => {
    const onContinueRebase = vi.fn();
    const { rerender } = render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={{ currentStep: 1, totalSteps: 2 }}
        rebase={stored}
        conflictCount={0}
        onAbortMerge={noop}
        onAbortRebase={noop}
        onContinueRebase={onContinueRebase}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Continue rebase" }));
    expect(onContinueRebase).toHaveBeenCalledOnce();

    rerender(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={{ currentStep: 1, totalSteps: 2 }}
        rebase={{ ...stored, editing: "1a2b3c4d5e6f7081" }}
        conflictCount={0}
        onAbortMerge={noop}
        onAbortRebase={noop}
        onContinueRebase={onContinueRebase}
      />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Editing 1a2b3c4: change the files, then Continue rebase");
    expect(screen.getByRole("button", { name: "Continue rebase" })).toBeInTheDocument();
  });
});

describe("OperationStatusStrip — bisect from the app (#1278)", () => {
  const bisect: BisectInfo = {
    startedFrom: "main",
    termBad: "bad",
    termGood: "good",
    bad: "c".repeat(40),
    good: ["a".repeat(40)],
    skipped: [],
    firstBad: null,
    possibleFirstBad: [],
    progress: { revisionsLeft: 3, steps: 2 },
    terminalOnly: false,
  };
  const HEAD = "0123456789abcdef0123456789abcdef01234567";

  function strip(info: BisectInfo, extra: { pending?: boolean } = {}) {
    const onBisectMark = vi.fn();
    const onBisectReset = vi.fn();
    render(
      <OperationStatusStrip
        merging={false}
        operation={null}
        rebaseProgress={null}
        bisect={info}
        headId={HEAD}
        conflictCount={0}
        onAbortMerge={noop}
        onAbortRebase={noop}
        onBisectMark={onBisectMark}
        onBisectReset={onBisectReset}
        {...extra}
      />,
    );
    const element = screen.getByRole("status");
    const buttons = () => within(element).getAllByRole("button").map((button) => button.textContent);
    return { element, buttons, onBisectMark, onBisectReset };
  }

  it("tests HEAD with Good, Bad, Skip and Reset, saying how far it is", () => {
    const { element, buttons, onBisectMark, onBisectReset } = strip(bisect);
    expect(element).toHaveTextContent("Testing 0123456: 3 revisions left after this, about 2 steps.");
    expect(buttons()).toEqual(["Good", "Bad", "Skip", "Reset bisect"]);
    fireEvent.click(within(element).getByRole("button", { name: "Good" }));
    expect(onBisectMark).toHaveBeenLastCalledWith("Good", HEAD);
    fireEvent.click(within(element).getByRole("button", { name: "Bad" }));
    expect(onBisectMark).toHaveBeenLastCalledWith("Bad", HEAD);
    fireEvent.click(within(element).getByRole("button", { name: "Skip" }));
    expect(onBisectMark).toHaveBeenLastCalledWith("Skip", HEAD);
    fireEvent.click(within(element).getByRole("button", { name: "Reset bisect" }));
    expect(onBisectReset).toHaveBeenCalled();
  });

  it("says one revision and one step in the singular", () => {
    const { element } = strip({ ...bisect, progress: { revisionsLeft: 1, steps: 1 } });
    expect(element).toHaveTextContent("Testing 0123456: 1 revision left after this, about 1 step.");
  });

  it("names the buttons after the bisect's terms", () => {
    const { buttons } = strip({ ...bisect, termBad: "new", termGood: "old" });
    expect(buttons()).toEqual(["Old", "New", "Skip", "Reset bisect"]);
  });

  it("tests HEAD without counts when it isn't the commit git would test", () => {
    const { element, buttons } = strip({ ...bisect, progress: null });
    expect(element).toHaveTextContent("Testing 0123456.");
    expect(buttons()).toEqual(["Good", "Bad", "Skip", "Reset bisect"]);
  });

  it("asks for the missing good or bad commit, with Reset only", () => {
    const { element, buttons } = strip({ ...bisect, good: [], progress: null });
    expect(element).toHaveTextContent("Mark a good commit in the graph.");
    expect(buttons()).toEqual(["Reset bisect"]);
    cleanup();
    const second = strip({ ...bisect, bad: null, progress: null });
    expect(second.element).toHaveTextContent("Mark a bad commit in the graph.");
  });

  it("shows the first bad commit once found, with Reset only", () => {
    const { element, buttons } = strip({ ...bisect, firstBad: "f".repeat(40), progress: null });
    expect(element).toHaveTextContent(`First bad commit: ${"f".repeat(7)}`);
    expect(buttons()).toEqual(["Reset bisect"]);
  });

  it("says when only skipped commits are left", () => {
    const { element, buttons } = strip({
      ...bisect,
      possibleFirstBad: ["1".repeat(40), "2".repeat(40), "3".repeat(40)],
      progress: null,
    });
    expect(element).toHaveTextContent("Only skipped commits left: the first bad commit is one of 3.");
    expect(buttons()).toEqual(["Reset bisect"]);
  });

  it("disables its buttons while another action runs, saying why", () => {
    const { element } = strip(bisect, { pending: true });
    for (const name of ["Good", "Bad", "Skip", "Reset bisect"]) {
      expect(within(element).getByRole("button", { name })).toHaveAttribute("aria-disabled", "true");
    }
  });
});
