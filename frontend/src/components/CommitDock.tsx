import { IdentityDialog } from "./IdentityDialog";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import type { GraphCommit, HeadInfo, RepoClient } from "../ipc/RepoClient";
import { messageHistoryEntries, readCommitMessages, recentBranchCommits } from "../lib/commitMessageHistory";
import { isSplitting, rebaseInterruption } from "../lib/operationStatus";
import { readSignOff, writeSignOff } from "../lib/signOff";
import { readCommitAllWhenNothingStaged, subscribeCommitOptions } from "../lib/commitOptions";
import type { CommitBoxPosition } from "../lib/layoutPreferences";
import { useCommitMessageSettingsContext } from "../state/useCommitMessageSettings";
import { useWorkspaceActions } from "../state/useWorkspaceActions";
import { CommitBox, type CommitDraft } from "./CommitBox";
import styles from "./DiffPane.module.css";
import { EditStopPanel } from "./EditStopPanel";
import { HookStatus } from "./HookStatus";

/**
 * The working tree's commit dock: the commit box (message, options, then Commit). While a
 * cherry-pick/revert sequence or a rebase is paused, the operation status strip alone shows its
 * status, Continue and Abort (#995): the dock keeps only an edit stop's message (and a
 * sequence Continue's running hook). While conflicts remain it is one line (#980). Stash is in
 * the repository toolbar (#637). Its actions come from `WorkspaceActionsContext` (#491).
 */
export function CommitDock({
  repoPath,
  client,
  commits,
  branchCommits,
  mergeMessage,
  amendMode,
  headInfo,
  rebaseProgress,
  stagedCount,
  unstagedCount = 0,
  trackedUnstagedCount = 0,
  conflictCount,
  initialCommitDraft,
  focusCommitMessage,
  clearCommitMessage,
  position = "bottom",
}: {
  repoPath: string;
  client: RepoClient;
  /** The loaded history (may be a file history or search results); stands in for
   * `branchCommits` when that is absent. */
  commits?: GraphCommit[];
  /** The graph's commits, for the branch's recent messages and HEAD's author when amending. */
  branchCommits?: GraphCommit[];
  mergeMessage: string | null;
  amendMode: boolean;
  headInfo: HeadInfo;
  rebaseProgress: { currentStep: number; totalSteps: number } | null;
  stagedCount: number;
  /** Unstaged and untracked files: with none, there is nothing to stage either (#1005). */
  unstagedCount?: number;
  /** Unstaged changes to tracked files: what Commit all would take (#1349). */
  trackedUnstagedCount?: number;
  conflictCount: number;
  initialCommitDraft?: CommitDraft;
  focusCommitMessage: boolean;
  clearCommitMessage: string | null;
  /** Below the working-tree changes, pinned to the pane's bottom, or above them, pinned to its top (#1263). */
  position?: CommitBoxPosition;
}) {
  const {
    onRebaseEditMessage,
    onRebaseCommitPart,
    splittingCommit = null,
    onCommit,
    onCommitDraftChange,
    onCommitMessageFocused,
    onCommitMessageCleared,
    commitRequest,
    onCommitRequestHandled,
    commitHooks,
    onSetAmendMode,
    onAmendCommit,
    commitFlow,
  } = useWorkspaceActions();
  const { settings: commitMessageSettings } = useCommitMessageSettingsContext();
  // Sign off (#1299), per repository; the commit and amend actions read it when they send.
  const [signOffRepo, setSignOffRepo] = useState(repoPath);
  const [signOff, setSignOff] = useState(() => readSignOff(repoPath));
  if (signOffRepo !== repoPath) {
    setSignOffRepo(repoPath);
    setSignOff(readSignOff(repoPath));
  }
  const toggleSignOff = useCallback(
    (on: boolean) => {
      writeSignOff(repoPath, on);
      setSignOff(on);
    },
    [repoPath],
  );
  // Commit all (#1349): nothing staged, a tracked file changed, and the preference allows it.
  const commitAllPreferred = useSyncExternalStore(subscribeCommitOptions, readCommitAllWhenNothingStaged);
  const commitAll = commitAllPreferred && stagedCount === 0 && trackedUnstagedCount > 0;
  const loadRecentAuthors = useCallback(() => client.listRecentAuthors(repoPath), [client, repoPath]);
  // `commit.template` (#1276), read again after each commit (HEAD moves) so a changed setting
  // shows; none while it can't be read.
  const [template, setTemplate] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    client.getCommitTemplate(repoPath).then(
      (text) => !cancelled && setTemplate(text),
      () => !cancelled && setTemplate(null),
    );
    return () => {
      cancelled = true;
    };
  }, [client, repoPath, headInfo.headId]);
  // A leftover's message belongs to a commit already made: the next commit is the user's own.
  const seededMergeMessage = headInfo.operationLeftover ? null : mergeMessage;
  const loadMessageHistory = useCallback(
    () =>
      messageHistoryEntries(
        readCommitMessages(repoPath),
        recentBranchCommits(branchCommits ?? commits ?? [], headInfo.headId),
        (commitId) => client.getCommitMessage(repoPath, commitId),
      ),
    [client, repoPath, branchCommits, commits, headInfo.headId],
  );
  // HEAD's author comes from the graph's commits: in file-history or search mode `commits` holds
  // those results, which may not include HEAD (#464).
  const headCommit =
    headInfo.headId === null ? undefined : (branchCommits ?? commits)?.find((c) => c.id === headInfo.headId);
  const headAuthor = headCommit === undefined ? null : { name: headCommit.authorName, email: headCommit.authorEmail };
  const [headMessage, setHeadMessage] = useState<string | null>(null);
  useEffect(() => {
    if (!amendMode || headInfo.headId === null) {
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setHeadMessage(null);
      return;
    }
    let cancelled = false;
    void client.getCommitMessage(repoPath, headInfo.headId).then(
      (text) => !cancelled && setHeadMessage(text),
      () => !cancelled && setHeadMessage(""),
    );
    return () => {
      cancelled = true;
    };
  }, [amendMode, headInfo.headId, client, repoPath]);
  // An Edit step's stop (Edit commit…, #882): the commit's message, editable for the recommit.
  // `original` is what Continue keeps when the text is left as it is.
  const editing = headInfo.rebase?.health.kind === "Paused" ? headInfo.rebase.editing : null;
  const [editMessage, setEditMessage] = useState<{ commitId: string; original: string; text: string } | null>(null);
  useEffect(() => {
    // Whatever was typed for another stop (or before a remount) is not this box's text.
    onRebaseEditMessage?.(null);
    if (editing === null) {
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setEditMessage(null);
      return;
    }
    let cancelled = false;
    void client.getCommitMessage(repoPath, editing).then(
      (text) => !cancelled && setEditMessage({ commitId: editing, original: text, text }),
      // Without the message there is nothing to edit; Continue keeps it.
      () => !cancelled && setEditMessage(null),
    );
    return () => {
      cancelled = true;
    };
  }, [editing, client, repoPath, onRebaseEditMessage]);
  const shownEditMessage = editMessage !== null && editMessage.commitId === editing ? editMessage : null;
  const emptyEditMessage = shownEditMessage !== null && shownEditMessage.text.trim() === "";
  const splitting = isSplitting(headInfo.rebase, splittingCommit);
  const commitPart = async () => {
    if (shownEditMessage === null || onRebaseCommitPart === undefined) return;
    const committed = await onRebaseCommitPart(shownEditMessage.text);
    if (!committed) return;
    // The next part starts from an empty box; Continue then sends no message unless one is typed.
    setEditMessage({ commitId: shownEditMessage.commitId, original: "", text: "" });
    onRebaseEditMessage?.(null);
  };
  return (
    <div
      className={position === "top" ? `${styles.commitDock} ${styles.commitDockTop}` : styles.commitDock}
      role="group"
      aria-label="Commit actions"
      data-position={position}
    >
      {headInfo.sequence !== null ? (
        // A stopped cherry-pick/revert sequence: its Continue commits the resolved step with its
        // MERGE_MSG; while that runs the commit hooks, they show here with Cancel.
        commitHooks?.running != null && <HookStatus running={commitHooks.running} onCancel={commitHooks.onCancel} />
      ) : rebaseProgress !== null ? (
        // An edit stop's message for the recommit (#882); nothing at any other stop.
        editing !== null &&
        shownEditMessage !== null && (
          <EditStopPanel
            label={`${splitting ? "Splitting" : "Editing"} ${editing.slice(0, 7)}`}
            splitting={splitting}
            message={{
              value: shownEditMessage.text,
              onChange: (text) => {
                setEditMessage({ ...shownEditMessage, text });
                onRebaseEditMessage?.(text === shownEditMessage.original ? null : text);
              },
            }}
            commitPart={
              onRebaseCommitPart === undefined
                ? undefined
                : {
                    onCommit: () => void commitPart(),
                    disabled: emptyEditMessage || rebaseInterruption(headInfo.rebase) !== undefined,
                  }
            }
          />
        )
      ) : conflictCount > 0 ? (
        // Until the conflicts are resolved the commit box is one line, and the merge editor gets
        // the room (#980); the strip says how many are left and offers Abort (#995).
        <p className={styles.commitDockNote}>Commit once every conflict is resolved.</p>
      ) : (
        <CommitBox
          onCommit={onCommit}
          stagedCount={stagedCount}
          branchName={commitFlow?.branch}
          signOff={{ on: signOff, onToggle: toggleSignOff }}
          commitAndPush={
            commitFlow === undefined
              ? undefined
              : { onCommitAndPush: commitFlow.onCommitAndPush, disabledReason: commitFlow.commitAndPushReason }
          }
          disabled={stagedCount === 0 && !commitAll}
          commitAll={commitAll}
          commitRequest={commitRequest ?? null}
          onCommitRequestHandled={onCommitRequestHandled}
          // Nothing to stage on a clean tree, so it doesn't ask for that (#1005).
          disabledReason={unstagedCount > 0 ? "Stage changes to commit." : "Nothing to commit."}
          // A pending squash merge pre-fills the message too, but there is no merge to abort.
          initialMessage={seededMergeMessage ?? headInfo.squashMessage ?? undefined}
          template={template}
          // Co-authors for a squash message, not for git's merge/pick/revert message (#142).
          initialMessageIsSquash={seededMergeMessage === null && headInfo.squashMessage !== null}
          initialDraft={initialCommitDraft}
          onDraftChange={onCommitDraftChange}
          focusMessage={focusCommitMessage}
          onFocusMessageHandled={onCommitMessageFocused}
          hooks={
            commitHooks === undefined
              ? undefined
              : {
                  installed: headInfo.commitHooks.length > 0,
                  // The worker lists `pre-merge-commit` only when the commit will run it.
                  merging: headInfo.commitHooks.includes("pre-merge-commit"),
                  ...commitHooks,
                }
          }
          clearMessage={clearCommitMessage}
          onClearMessageHandled={onCommitMessageCleared}
          messageSettings={commitMessageSettings}
          loadRecentAuthors={loadRecentAuthors}
          loadMessageHistory={loadMessageHistory}
          amend={{
            // A leftover merge/pick/revert doesn't block amend: the backend clears it first (#240).
            available:
              headInfo.headId !== null &&
              (headInfo.operationLeftover || (headInfo.operation === null && mergeMessage === null)) &&
              headInfo.sequence === null &&
              headInfo.terminalRebase === null,
            on: amendMode,
            headMessage,
            pushed: headInfo.headPushed,
            onToggle: onSetAmendMode,
            onAmend: onAmendCommit,
            headAuthor,
          }}
        />
      )}
      {commitFlow?.identity.required === true && (
        <IdentityDialog
          retrying={commitFlow.identity.retrying}
          onSave={commitFlow.identity.onSave}
          onCancel={commitFlow.identity.onCancel}
        />
      )}
    </div>
  );
}
