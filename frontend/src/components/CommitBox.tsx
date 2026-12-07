import { useEffect, useId, useRef, useState, type CSSProperties, type FocusEvent, type KeyboardEvent } from "react";
import { X } from "lucide-react";
import {
  DEFAULT_COMMIT_MESSAGE_SETTINGS,
  type AmendOptions,
  type CommitMessageSettings,
  type SignatureInput,
  type Trailer,
} from "../ipc/RepoClient";
import type { MessageHistoryEntry } from "../lib/commitMessageHistory";
import { commitLabel } from "../lib/commitLabel";
import { coAuthorTrailers, formatPerson, parsePerson, sameEmail } from "../lib/people";
import type { CommitMode } from "../lib/commitOptions";
import { CoAuthorPicker } from "./CoAuthorPicker";
import { ContextMenu, type ContextMenuItem } from "./primitives/ContextMenu";
import { Field } from "./primitives/Field";
import { SplitButton } from "./primitives/SplitButton";
import { Toolbar } from "./primitives/Toolbar";
import { HookStatus } from "./HookStatus";
import { shortcutLabel, withShortcutLabel } from "../lib/keybindings";
import { useKeymap } from "../lib/keymap";
import styles from "./CommitBox.module.css";

/**
 * Everything `CommitBox` needs to pick up where it left off after a remount: the typed message
 * and the merge pre-fill it last auto-seeded (see `lastSeeded` below — restoring only the message
 * would make a restored merge pre-fill look like a user edit, so it would never be cleared).
 */
export interface CommitDraft {
  message: string;
  lastSeeded: string;
  /**
   * The pre-amend draft while amend mode has swapped it out for HEAD's message (null/absent
   * otherwise). Persisted so a remount while amending can't lose it.
   */
  stashed?: string | null;
  /** Co-author chips; they become `Co-authored-by:` trailers on commit/amend. */
  coAuthors?: SignatureInput[];
  /** The pre-amend chips while amend mode has swapped them out (null/absent otherwise). */
  stashedCoAuthors?: SignatureInput[] | null;
  /** The amend Author field's text once edited (null/absent: HEAD's author). */
  amendAuthor?: string | null;
}

const NO_PEOPLE: SignatureInput[] = [];

/** One ruler: a faint dotted 1px line (CommitBox.module.css sizes and repeats it). */
const RULER_LINE = "linear-gradient(to bottom, var(--color-input-border) 25%, transparent 25%)";

/** A history entry's menu label: its summary, cut so a long one doesn't widen the menu. */
const HISTORY_LABEL_LENGTH = 72;
function historyLabel(summary: string): string {
  const chars = [...summary];
  return chars.length > HISTORY_LABEL_LENGTH ? `${chars.slice(0, HISTORY_LABEL_LENGTH - 1).join("")}…` : summary;
}

export function CommitBox({
  onCommit,
  disabled,
  disabledReason,
  initialMessage,
  initialMessageIsSquash = false,
  template = null,
  initialDraft,
  onDraftChange,
  amend,
  focusMessage = false,
  onFocusMessageHandled,
  hooks,
  clearMessage = null,
  onClearMessageHandled,
  messageSettings = DEFAULT_COMMIT_MESSAGE_SETTINGS,
  loadRecentAuthors,
  loadMessageHistory,
  stagedCount,
  branchName,
  commitAndPush,
  signOff,
  commitAll = false,
  commitRequest = null,
  onCommitRequestHandled,
}: {
  /**
   * Resolves `true` once the commit landed. The message (and the co-author chips) are cleared
   * only then (and only if not edited meanwhile), so a failed commit — e.g. a failing pre-commit
   * hook — keeps them. `trailers` are the chips as `Co-authored-by` trailers. `mode` (#1349):
   * Commit all or Commit with no changes; absent for a commit of what is staged.
   */
  onCommit: (message: string, trailers: Trailer[], mode?: CommitMode) => Promise<boolean>;
  /**
   * The button commits every change to a tracked file (`git commit -a`, #1349): nothing is
   * staged and the owner's preference allows it. `disabled` doesn't hold it back.
   */
  commitAll?: boolean;
  /**
   * The palette's one-shot request to commit in `mode` (#1349): run with the typed message, or
   * answered by focusing the empty field; `onCommitRequestHandled` then lets the owner reset it.
   */
  commitRequest?: CommitMode | null;
  onCommitRequestHandled?: () => void;
  /**
   * "Recent messages": earlier messages to fill the box with, read each time the menu opens;
   * omit to hide the menu. Filling replaces the text, which Ctrl/Cmd+Z in the field or "Restore
   * message" undoes until the field is edited.
   */
  loadMessageHistory?: () => MessageHistoryEntry[];
  /** Recent authors for "Add co-author"; omit to hide co-authors. */
  loadRecentAuthors?: () => Promise<SignatureInput[]>;
  disabled: boolean;
  /** Visible explanation shown while `disabled` blocks Commit. */
  disabledReason?: string;
  initialMessage?: string;
  /**
   * `initialMessage` is a pending squash merge's message (#142): co-authors can still be added
   * to it. A merge's or a paused cherry-pick's or revert's message hides them.
   */
  initialMessageIsSquash?: boolean;
  /**
   * The repository's `commit.template` (#1276): an empty box starts with it, as `git commit`'s
   * editor does, while no `initialMessage` is seeded; unchanged it counts as no message.
   */
  template?: string | null;
  /**
   * Draft to start from on mount (read once, like `useState`'s initial value). `App` keeps one per
   * repo so switching tabs — which unmounts the inactive tab's whole workspace (PERF-001) — or
   * viewing a commit and coming back doesn't throw away a half-typed message.
   */
  initialDraft?: CommitDraft;
  /** Called with the current draft whenever it changes, so the owner can hand it back on remount. */
  onDraftChange?: (draft: CommitDraft) => void;
  /**
   * One-shot request to focus the message field (e.g. "Edit commit message…"). Honored once the
   * amend prefill, if amending, is in; `onFocusMessageHandled` then lets the owner clear it.
   */
  focusMessage?: boolean;
  onFocusMessageHandled?: () => void;
  /** Commit hooks: the "Skip hooks" toggle (only when installed) and the running hook's status. */
  hooks?: {
    installed: boolean;
    /** The commit concludes a clean merge and runs `pre-merge-commit` instead of `pre-commit`. */
    merging?: boolean;
    skip: boolean;
    onToggleSkip: (on: boolean) => void;
    running: { operationId: string; hook: string } | null;
    onCancel: () => void;
  };
  /**
   * One-shot request to clear the message, carrying the committed text (a commit retried from the
   * hook-failure dialog landed). Only a field (or stashed pre-amend draft) still holding exactly
   * that text is cleared, so text typed meanwhile survives. `onClearMessageHandled` then lets the
   * owner reset it.
   */
  clearMessage?: string | null;
  onClearMessageHandled?: () => void;
  /** The summary counter's soft limit and the body ruler (Preferences → Commit message). */
  messageSettings?: CommitMessageSettings;
  /** The staged files the commit takes, for the button's label (#651). */
  stagedCount?: number;
  /** The branch the commit lands on, for the label; `null` on a detached HEAD. */
  branchName?: string | null;
  /**
   * "Commit and push" in the button's menu (#651): resolves like `onCommit`, once the commit
   * landed (the push runs on after). `disabledReason` disables the item and says why.
   */
  commitAndPush?: {
    onCommitAndPush: (message: string, trailers: Trailer[], mode?: CommitMode) => Promise<boolean>;
    disabledReason: string | null;
  };
  /**
   * "Sign off" in the button's menu (#1299): the repository's choice to add the committer's
   * `Signed-off-by` to every commit and amend, which the owner sends; omit to hide it.
   */
  signOff?: { on: boolean; onToggle: (on: boolean) => void };
  /** Amend-last-commit mode; omit to hide the toggle entirely. */
  amend?: {
    /** headId !== null && no operation in progress. */
    available: boolean;
    on: boolean;
    /** HEAD's message, loaded when `on` flips true; null while loading. */
    headMessage: string | null;
    pushed: boolean;
    onToggle: (on: boolean) => void;
    /** Resolves `true` once amended; Amend is disabled while it runs. */
    onAmend: (message: string, options: AmendOptions) => Promise<boolean>;
    /** HEAD's author, prefilled in the Author field; null when unknown (not in the graph). */
    headAuthor?: SignatureInput | null;
  };
}) {
  useKeymap();
  // Every mounted tab has a commit box (#1135).
  const disabledReasonId = useId();
  const messageHintId = useId();
  const [message, setMessage] = useState(initialDraft?.message ?? "");
  // Tracks the last `initialMessage` value that was auto-seeded into `message`, so we can tell
  // "user hasn't touched the field since it was seeded" (message === lastSeeded) apart from "user
  // edited it" (message !== lastSeeded) — and only ever overwrite the former.
  const [lastSeeded, setLastSeeded] = useState(initialDraft?.lastSeeded ?? "");

  const [stashedDraft, setStashedDraft] = useState<string | null>(initialDraft?.stashed ?? null);
  const [coAuthors, setCoAuthors] = useState<SignatureInput[]>(initialDraft?.coAuthors ?? NO_PEOPLE);
  const [stashedCoAuthors, setStashedCoAuthors] = useState<SignatureInput[] | null>(
    initialDraft?.stashedCoAuthors ?? null,
  );
  // The amend Author field's text; null shows HEAD's author.
  const [amendAuthor, setAmendAuthor] = useState<string | null>(initialDraft?.amendAuthor ?? null);
  const [authorError, setAuthorError] = useState(false);

  // Write-through rather than lifting the state itself: the owner only needs the value back on
  // the next mount, and making it controlled from `App` would re-render the whole workspace on
  // every keystroke.
  useEffect(() => {
    onDraftChange?.({ message, lastSeeded, stashed: stashedDraft, coAuthors, stashedCoAuthors, amendAuthor });
  }, [message, lastSeeded, stashedDraft, coAuthors, stashedCoAuthors, amendAuthor, onDraftChange]);

  // The commit template stands in when no merge message is seeded (#1276).
  const seed = initialMessage ?? template ?? undefined;
  // Seeds the field when a merge starts or when the pre-fill message changes to a different
  // merge's message, and clears it when a merge ends — but in every case only if the field still
  // holds exactly what was last auto-seeded, so a user's own edit is never clobbered.
  useEffect(() => {
    if (
      seed !== undefined &&
      message === lastSeeded &&
      seed !== lastSeeded
    ) {
      // Deliberate seed write, not a synchronization loop.
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setMessage(seed);
      setLastSeeded(seed);
    } else if (seed === undefined && message === lastSeeded && lastSeeded !== "") {
      // Merge ended (abort or otherwise) — clear the pre-fill, but only if the user hasn't typed
      // something different in the meantime.
      setMessage("");
      setLastSeeded("");
    }
  }, [seed, message, lastSeeded]);

  // Entering amend mode swaps the typed draft out for HEAD's message; leaving it puts the draft
  // back untouched, so toggling never loses a half-typed message.
  // Amend mode is only effective while it's actually available (e.g. not mid-merge).
  const amendOn = amend !== undefined && amend.on && amend.available;
  const headMessage = amend?.headMessage ?? null;
  // The co-author chips are swapped the same way: amend starts with none.
  useEffect(() => {
    if (amendOn && stashedDraft === null && headMessage !== null) {
      // Deliberate seed write: entering amend mode swaps the draft out for HEAD's message.
      // eslint-disable-next-line react-hooks/set-state-in-effect
      setStashedDraft(message);
      setMessage(headMessage);
      setStashedCoAuthors(coAuthors);
      setCoAuthors(NO_PEOPLE);
    } else if (!amendOn && stashedDraft !== null) {
      setMessage(stashedDraft);
      setStashedDraft(null);
      setCoAuthors(stashedCoAuthors ?? NO_PEOPLE);
      setStashedCoAuthors(null);
      setAmendAuthor(null);
      setAuthorError(false);
    }
  }, [amendOn, headMessage, stashedDraft, message, coAuthors, stashedCoAuthors]);

  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const focusReady = !amendOn || stashedDraft !== null;
  useEffect(() => {
    if (!focusMessage || !focusReady) return;
    textareaRef.current?.focus();
    onFocusMessageHandled?.();
  }, [focusMessage, focusReady, onFocusMessageHandled]);

  // Read by the clear request below, which must not re-run on every keystroke.
  const latest = useRef({ message, stashedDraft });
  useEffect(() => {
    latest.current = { message, stashedDraft };
  }, [message, stashedDraft]);

  useEffect(() => {
    if (clearMessage === null) return;
    // One-shot clear requested by the owner, acknowledged right away. The chips that went with
    // the committed message go too.
    const { message: shown, stashedDraft: stashed } = latest.current;
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setMessage((current) => (current === clearMessage ? "" : current));
    setStashedDraft((draft) => (draft === clearMessage ? "" : draft));
    if (shown === clearMessage) setCoAuthors(NO_PEOPLE);
    if (stashed === clearMessage) setStashedCoAuthors(NO_PEOPLE);
    setLastSeeded("");
    onClearMessageHandled?.();
  }, [clearMessage, onClearMessageHandled]);

  // True while a commit (and its hooks) is in flight, so Commit cannot be pressed twice now that
  // the message stays in the field until the commit lands.
  const [submitting, setSubmitting] = useState(false);

  // A merge/pick/revert message is git's: no co-authors are added to it. A squash message is
  // the start of the user's own commit, which may have co-authors (#142).
  const showCoAuthors = loadRecentAuthors !== undefined && (initialMessage === undefined || initialMessageIsSquash);
  const headAuthor = amend?.headAuthor ?? null;
  const headAuthorText = headAuthor === null ? "" : formatPerson(headAuthor);
  const authorText = amendAuthor ?? headAuthorText;

  // An unchanged template is no message, as `git commit` refuses one (#1276). A seeded merge
  // message is git's own and commits as it is.
  const unchangedTemplate =
    initialMessage === undefined && template !== null && message.trim() === template.trim();
  const noMessage = message.trim() === "" || (!amendOn && unchangedTemplate);

  // The button's own mode: Commit all while it applies (#1349).
  const buttonMode: CommitMode | undefined = commitAll ? "all" : undefined;
  const commitIfReady = (
    submit: (message: string, trailers: Trailer[], mode?: CommitMode) => Promise<boolean> = onCommit,
    mode: CommitMode | undefined = buttonMode,
  ) => {
    const submittedCoAuthors = coAuthors;
    const trailers = showCoAuthors ? coAuthorTrailers(submittedCoAuthors) : [];
    if (amendOn) {
      if (submitting || message.trim() === "") {
        return;
      }
      // Blank or unchanged keeps HEAD's author; anything else must be `Name <email>`.
      let author: SignatureInput | null = null;
      if (authorText.trim() !== "" && authorText.trim() !== headAuthorText) {
        author = parsePerson(authorText);
        if (author === null) {
          setAuthorError(true);
          return;
        }
      }
      // Leave message and stash alone: on success amend mode turns off and the stashed draft
      // is restored; on failure the typed message stays put.
      setSubmitting(true);
      void amend.onAmend(message, { author, trailers }).finally(() => setSubmitting(false));
      return;
    }
    // Commit all and Commit with no changes don't need anything staged.
    if ((disabled && mode === undefined) || submitting || noMessage) {
      return;
    }
    const submitted = message;
    setSubmitting(true);
    void (mode === undefined ? submit(submitted, trailers) : submit(submitted, trailers, mode))
      .then((ok) => {
        if (!ok) return;
        // Only clear what was committed: text typed (or chips changed) while the commit (and its
        // hooks) ran stays.
        setMessage((current) => (current === submitted ? "" : current));
        setCoAuthors((current) => (current === submittedCoAuthors ? NO_PEOPLE : current));
        setLastSeeded("");
      })
      .finally(() => setSubmitting(false));
  };

  // The palette's request (#1349) runs with the box as it is when it arrives.
  const runRequest = useRef<(mode: CommitMode) => void>(() => {});
  useEffect(() => {
    runRequest.current = (mode) => {
      if (noMessage || amendOn) textareaRef.current?.focus();
      else commitIfReady(onCommit, mode);
    };
  });
  useEffect(() => {
    if (commitRequest === null) return;
    runRequest.current(commitRequest);
    onCommitRequestHandled?.();
  }, [commitRequest, onCommitRequestHandled]);

  // Code points of the first line, as most tools count a summary.
  const summaryLength = [...message.split(/\r?\n/, 1)[0]].length;
  const summaryLimit = messageSettings.summaryLimit;
  const summaryOver = summaryLength > summaryLimit;
  // A column ruler only lines up in a monospace font, so the field switches to one while shown.
  // One background layer per column (#1259); size, repeat and attachment repeat for each.
  const rulerColumns = messageSettings.bodyRulers;
  const ruler =
    messageSettings.showRuler && rulerColumns.length > 0
      ? {
          "data-ruler": "true",
          "data-ruler-columns": rulerColumns.join(" "),
          style: {
            "--ruler-lines": rulerColumns.map(() => RULER_LINE).join(", "),
            "--ruler-positions": rulerColumns.map((column) => `calc(var(--space-2) + ${column}ch) 0`).join(", "),
          } as CSSProperties,
        }
      : {};

  // The text a history pick replaced, offered back until the field changes again.
  const [replaced, setReplaced] = useState<{ previous: string; inserted: string } | null>(null);
  const canRestore = replaced !== null && message === replaced.inserted;
  const fillFromHistory = (text: string) => {
    const previous = latest.current.message;
    textareaRef.current?.focus();
    if (text === previous) return;
    setReplaced({ previous, inserted: text });
    setMessage(text);
  };
  const restoreReplaced = () => {
    if (replaced === null || message !== replaced.inserted) return;
    setMessage(replaced.previous);
    setReplaced(null);
    textareaRef.current?.focus();
  };
  const [historyMenu, setHistoryMenu] = useState<{
    x: number;
    y: number;
    returnFocusTo: HTMLElement;
    items: ContextMenuItem[];
  } | null>(null);
  const openHistoryMenu = (button: HTMLElement) => {
    if (loadMessageHistory === undefined) return;
    const labels = new Set<string>();
    const items: ContextMenuItem[] = [];
    for (const entry of loadMessageHistory()) {
      const label = historyLabel(entry.summary);
      if (labels.has(label)) continue;
      labels.add(label);
      items.push({
        label,
        title:
          entry.source === "recorded"
            ? "Committed here earlier"
            : entry.shortId === undefined
              ? "A recent commit on this branch"
              : `Commit ${entry.shortId} on this branch`,
        onSelect: () => {
          void entry.load().then(fillFromHistory, () => fillFromHistory(entry.summary));
        },
      });
    }
    const rect = button.getBoundingClientRect();
    setHistoryMenu({
      x: rect.left,
      y: rect.bottom,
      returnFocusTo: button,
      items: items.length > 0 ? items : [{ label: "No earlier messages", onSelect: () => {}, disabled: true }],
    });
  };

  // Compact until the message field has focus (#1003): one line and Commit, so the diff above
  // keeps the room. It stays open while focus is anywhere in the box or anything is in it (a
  // message, chips, amend), so nothing the user typed or chose is hidden. Focus landing on Commit
  // or its menu doesn't open it: the button would move away from under the pointer mid-click.
  const rootRef = useRef<HTMLDivElement | null>(null);
  const commitRowRef = useRef<HTMLDivElement | null>(null);
  const [focused, setFocused] = useState(false);
  const [pickingCoAuthor, setPickingCoAuthor] = useState(false);
  const expanded =
    focused ||
    message !== "" ||
    amendOn ||
    coAuthors.length > 0 ||
    pickingCoAuthor ||
    historyMenu !== null ||
    canRestore;
  const handleBlur = (event: FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (next instanceof Node && rootRef.current?.contains(next) === true) return;
    setFocused(false);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
      event.preventDefault();
      commitIfReady();
    } else if (
      canRestore &&
      (event.metaKey || event.ctrlKey) &&
      !event.shiftKey &&
      !event.altKey &&
      event.key.toLowerCase() === "z"
    ) {
      // The field's own undo can't see a replacement React made: undo it here.
      event.preventDefault();
      restoreReplaced();
    }
  };

  const emptyMessage = noMessage;
  const buttonDisabled = submitting || emptyMessage || (!amendOn && disabled && !commitAll);
  const showDisabledReason = !amendOn && disabled && !commitAll && disabledReason !== undefined;
  // Without a message Commit is disabled too: say so, unless a stronger reason is shown (#651).
  const showEmptyHint = !amendOn && emptyMessage && !showDisabledReason;
  const describedBy = showDisabledReason ? disabledReasonId : showEmptyHint ? messageHintId : undefined;
  // The button's menu (#651, #1003): Commit and push, amend mode, co-authors and Sign off. While
  // amending, the button amends and the menu keeps co-authors and Sign off.
  const coAuthorItem: ContextMenuItem[] = showCoAuthors
    ? [{ label: "Add co-author…", onSelect: () => setPickingCoAuthor(true) }]
    : [];
  const signOffItem: ContextMenuItem[] =
    signOff === undefined
      ? []
      : [
          {
            label: "Sign off",
            checked: signOff.on,
            title: "Add Signed-off-by with your name and email, as git commit -s does",
            onSelect: () => signOff.onToggle(!signOff.on),
          },
        ];
  // Commit with no changes (#1349): offered where the owner says what is staged, enabled with a
  // message and nothing staged, as `git commit --allow-empty` records HEAD's files unchanged.
  const emptyCommitReason =
    stagedCount !== undefined && stagedCount > 0
      ? "Unstage your changes first: a commit with no changes takes none."
      : emptyMessage
        ? "Write a commit message first."
        : null;
  const emptyCommitItems: ContextMenuItem[] =
    stagedCount === undefined
      ? []
      : [
          {
            label: "Commit with no changes (empty)",
            disabled: emptyCommitReason !== null,
            title: emptyCommitReason ?? "Commit with the same files as the last commit, as git commit --allow-empty",
            onSelect: () => commitIfReady(onCommit, "empty"),
          },
          ...(commitAndPush === undefined
            ? []
            : [
                {
                  label: "Commit with no changes and push",
                  disabled: emptyCommitReason !== null || commitAndPush.disabledReason !== null,
                  title: emptyCommitReason ?? commitAndPush.disabledReason ?? undefined,
                  onSelect: () => commitIfReady(commitAndPush.onCommitAndPush, "empty"),
                },
              ]),
        ];
  const menuItems: ContextMenuItem[] = amendOn
    ? [...coAuthorItem, ...signOffItem]
    : [
        ...(commitAndPush === undefined
          ? []
          : [
              {
                label: "Commit and push",
                disabled: commitAndPush.disabledReason !== null,
                title: commitAndPush.disabledReason ?? undefined,
                onSelect: () => commitIfReady(commitAndPush.onCommitAndPush),
              },
            ]),
        ...emptyCommitItems,
        ...(amend?.available === true ? [{ label: "Amend last commit", onSelect: () => amend.onToggle(true) }] : []),
        ...coAuthorItem,
        ...signOffItem,
      ];
  const buttonLabel = amendOn
    ? "Amend"
    : commitAll
      ? `Commit all${branchName == null ? "" : ` to ${branchName}`}`
      : commitLabel(stagedCount, branchName);
  const buttonTitle = commitAll && !amendOn ? "Stage every change to a tracked file and commit, as git commit -a" : buttonLabel;

  return (
    <div
      ref={rootRef}
      className={expanded ? styles.box : `${styles.box} ${styles.collapsed}`}
      onBlur={handleBlur}
    >
      <textarea
        ref={textareaRef}
        className={styles.textarea}
        rows={expanded ? 4 : 1}
        value={message}
        onChange={(event) => {
          setMessage(event.target.value);
          setReplaced(null);
        }}
        onFocus={() => setFocused(true)}
        onKeyDown={handleKeyDown}
        placeholder="Commit message"
        aria-label="Commit message"
        spellCheck={messageSettings.spellCheck}
        {...ruler}
      />
      {expanded && (
        <div className={styles.messageTools}>
          <span
            aria-label="Summary length"
            className={styles.counter}
            data-over={summaryOver ? "true" : undefined}
            title={summaryOver ? `Many tools cut summaries longer than ${summaryLimit} characters.` : undefined}
          >
            Summary {summaryLength}/{summaryLimit}
          </span>
          {canRestore && (
            <button type="button" className={styles.historyButton} onClick={restoreReplaced} title={withShortcutLabel("Undo the pick", shortcutLabel("undo"))}>
              Restore message
            </button>
          )}
          {loadMessageHistory !== undefined && (
            <button
              type="button"
              className={styles.historyButton}
              aria-haspopup="menu"
              aria-expanded={historyMenu !== null}
              title="Fill the box with an earlier commit message"
              onClick={(event) => {
                const button = event.currentTarget;
                if (historyMenu !== null) {
                  button.focus({ preventScroll: true });
                  setHistoryMenu(null);
                  return;
                }
                openHistoryMenu(button);
              }}
            >
              Recent messages
            </button>
          )}
          {historyMenu !== null && (
            <ContextMenu
              x={historyMenu.x}
              y={historyMenu.y}
              returnFocusTo={historyMenu.returnFocusTo}
              items={historyMenu.items}
              onClose={() => setHistoryMenu(null)}
            />
          )}
        </div>
      )}
      {showCoAuthors && coAuthors.length > 0 && (
        <ul className={styles.chips} aria-label="Co-authors">
          {coAuthors.map((person) => (
            <li key={person.email.toLowerCase()} className={styles.chip}>
              <span>{formatPerson(person)}</span>
              <button
                type="button"
                className={styles.chipRemove}
                aria-label={`Remove co-author ${person.name}`}
                onClick={() => setCoAuthors((current) => current.filter((p) => !sameEmail(p, person)))}
              >
                <X size={12} aria-hidden="true" />
              </button>
            </li>
          ))}
        </ul>
      )}
      {showCoAuthors && pickingCoAuthor && (
        <CoAuthorPicker
          load={loadRecentAuthors}
          exclude={coAuthors}
          onPick={(person) =>
            setCoAuthors((current) => (current.some((p) => sameEmail(p, person)) ? current : [...current, person]))
          }
          anchor={{ ref: commitRowRef, onClose: () => setPickingCoAuthor(false), returnFocusTo: textareaRef }}
        />
      )}
      {amendOn && (
        <Field label="Author" error={authorError ? "Use the form Name <email>." : null} className={styles.authorField}>
          {(props) => (
            <input
              {...props}
              type="text"
              spellCheck={false}
              placeholder="Keep original author"
              value={authorText}
              onChange={(event) => {
                setAmendAuthor(event.target.value);
                setAuthorError(false);
              }}
            />
          )}
        </Field>
      )}
      {/* Why Commit is disabled: muted, like the empty-message hint, not a warning (#1005). */}
      {showDisabledReason && (
        <p id={disabledReasonId} className={styles.hint}>
          {disabledReason}
        </p>
      )}
      {showEmptyHint && (
        <p id={messageHintId} className={styles.hint}>
          Write a commit message to commit.
        </p>
      )}
      {hooks?.installed === true && (
        <label
          className={styles.amendToggle}
          title={`Skip the ${hooks.merging === true ? "pre-merge-commit" : "pre-commit"} and commit-msg hooks for the next commit (--no-verify)`}
        >
          <input type="checkbox" checked={hooks.skip} onChange={(event) => hooks.onToggleSkip(event.target.checked)} />
          Skip hooks
        </label>
      )}
      {amendOn && amend?.pushed === true && (
        <p className={styles.reason}>Already pushed — you'll need to force push.</p>
      )}
      {hooks?.running != null && <HookStatus running={hooks.running} onCancel={hooks.onCancel} />}
      <div ref={commitRowRef} className={styles.commitRow}>
        <Toolbar>
          {menuItems.length > 0 ? (
            <SplitButton
              label={buttonLabel}
              onClick={() => commitIfReady()}
              disabled={buttonDisabled}
              menuDisabled={submitting}
              title={buttonTitle}
              menuTitle={amendOn ? "More amend options" : "More commit options"}
              className={styles.commitButton}
              chevronClassName={styles.commitButton}
              describedBy={describedBy}
              action={amendOn ? "amend" : "commit"}
              menuLabel="More commit options"
              items={menuItems}
            />
          ) : (
            <button
              className={styles.commitButton}
              onClick={() => commitIfReady()}
              disabled={buttonDisabled}
              aria-describedby={describedBy}
              data-action={amendOn ? "amend" : "commit"}
            >
              {buttonLabel}
            </button>
          )}
          {amendOn && amend !== undefined && (
            <button type="button" onClick={() => amend.onToggle(false)}>
              Cancel amend
            </button>
          )}
        </Toolbar>
      </div>
    </div>
  );
}
