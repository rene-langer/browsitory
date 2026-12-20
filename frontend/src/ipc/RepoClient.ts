import { DEFAULT_DIFF_SETTINGS } from "./generated/wire-constants";

export type StatusKind = "New" | "Modified" | "Deleted" | "Renamed" | "TypeChange" | "Conflicted";

export interface StatusEntry {
  /** For a rename, the new path. */
  path: string;
  /** A staged rename's old path; `null` for every other entry. Unstaged moves show as a
   * `Deleted` plus a `New` entry, like `git status`. */
  oldPath: string | null;
  staged: boolean;
  kind: StatusKind;
  /**
   * An untracked folder with more than 500 files, listed as one entry (#845): `path` ends in `/`,
   * `listUntrackedFolder` lists its files. Absent on every other entry.
   */
  untrackedFolder?: boolean;
  /**
   * The external filter driver (git-crypt, Git LFS) Browsitory can't run (#1087), on an unstaged
   * file under it: Browsitory can't tell whether it really changed, and refuses to stage it.
   * Absent on every other entry.
   */
  externalFilter?: string;
  /**
   * The working-tree-encoding (`UTF-16LE-BOM`, …) Browsitory can't convert (#1156), on an unstaged
   * file that uses it: as with `externalFilter`, it refuses to stage it. Absent on every other
   * entry.
   */
  workingTreeEncoding?: string;
  /**
   * `true` on the unstaged entry of a file added with `git add -N` (#1173): tracked, as git's
   * ` A`, so not untracked. Absent on every other entry.
   */
  intentToAdd?: boolean;
  /**
   * The custom merge driver (`merge.<name>.driver`, such as `ours`) Browsitory doesn't run
   * (#1165), on a conflicted file whose `merge` attribute names one: the file is left conflicted
   * for you to resolve. Absent on every other entry.
   */
  mergeDriver?: string;
  /**
   * `true` on a conflicted file whose file on disk git's rerere resolved with a resolution
   * recorded earlier (#1404): no conflict markers are left, and marking it resolved keeps that
   * resolution. Also `true` on a staged file whose content such a resolution gave
   * (`rerere.autoUpdate` staged it, #1421). Absent on every other entry.
   */
  reusedResolution?: boolean;
  /**
   * `true` on the conflicted or staged entry of a file git's rerere recorded the conflict of
   * and records the resolution of at the next commit (`git rerere status`, #1420). Absent on
   * every other entry.
   */
  recordingResolution?: boolean;
  /**
   * `true` on an entry whose file name isn't valid UTF-8 (#1354): `path` is git's quoting of it
   * (`caf\351.txt`), a name to show, so Browsitory offers no action on it. Absent on every other
   * entry.
   */
  nonUtf8Path?: boolean;
  /**
   * A tracked file's index mode (#1399): `true` for 100755, `false` for 100644. Absent for an
   * untracked file, a staged deletion, a conflict, a symbolic link, a submodule and an
   * intent-to-add entry.
   */
  indexExecutable?: boolean;
}

export type DiffLineOrigin = "Add" | "Remove" | "Context";

export interface DiffLine {
  origin: DiffLineOrigin;
  content: string;
}

/**
 * How the two sides are lined up (#469): Myers (`Default`), `Patience` or `Minimal`. libgit2 has
 * no histogram.
 */
export type DiffAlgorithm = "Default" | "Patience" | "Minimal";
export const DIFF_ALGORITHM_VALUES: readonly DiffAlgorithm[] = ["Default", "Patience", "Minimal"];

/** The view settings every diff request carries; the saved `DiffSettings` hold them too. */
export interface DiffViewOptions {
  ignoreWhitespace: boolean;
  contextLines: number;
  algorithm: DiffAlgorithm;
}

export interface DiffOptions extends DiffViewOptions {
  /**
   * "Load diff anyway" (#1066): diff the file whatever its size. Absent, a file over the
   * backend's limit rejects with kind `DiffTooLarge`.
   */
  noSizeLimit?: boolean;
}

/**
 * The options a displayed hunk was read with. Hunk and line actions re-diff with exactly these to
 * find the hunk again (another context or algorithm can split, merge or move hunks), so they must
 * be the displayed diff's, never the current settings.
 */
export interface HunkOptions {
  contextLines: number;
  algorithm: DiffAlgorithm;
}

/** Diff line wrapping: always, never, or `Auto` (see `lib/wordWrap.ts`). */
export type WordWrap = "Auto" | "On" | "Off";
export const WORD_WRAP_VALUES: readonly WordWrap[] = ["Auto", "On", "Off"];

export interface DiffSettings extends DiffViewOptions {
  syntaxHighlight: boolean;
  wordWrap: WordWrap;
  /** Faint markers for spaces, tabs and carriage returns in diff lines (#616); display only. */
  showWhitespace: boolean;
  /** Untracked files load at once in the uncommitted changes (#623); off, only when asked for (#639). */
  expandUntracked: boolean;
  /** The diff layout's Auto shows split from this width on, in px (#1256); see `AUTO_SPLIT_WIDTHS`. */
  autoSplitWidth: number;
}

// The backend's limits and defaults (#497), generated from the Rust constants:
// `DEFAULT_DIFF_SETTINGS`, `MAX_CONTEXT_LINES` and `WHOLE_FILE_CONTEXT_LINES`, which is
// `DiffOptions.contextLines` for "Show whole file" (#444): the backend then returns every line of
// the file in one hunk. Any other value above `MAX_CONTEXT_LINES` is clamped to it. Hunk and line
// actions on such a diff pass the same value, as they do for any other context.
export {
  AUTO_SPLIT_WIDTHS,
  CODE_FONT_SIZES,
  COMMIT_MESSAGE_COLUMNS,
  DEFAULT_APPEARANCE_SETTINGS,
  DEFAULT_COMMIT_MESSAGE_SETTINGS,
  DEFAULT_DIFF_SETTINGS,
  DEFAULT_FETCH_SETTINGS,
  DEFAULT_UPDATE_SETTINGS,
  MAX_BODY_RULERS,
  MAX_CONTEXT_LINES,
  SEARCH_KEYS,
  TAB_SIZES,
  WHOLE_FILE_CONTEXT_LINES,
} from "./generated/wire-constants";
export const DEFAULT_DIFF_OPTIONS: DiffOptions = {
  ignoreWhitespace: DEFAULT_DIFF_SETTINGS.ignoreWhitespace,
  contextLines: DEFAULT_DIFF_SETTINGS.contextLines,
  algorithm: DEFAULT_DIFF_SETTINGS.algorithm,
};
/** A whole-file diff longer than this many lines falls back to the normal context. */
export const WHOLE_FILE_LINE_LIMIT = 10000;

/**
 * Commit message editor settings (`[commit_message]`); columns are clamped to
 * `COMMIT_MESSAGE_COLUMNS`. `bodyRulers` is one column or several (#1259), each drawn as its own
 * line while `showRuler` is on; `spellCheck` asks the webview to check the message's spelling.
 */
export interface CommitMessageSettings {
  summaryLimit: number;
  bodyRulers: number[];
  showRuler: boolean;
  spellCheck: boolean;
}

/**
 * The user's keyboard shortcuts (`[keybindings]`, #898): each shortcut the user changed, by id,
 * with its keys as names ("mod+shift+k", "F4"); an empty list is a shortcut without keys
 * (`lib/keymap.ts`). VSCode's own keybindings apply in the extension (#900).
 */
export interface KeybindingSettings {
  overrides: { [key in string]: Array<string> };
}

/** Fetch settings (`[fetch]`): the app-wide "Fetch automatically" interval, 0 for off. */
export interface FetchSettings {
  autoFetchMinutes: number;
}

/** The interface text scale (`--text-*`, see `styles/tokens.css`). */
export type UiSize = "Small" | "Normal" | "Large";
export const UI_SIZE_VALUES: readonly UiSize[] = ["Small", "Normal", "Large"];

/** How dates are shown (#675): `2026-11-11 14:05`, or the system's short date and time. */
export type DateFormat = "Iso" | "System";
export const DATE_FORMAT_VALUES: readonly DateFormat[] = ["Iso", "System"];

/**
 * 12- or 24-hour times (#1255). `System` follows the date format: the locale's clock with the
 * system date format, 24 hours with ISO dates.
 */
export type TimeFormat = "System" | "H12" | "H24";
export const TIME_FORMAT_VALUES: readonly TimeFormat[] = ["System", "H12", "H24"];

/**
 * Appearance settings (`[appearance]`, #615): `codeFont` and `codeFontSize` are `null` for the
 * built-in look; sizes are clamped to `CODE_FONT_SIZES` and `TAB_SIZES`. Applied by
 * `lib/appearance.ts`.
 */
export interface AppearanceSettings {
  codeFont: string | null;
  codeFontSize: number | null;
  uiSize: UiSize;
  tabSize: number;
  dateFormat: DateFormat;
  /** Always sent by the backend; absent reads as `System`. */
  timeFormat?: TimeFormat;
}

/** An installed font family (#858): the name CSS knows it by, and whether it's monospaced. */
export interface FontFamily {
  name: string;
  monospace: boolean;
}

/**
 * Update settings (`[updates]`, desktop app only, #630): `checkAutomatically` checks for a new
 * version at start and every few hours; off, only "Check for updates" checks.
 */
export interface UpdateSettings {
  checkAutomatically: boolean;
}

/**
 * The running system, for the updater's minimum-system check (#1513): `os` is `"macos"`,
 * `"windows"` or `"linux"`; `version` the macOS version, the Windows `major.minor.build`, or the
 * glibc version on Linux, `null` when it couldn't be read.
 */
export interface SystemVersion {
  os: string;
  version: string | null;
}

/** A `Key: value` line for a commit message's trailer block, e.g. `Co-authored-by`. */
export interface Trailer {
  key: string;
  value: string;
}
/** A person: an amend author override, or one of the recent authors. */
export interface SignatureInput {
  name: string;
  email: string;
}
/** Amend extras: `author: null` keeps HEAD's author. */
export interface AmendOptions {
  author: SignatureInput | null;
  trailers: Trailer[];
  /**
   * Reword… on HEAD (#981): only the message changes; HEAD's tree stays, so staged changes stay
   * staged and out of the commit. `author` and `trailers` are then ignored.
   */
  messageOnly?: boolean;
  /** The committer's `Signed-off-by` after the trailers (#1299); not with `messageOnly`. */
  signOff?: boolean;
}

/**
 * One side of a file for the image preview. `Loaded.base64` is the bytes; `mime` is the image
 * type sniffed from them by the backend (`null`: not a PNG, JPEG, GIF, WebP or SVG).
 */
export type FileSide =
  | { kind: "Missing" }
  | { kind: "TooLarge"; size: number }
  | { kind: "Loaded"; size: number; base64: string; mime: string | null };
export interface FileSides {
  old: FileSide;
  new: FileSide;
}

/** What a commit's tree entry is (#446). `Executable`: a file with the executable bit. */
export type TreeEntryKind = "Folder" | "File" | "Executable" | "Symlink" | "Submodule";
/** One entry of a commit's tree; `path` is repository-relative, `size` `null` for folders and submodules. */
export interface TreeEntry {
  path: string;
  name: string;
  kind: TreeEntryKind;
  size: number | null;
}
/** One folder of a commit's tree, or a filter's matches (`truncated`: there were more). */
export interface TreeListing {
  entries: TreeEntry[];
  truncated: boolean;
}
/**
 * A file's content at a commit for the read-only viewer (#446). Files over 2 MB are `TooLarge`;
 * a binary file's bytes come only when they are a previewable image (`Image`).
 */
export type FileContent =
  | { kind: "Text"; size: number; text: string }
  | { kind: "Image"; size: number; base64: string; mime: string }
  | { kind: "Binary"; size: number }
  | { kind: "TooLarge"; size: number };

/** An archive's format (#1303); a picked file name ending in `.zip`, `.tar.gz` or `.tgz` wins. */
export type ArchiveFormat = "Zip" | "TarGz";
/** What "Export as archive…" writes (#1303): a commit, or one folder of it (`folder`). */
export interface ArchiveRequest {
  /** Chosen by the caller; the progress events carry it. */
  operationId: string;
  commitId: string;
  folder: string | null;
  /** The folder every path goes in, `""` for none (`git archive --prefix`). */
  prefix: string;
  format: ArchiveFormat;
  /** The file name the save dialog offers. */
  suggestedName: string;
}
/** A finished export: where it went, its format and how many files (and symlinks) it holds. */
export interface ArchiveOutcome {
  path: string;
  format: ArchiveFormat;
  files: number;
}
/** An export's progress: files (and symlinks) written so far, of `total`. */
export interface ArchiveProgress {
  operationId: string;
  done: number;
  total: number;
}

export interface DiffHunk {
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  lines: DiffLine[];
}

export interface BranchInfo {
  name: string;
  isCurrent: boolean;
  // The backend always sends these three; optional so older fixtures stay valid.
  /** `<remote>/<branch>` from branch config, even when never fetched; null without upstream. */
  upstream?: string | null;
  /** Commits to push / to pull against the tracking ref; null when unknown (no upstream or never fetched). */
  ahead?: number | null;
  behind?: number | null;
  /** The upstream's tracking ref is gone: deleted on the remote and pruned (`[gone]`, #1318). */
  upstreamGone?: boolean;
  /** The upstream as git names it (`%(upstream:short)`, #1412); null without one. */
  trackingName?: string | null;
}

/** A local branch whose upstream is gone, offered by Clean up branches (#1318). */
export interface GoneBranch {
  name: string;
  /** `<remote>/<branch>`. */
  upstream: string;
  /** Commits no other branch or tag has. */
  commitsOnly: number;
}

/** What Clean up branches offers (#1318). */
export interface BranchCleanup {
  /** The full ref name the merged branches are merged into; null without a default branch. */
  target: string | null;
  /** The full ref names the target can be picked from. */
  targets: string[];
  /** Local branches merged into `target`. */
  merged: string[];
  /** Local branches whose upstream is gone, not merged into `target`. */
  gone: GoneBranch[];
}

/** A branch tip's committer time, for sorting by date (#1317). */
export interface BranchTipTime {
  /** `refs/heads/<name>` or `refs/remotes/<remote>/<name>`. */
  refName: string;
  /** Seconds since the epoch. */
  time: number;
}

export interface WorktreeInfo {
  name: string;
  path: string;
  head: string | null;
  isMain: boolean;
  isLocked: boolean;
  isPrunable: boolean;
}

export interface SubmoduleInfo {
  path: string;
  url: string | null;
  gitlinkId: string | null;
  initialized: boolean;
  headId: string | null;
  /** The checked-out submodule's folder, which "Open in new tab" opens; `null` until it is checked out (#445). */
  workdir: string | null;
}

export interface ReflogEntry {
  reference: string;
  oldId: string;
  newId: string;
  committerName: string;
  committerEmail: string;
  timestamp: number;
  message: string;
  summary: string | null;
}

export interface RemoteInfo {
  name: string;
  fetchUrl: string;
  pushUrl: string | null;
  authMode: RemoteAuthMode | null;
  authUsername: string | null;
  /** Effective git-config prune default (`remote.<name>.prune`, else `fetch.prune`). Always sent by the backend. */
  prune?: boolean;
  /** The remote fetches one branch only, as a single-branch clone sets it up (#1319); absent otherwise. */
  singleBranch?: boolean;
  /** The repository's page on its forge (#1347); `null` on another host. Always sent by the backend. */
  web?: RemoteWeb | null;
}

/** A forge whose commit, file, line and branch URLs are known (#1347); `Gitea` covers Forgejo. */
export type WebProvider = "GitHub" | "GitLab" | "Bitbucket" | "Gitea";

/** A remote's repository page on its forge (#1347): `https://<host>/<owner>/<name>`, no credentials. */
export interface RemoteWeb {
  provider: WebProvider;
  url: string;
}

export type RemoteAuthMode = "HttpsToken" | "SshAgent";

export interface UpstreamInfo {
  localBranch: string;
  remoteName: string;
  remoteBranch: string;
  // Commits ahead of / behind the remote-tracking ref; null when that ref was never fetched.
  ahead?: number | null;
  behind?: number | null;
  /**
   * The remote Push sends the branch to: `branch.<name>.pushRemote`, else `remote.pushDefault`,
   * else `remoteName` (#1295). Always sent by the backend; missing reads as `remoteName`.
   */
  pushRemote?: string;
  /**
   * Where Push lands on `pushRemote` under `push.default`; null when it does not choose (e.g.
   * `simple` with a differently named upstream) and the UI must ask. Always sent by the backend;
   * see `lib/pushTarget.ts` for how a missing value is read.
   */
  pushBranch?: string | null;
  /**
   * The upstream as git names it (`%(upstream:short)`, #1412): its tracking ref's short name, `main`
   * for a local upstream (`remoteName` "."); null when no fetch refspec maps it. Always sent by the
   * backend; `lib/upstream.ts`'s `upstreamName` reads a missing one.
   */
  trackingName?: string | null;
}

export type OperationKind = "Merge" | "CherryPick" | "Revert";
export interface HeadInfo {
  headId: string | null;
  detachedAt: string | null;
  headPushed: boolean;
  /**
   * With `push.autoSetupRemote`, the remote Push publishes the current branch to, setting its
   * upstream, while it has none (#1296); absent when Push asks where (the Push to… dialog).
   */
  autoPushRemote?: string;
  operation: OperationKind | null;
  /**
   * `operation`'s changes are already in HEAD; only git's state files are left (#240). Abort, the
   * next commit or an amend clears them. The commit box isn't pre-filled with the old message,
   * and amend is available.
   */
  operationLeftover: boolean;
  /** A pending squash merge's message (`SQUASH_MSG`); pre-fills the commit box. */
  squashMessage: string | null;
  /** Installed commit hooks that `noVerify` skips (`pre-commit`, `commit-msg`). */
  commitHooks: string[];
  /** A stopped multi-commit cherry-pick/revert (stored, so it survives a restart). */
  sequence: SequenceProgress | null;
  /** A paused interactive rebase (stored, so it survives a restart). */
  rebase: RebaseInfo | null;
  /**
   * A `git bisect` started in a terminal. Nothing is blocked during it (git allows picks,
   * rebases, reset and commits while bisecting); independent of `operation`, so a merge paused
   * during a bisect has both.
   */
  bisect: BisectInfo | null;
  /**
   * A `git cherry-pick A B C` / `git revert A B` started in a terminal and not finished (#258):
   * paused on a step's conflict (`operation` is then set too) or between steps. Cherry-pick,
   * revert and rebase are refused until it ends; `abortSequence` aborts it.
   */
  terminalSequence: TerminalSequence | null;
  /**
   * A `git rebase` or `git am` started in a terminal and not finished (#263). It is continued or
   * aborted there: Abort merge, picks, reverts, a new rebase, reset and amend are refused until it
   * ends. `operation` stays `null` even when git wrote `MERGE_MSG` for a conflicted step.
   */
  terminalRebase: TerminalRebase | null;
  /** The branch HEAD names while it has no commit yet (a new repository, #983); absent otherwise. */
  unbornBranch?: string;
  /**
   * The external filter drivers (git-crypt, Git LFS) the repository's attributes name, which
   * Browsitory can't run (#1087); absent when there are none.
   */
  externalFilters?: string[];
  /**
   * The working-tree-encodings the repository's attributes name, which Browsitory can't convert
   * (#1156); absent when there are none.
   */
  workingTreeEncodings?: string[];
  /** The repository is shallow (#1319): some of its history isn't downloaded. Absent otherwise. */
  shallow?: boolean;
  /**
   * `status.showUntrackedFiles` is `no` (#1357): the status lists no untracked files, as
   * `git status` doesn't. Absent otherwise.
   */
  untrackedFilesHidden?: boolean;
  /**
   * The repository is a partial clone (#1472): objects it hasn't downloaded can't be read.
   * Absent otherwise.
   */
  partialClone?: boolean;
}
/**
 * A terminal rebase (`kind: "Rebase"`) or `git am` (`"Am"`). `branch` is the rebased branch's short
 * name and `onto` the full id it is rebased onto, both empty when unknown (always for `git am`);
 * `currentStep` is 1-based, both steps 0 when unknown.
 */
export interface TerminalRebase {
  kind: "Rebase" | "Am";
  branch: string;
  onto: string;
  currentStep: number;
  totalSteps: number;
}
/**
 * A terminal sequence. `startedAt` is where it started (full id, `startedAtSummary` its summary).
 * `rewinds`: Abort puts the branch back at `startedAt`, removing `commitsToRemove` commits (as
 * `git cherry-pick --abort`); otherwise HEAD moved since and Abort leaves it.
 */
export interface TerminalSequence {
  kind: SequenceKind;
  pausedOnConflict: boolean;
  startedAt: string;
  startedAtSummary: string;
  rewinds: boolean;
  commitsToRemove: number;
}
/**
 * What the user confirmed before aborting a terminal sequence: `HeadInfo.headId` and the
 * `terminalSequence` fields shown (#281 review).
 */
export interface ConfirmedAbort {
  headId: string;
  startedAt: string;
  rewinds: boolean;
  commitsToRemove: number;
  /** A step was paused on a conflict: the dialog warned that its changes and resolutions go. */
  pausedOnConflict: boolean;
}
/**
 * A bisect in progress, started in the app or a terminal (#1278). `startedFrom` is what Reset
 * returns to: a branch name, or a commit id. `termBad`/`termGood` are "bad"/"good" unless it was
 * started with other terms. `progress` is git's "N revisions left to test after this (roughly M
 * steps)" while HEAD is the commit to test. `terminalOnly`: started with options only a terminal
 * continues; marks are refused, Reset works.
 */
export interface BisectInfo {
  startedFrom: string;
  termBad: string;
  termGood: string;
  bad: string | null;
  good: string[];
  skipped: string[];
  firstBad: string | null;
  possibleFirstBad: string[];
  progress: BisectProgress | null;
  terminalOnly: boolean;
}
export interface BisectProgress {
  revisionsLeft: number;
  steps: number;
}
/** What a commit is marked as in a bisect, in its terms (Good is `termGood`). */
export type BisectMark = "Good" | "Bad" | "Skip";
/** What changed outside Browsitory while a rebase was paused; the rebase can only be aborted. */
export type RebaseDivergence = "HeadMoved" | "BranchMoved" | "BranchMissing" | "OtherOperation";
export type RebaseHealth = { kind: "Paused" } | { kind: "Diverged"; reason: RebaseDivergence };
/** `branch` is the short name; `onto` the full id; `currentStep` is 1-based. */
export interface RebaseInfo {
  branch: string;
  onto: string;
  currentStep: number;
  totalSteps: number;
  health: RebaseHealth;
  /** Full id of the commit an Edit step stopped at (Edit commit…, #882); `null` at any other stop. */
  editing: string | null;
  /** Parts of the edited commit committed so far (Split a commit, #884); 0 when not editing. */
  splitParts: number;
}
/** `restored: false`: the rebase no longer owned HEAD, so HEAD was left where it is. */
export interface RebaseAbort {
  restored: boolean;
}
export type SequenceKind = "CherryPick" | "Revert";
/** `currentStep` is 1-based. */
export interface SequenceProgress {
  kind: SequenceKind;
  currentStep: number;
  totalSteps: number;
  currentCommit: string;
}
/** `skipped`: commits whose changes were already on the branch (their step came out empty). */
export type SequenceOutcome =
  | { kind: "Completed"; applied: number; skipped: string[] }
  | { kind: "Conflicted"; files: string[]; progress: SequenceProgress }
  /**
   * A commit hook failed (Continue's, or a clean step's `prepare-commit-msg`): nothing was
   * committed for that step, which is paused.
   */
  | { kind: "HookFailed"; hook: string; output: string; progress: SequenceProgress }
  /**
   * Cancel was pressed while a step's hooks ran after its commit: that commit (`kept`, its
   * summary) stands and the sequence stopped before `progress.currentCommit`; Continue resumes.
   */
  | { kind: "Stopped"; kept: string; progress: SequenceProgress };
/** `rewound: false`: HEAD had moved since the sequence stopped, so it was left where it is. */
export interface SequenceAbort {
  rewound: boolean;
}
/** Which side's whole file to keep: "Ours" = HEAD (stage 2), "Theirs" = the incoming commit. */
export type ConflictSide = "Ours" | "Theirs";
/** `resolveWholeFiles`' answer (#1395). */
export interface BatchResolution {
  /** The conflicts left as they are: symbolic links and submodules, which only git resolves. */
  leftOut: string[];
}
/** Where an ignore pattern goes (#1394): `.gitignore` at the work tree root, or `.git/info/exclude`. */
export type IgnoreFile = "Shared" | "Local";
/** What `stopTracking` adds to an ignore file once the paths are out of the index (#1394). */
export interface StopTrackingIgnore {
  file: IgnoreFile;
  patterns: string[];
}
/** `getChangeStamp`'s two parts (#650, #685). */
export interface ChangeStamp {
  refs: string;
  workTree: string;
}
/** `getStatusWithStamp`'s answer (#841): what `getStatus` and `getChangeStamp` answer. */
export interface StatusWithStamp {
  status: StatusEntry[];
  stamp: ChangeStamp;
}

export interface UndoState {
  undo: string | null;
  redo: string | null;
  /** The id of the step Undo would take back (#1490), to pass to `undo` as `expected`. */
  undoId?: string;
  /** The latest command that ran but couldn't be recorded for undo (#1490). */
  notRecorded?: NotRecorded;
}
/** A command that ran but couldn't be recorded for undo (#1490); `id` is unique per occurrence. */
export interface NotRecorded {
  id: string;
  label: string;
  message: string;
}
export type UndoOutcome =
  | { kind: "Done"; label: string }
  | { kind: "Nothing" }
  | { kind: "RepositoryChanged"; label: string }
  /** A branch to move, delete or check out is held by a worktree (#291); `message` says how. */
  | { kind: "BranchHeld"; label: string; message: string }
  /** A file the entry didn't store for its size (over 50 MB) changed since (#1065); `message` names it. */
  | { kind: "FileNotSaved"; label: string; message: string }
  | { kind: "OperationInProgress" }
  /** The newest step isn't the one this Undo was meant for (#1490); `label` names the newest. */
  | { kind: "Superseded"; label: string };
/**
 * A single cherry-pick/revert. `HookFailed`: its `prepare-commit-msg` failed (#183); nothing was
 * committed and the pick stays staged and in progress, for the commit box or Abort.
 */
export type PickOutcome =
  | { kind: "Committed"; commitId: string }
  | { kind: "Conflicted"; files: string[] }
  | { kind: "HookFailed"; hook: string; output: string };
/**
 * A cherry-pick or revert without committing (#1350): `Conflicted` stopped at
 * `conflictedCommit`, whose conflicts are in `files`; the commits in `notApplied` came after it.
 */
export type StagedOutcome =
  | { kind: "Staged" }
  | { kind: "Conflicted"; files: string[]; conflictedCommit: string; notApplied: string[] };
/** What `commit` takes besides the message (#1349): `git commit -a` and `--allow-empty`. */
export interface CommitOptions {
  all?: boolean;
  allowEmpty?: boolean;
}
/** A commit/amend result: a failing gate hook resolves `HookFailed` with the hook's output. */
export type CommitOutcome =
  | { kind: "Committed"; commitId: string }
  | { kind: "HookFailed"; hook: string; output: string };
/**
 * The kind of command a hook runs for (#185): `Commit` (commit, amend, a sequence's Continue)
 * shows in the commit box and sequence panel; the others (`post-checkout` after a switch or
 * checkout, `post-merge` after a fast-forward or squash, a cherry-pick's or revert's hooks, the
 * hooks of a patch applied as commits) in the "Hook status" strip.
 */
export type HookSource = "Commit" | "Checkout" | "Merge" | "Pick" | "Patch";
/** A hook starting or finishing; `operationId` is accepted by `cancelTransfer`. */
export interface HookProgress {
  repoPath: string;
  operationId: string;
  hook: string;
  phase: "Started" | "Finished";
  source: HookSource;
}
/**
 * A repository watcher's report (#756), for the path `watchRepo` was called with: `Changed`
 * (something the change stamp reads may have changed) or `Stopped` (the watcher gave up, e.g. the
 * system's watch limit was reached; poll instead).
 */
export type RepoWatchKind = "Changed" | "Stopped";
export interface RepoWatch {
  repoPath: string;
  kind: RepoWatchKind;
}
/**
 * The operation log (#888): what the app ran in a repository, newest first. Kept in memory by the
 * backend, the last 500 per repository, until the app quits; never written to disk.
 */
export type OperationOutcome = "Running" | "Succeeded" | "Stopped" | "Failed" | "Cancelled";
export interface OperationParam {
  name: string;
  value: string;
}
export interface RemoteFailure {
  remoteName: string;
  error: TransferErrorKind;
  message: string;
}
export type ProgramRunStatus = "Succeeded" | "Failed" | "TimedOut" | "Cancelled" | "NotStarted";
/** A program an operation ran (a hook, a signing program), with the end of its output. */
export interface ProgramRun {
  program: string;
  args: string[];
  output: string;
  status: ProgramRunStatus;
}
/** What Run again repeats (#890): the same command with the same parameters. */
export type Rerun =
  | { kind: "Fetch"; remoteName: string; prune: boolean | null }
  | { kind: "FetchAll"; prune: boolean | null }
  | { kind: "Pull" }
  | { kind: "PushCurrentBranch"; remoteName: string; noVerify: boolean }
  | {
      kind: "PushBranch";
      remoteName: string;
      localBranch: string;
      remoteBranch: string;
      setUpstream: boolean;
      noVerify: boolean;
    }
  | { kind: "PushTags"; remoteName: string; names: string[]; noVerify: boolean }
  | { kind: "PushCommit"; remoteName: string; commitId: string; remoteBranch: string | null; noVerify: boolean }
  | { kind: "PushNotes"; remoteName: string; noVerify: boolean }
  /** A user command (#894), by id, on the selection it ran on. */
  | { kind: "UserCommand"; commandId: string; context: UserCommandContext };
export interface OperationLogEntry {
  /** Increasing: a later operation has a larger id. */
  id: number;
  name: string;
  target: string | null;
  params: OperationParam[];
  /** Milliseconds since the Unix epoch. */
  startedAt: number;
  /** `null` while it runs. */
  durationMs: number | null;
  outcome: OperationOutcome;
  /** Why it failed, stopped or was cancelled. */
  message: string | null;
  errorKind: ErrorKind | null;
  transferError: TransferErrorKind | null;
  remoteFailures: RemoteFailure[];
  runs: ProgramRun[];
  /** `null` when the operation can't be run again. */
  rerun: Rerun | null;
}
export interface OperationLogPage {
  /** The repository key `OperationLogChange.repo` names. */
  repo: string;
  entries: OperationLogEntry[];
  hasMore: boolean;
}
/** An entry of `repo`'s log was added or ended. */
export interface OperationLogChange {
  repo: string;
  entryId: number;
}
export type ResetMode = "soft" | "mixed" | "hard";

export type TransferOperation =
  | "Fetch"
  | "FetchAll"
  | "Pull"
  | "PushBranch"
  | "PushTags"
  /** A commit pushed to a remote branch (#1398). */
  | "PushCommit"
  /** The notes ref pushed (#1377). */
  | "PushNotes"
  | "ForcePushBranch"
  | "DeleteRemoteBranch"
  | "DeleteRemoteTag"
  | "Clone"
  /** The quiet Fetch all of the "Fetch automatically" setting (`backgroundFetch`). */
  | "BackgroundFetch";
/** Mirrors `git_core::remote::TransferErrorKind`; the wire value is its Rust variant name. */
export type TransferErrorKind =
  | "NonFastForward"
  | "RejectedRemoteRef"
  | "MissingCredential"
  | "CredentialStoreFailure"
  | "SshAgentFailure"
  | "TransferFailed"
  | "Cancelled"
  | "StaleLease"
  | "HookFailed"
  | "LockHeld"
  /** A plain `http:` remote while a proxy is set, which libgit2 would reach around it (#1312). */
  | "ProxyUnsupported"
  /** The built-in SSH met a host key `known_hosts` doesn't list or contradicts (#1467). */
  | "SshHostKey"
  /** The built-in SSH needs a key file's passphrase, or the one given didn't work (#1467). */
  | "SshKeyPassphrase";

/**
 * Mirrors `repo_service::wire::ErrorKind` (#496): what kind of failure a rejected request was,
 * for the few the UI tells apart. Code switches on it, never on the message text.
 */
export type ErrorKind =
  | "Other"
  | "WorkerStopped"
  | "CredentialStoreFailure"
  | "DirtyWorktree"
  | "PullFailed"
  | "Cancelled"
  | "AddDeleteConflict"
  | "InvalidSearchQuery"
  | "PermissionDenied"
  | "LocalChanges"
  | "MissingIdentity"
  | "RestLeft"
  /** A file's diff over the backend's size limit (#1066); `noSizeLimit` loads it anyway. */
  | "DiffTooLarge"
  /** Blame refused a file over its size limit or a binary file (#1158); the message says which. */
  | "BlameUnavailable"
  /** Another Git program holds a lock file the request had to write (`index.lock`, a ref's), #1033. */
  | "LockHeld"
  /** A fast-forward-only merge refused because the branches have diverged (#1033). */
  | "NotFastForward"
  /** A submodule's server asked for a credential that wasn't saved or typed (#1287). */
  | "MissingCredential"
  /**
   * The `pre-rebase` hook refused a rebase (#1360): the message is the hook's output, and the
   * request can be sent again with `noVerify`.
   */
  | "HookFailed"
  /**
   * An object the request needed isn't in the repository (#1472). In a partial clone the
   * message says the clone hasn't downloaded it and how to get it.
   */
  | "MissingObject";

/** A rejected request as the backend sends it (`repo_service::wire::ErrorDto`). */
export interface RepoErrorPayload {
  kind: ErrorKind;
  message: string;
}

/**
 * `ErrorKind`, plus `TransportLost`: the VSCode extension host lost its sidecar process, so the
 * request never got an answer (JSON-RPC code `-32001`, or a `transportStatus` notification).
 */
export type RepoErrorKind = ErrorKind | "TransportLost";

/**
 * What every `RepoClient` method rejects with when the backend refuses a request (#496).
 * `String(error)` is the backend's message alone, as when Tauri rejected with a bare string.
 */
export class RepoError extends Error {
  readonly kind: RepoErrorKind;
  constructor(kind: RepoErrorKind, message: string) {
    super(message);
    this.name = "RepoError";
    this.kind = kind;
  }
  override toString(): string {
    return this.message;
  }
}

/** The kind of a caught value: a `RepoError`'s, else `"Other"`. */
export function errorKind(error: unknown): RepoErrorKind {
  return error instanceof RepoError ? error.kind : "Other";
}

const ERROR_KINDS: ReadonlySet<string> = new Set<ErrorKind>([
  "Other",
  "WorkerStopped",
  "CredentialStoreFailure",
  "DirtyWorktree",
  "PullFailed",
  "Cancelled",
  "AddDeleteConflict",
  "InvalidSearchQuery",
  "PermissionDenied",
  "LocalChanges",
  "MissingIdentity",
  "RestLeft",
  "DiffTooLarge",
  "BlameUnavailable",
  "LockHeld",
  "NotFastForward",
  "MissingCredential",
  "HookFailed",
  "MissingObject",
]);

/**
 * Reads a backend rejection: a `RepoErrorPayload`, or a bare string (an error Tauri raises
 * itself, such as a bad argument). A kind this frontend doesn't know reads as `"Other"`.
 *
 * The bare strings stay `"Other"` here (#527): Tauri raises them before any command runs (an
 * argument its generated wrapper can't deserialise, an unknown command, an ACL refusal) and
 * sends them through its own `InvokeResolver`, whose responder an app can't wrap, so the
 * backend can't put them in the envelope. They mean the frontend and backend disagree about a
 * command, which no kind-specific remediation fixes.
 */
export function toRepoError(raw: unknown): RepoError {
  if (raw instanceof RepoError) return raw;
  if (typeof raw === "object" && raw !== null && "kind" in raw && "message" in raw) {
    const { kind, message } = raw as { kind: unknown; message: unknown };
    if (typeof message === "string") {
      return new RepoError(typeof kind === "string" && ERROR_KINDS.has(kind) ? (kind as ErrorKind) : "Other", message);
    }
  }
  return new RepoError("Other", raw instanceof Error ? raw.message : String(raw));
}

export interface CloneRequest {
  url: string;
  dest: string;
  branch: string | null;
  recurseSubmodules: boolean;
  https: { username: string; token: string } | null;
  /** Only the latest `depth` commits (#1319, `git clone --depth`); absent for the full history. */
  depth?: number;
  /** Only `branch`, or the remote's default branch (#1319, `git clone --single-branch`). */
  singleBranch?: boolean;
}

export interface CloneOutcome {
  path: string;
  submoduleFailures: string[];
  credentialSaveFailed: boolean;
}

export type CloneErrorKind =
  | "InvalidUrl"
  | "CredentialBearingUrl"
  | "DestNotEmpty"
  | "BranchNotFound"
  | "ShallowNeedsServer"
  | "Cancelled"
  | "AlreadyRepository"
  | "Io"
  | "InitFailed"
  | "CaseCollision"
  | "CasePair"
  | "CaseConfig"
  | "FileInUse"
  // A conflict style written without a value in the user's or the system's Git config (#1189).
  | "ValuelessSetting"
  | TransferErrorKind;

/** Clone/init failure; the backend sends `{ kind, message }` so callers can branch on `kind`. */
export class CloneError extends Error {
  readonly kind: CloneErrorKind;
  constructor(kind: CloneErrorKind, message: string) {
    super(message);
    this.name = "CloneError";
    this.kind = kind;
  }
}

export function toCloneError(raw: unknown): CloneError {
  if (typeof raw === "object" && raw !== null && "kind" in raw && "message" in raw) {
    const { kind, message } = raw as { kind: unknown; message: unknown };
    if (typeof kind === "string" && typeof message === "string") {
      return new CloneError(kind as CloneErrorKind, message);
    }
  }
  return new CloneError("TransferFailed", String(raw));
}

export interface TransferProgress {
  operationId: string;
  operation: TransferOperation;
  /**
   * `RunningHook`: a push's `pre-push` hook is running (no transfer progress yet), or a pull's
   * `post-merge` after it fast-forwarded (#185).
   */
  phase: "Starting" | "Receiving" | "Updating" | "RunningHook" | "RemoteFailed" | "Completed" | "Failed";
  errorKind: TransferErrorKind | null;
  current: number;
  total: number;
  receivedBytes: number;
  message: string | null;
  /** Only on `RemoteFailed`: the remote that failed during a Fetch all. */
  remoteName?: string;
  /**
   * The failed `pre-push` hook's output when `errorKind` is `HookFailed`; `null` otherwise.
   * Unlike `message` this comes from the user's own script, so it is forwarded.
   */
  hookOutput: string | null;
}

export interface TagInfo {
  name: string;
  /** What the tag points at directly: another tag object for a tag of a tag. */
  targetId: string;
  /** The commit the tag peels to; `null` for a tag of a tree or blob. */
  commitId: string | null;
  annotated: boolean;
  message: string | null;
  taggerName: string | null;
  timestamp: number | null;
  /**
   * git's `creatordate` (#1351): the tagger's time, or the commit's for a lightweight tag;
   * `null` for a lightweight tag of a tree or blob.
   */
  creatorTimestamp: number | null;
  /** Position in `git tag --sort=v:refname` order, `versionsort.suffix` included. */
  versionRank: number;
}

export interface StashEntry {
  index: number;
  message: string;
  commitId: string;
  /**
   * The commit it was made on (#1254), where the graph draws it; `null` for a stash commit without
   * parents. Always sent by the backend.
   */
  baseId?: string | null;
  /** The branch it was made on, from git's message; `null` for a message in another form. */
  branch: string | null;
  /** When it was made, seconds since the epoch. */
  timestamp: number;
  /** Tracked changes plus untracked files. */
  fileCount: number;
  /** It recorded staged changes, so "Restore staged changes" makes a difference (#657). */
  hasStagedChanges: boolean;
}

export interface GraphCommit {
  id: string;
  shortId: string;
  summary: string;
  authorName: string;
  authorEmail: string;
  /** The commit date, seconds since the epoch. */
  timestamp: number;
  /** The author date (#1255). Always sent by the backend. */
  authorTimestamp?: number;
  parentIds: string[];
  branchRefs: string[];
  remoteBranchRefs: string[];
  /** Tag names pointing (peeled) at this commit, sorted. Always sent by the backend. */
  tags?: string[];
  /**
   * Only on a merge row of a graph that follows first parents ("Collapse merges" or one selected
   * branch, #617): how many commits its other parents brought in, which `getMergedCommits` lists.
   */
  mergedCount?: number;
  /** A shallow boundary (#1319): the commit's parents aren't downloaded. Absent otherwise. */
  shallow?: boolean;
}

/** One commit in a file's history. `path` is the file's name in that commit; `oldPath` is set
 *  when the commit renamed `oldPath` to `path`. */
export interface FileHistoryEntry {
  commit: GraphCommit;
  path: string;
  oldPath: string | null;
}

/** `getFileHistory`'s answer (#860). `complete`: the file's history ended, no older entry exists.
 *  Fewer than `limit` entries without `complete`: the call's time budget ran out first, and the
 *  next call (same or larger `limit`) continues the walk where it stopped. */
export interface FileHistoryPage {
  entries: FileHistoryEntry[];
  complete: boolean;
}

/** One commit that changed a range of lines (#447). `path`/`oldPath` as in `FileHistoryEntry`;
 *  `startLine`..`endLine` (1-based, inclusive) are the followed lines in this commit's version. */
export interface LineHistoryEntry {
  commit: GraphCommit;
  path: string;
  oldPath: string | null;
  startLine: number;
  endLine: number;
}

/** `getLineHistory`'s answer. `truncated`: the walk stopped at its commit cap, so older changes
 *  may be missing. `complete`: no older entry will come (the history ended, or `truncated`);
 *  without it, fewer than `limit` entries mean the time budget ran out first (#860). */
export interface LineHistory {
  entries: LineHistoryEntry[];
  truncated: boolean;
  complete: boolean;
}

/** One changed path in a compare; `oldPath` is set when the file was renamed (then `path` is the new name). */
export interface ChangedFile {
  path: string;
  oldPath: string | null;
}

/** A commit's changed files against its first parent, a renamed file once with its old path (#709). */
export interface CommitFiles {
  files: ChangedFile[];
  /**
   * The commit removes and adds too many files for `diff.renameLimit` (git's rule; 1000 unless set)
   * or for the backend's own cap: only files moved unchanged were paired, as git does.
   */
  renamesSkipped: boolean;
}

/**
 * The branches the commit graph walks, passed as one `selection` to `getCommitGraph`,
 * `locateCommit` and `searchCommits` (#498). `local`: `null` = every local branch, `[]` = none.
 * `remote`: `<remote>/<branch>` names walked on top; `[]` = none (the default graph).
 */
export interface GraphSelection {
  local: string[] | null;
  remote: string[];
  /**
   * "Collapse merges" (#617): the graph and `locateCommit` follow first parents from every
   * selected tip. `searchCommits` ignores it. Absent is `false`.
   */
  firstParent?: boolean;
  /** The order of the rows (#1255). Absent is `"Default"`. */
  order?: GraphOrder;
}

/**
 * The graph's order (#1255): `Default` is the order it always had (libgit2's topological walk by
 * commit date); `CommitDate` and `AuthorDate` list it as `git log --date-order` and
 * `--author-date-order` do.
 */
export type GraphOrder = "Default" | "CommitDate" | "AuthorDate";

/** The collapsed merge that holds a "Go to" target (#617). */
export interface CollapsedMerge {
  mergeId: string;
  /** The merge's row in the graph, as `CommitLocation.position`. */
  mergePosition: number;
  /** The target's index in `getMergedCommits` of that merge: a limit above it lists it. */
  offset: number;
}

/** Where a revision's commit sits in the graph ("Go to commit", #441). */
export interface CommitLocation {
  commitId: string;
  /** Its row in the graph of the selection (0 = the first commit), or `null` when that graph
   *  never reaches it however much history is loaded. */
  position: number | null;
  /** Only when `position` is `null`: local branches that contain the commit, sorted. A branch
   *  already shown appears when the graph follows its first parents only. */
  branches: string[];
  /** Like `branches`, remote-tracking branches as `<remote>/<branch>`. */
  remoteBranches: string[];
  /** Only when `position` is `null` in a graph that follows first parents: the merge row that
   *  holds the commit, which expanding shows it (#617). */
  merge?: CollapsedMerge;
}

/** One file's line counts in a commit (#620). */
export interface FileStats {
  path: string;
  /** The path before a rename (#709). */
  oldPath: string | null;
  insertions: number;
  deletions: number;
  /** Binary content: counted as a changed file, with no lines. */
  binary: boolean;
}

/**
 * A commit's line counts against its first parent (a root commit against the empty tree) (#620),
 * with the diff the commit's file list uses: a renamed file is one file with only its edits
 * counted (#709).
 */
export interface CommitStats {
  filesChanged: number;
  insertions: number;
  deletions: number;
  /** Each changed file, in diff order; empty unless `withFiles` asked for them. */
  files: FileStats[];
}

/** One answered commit of `getCommitStats`. */
export interface CommitStatsEntry {
  commitId: string;
  /** `null`: the commit is over the size or time cap (or couldn't be read); it gets no numbers. */
  stats: CommitStats | null;
}

/** A commit's author or committer, with the Unix-seconds time git recorded for them (#641). */
export interface CommitPerson {
  name: string;
  email: string;
  timestamp: number;
}

/**
 * What the commit details show beyond the graph row (#641): the author and the committer with
 * their own times, and the branches and tags whose tip is or contains the commit, sorted.
 */
export interface CommitDetails {
  author: CommitPerson;
  committer: CommitPerson;
  branches: string[];
  /** As `<remote>/<branch>`; symbolic refs such as `origin/HEAD` are left out. */
  remoteBranches: string[];
  tags: string[];
  /** `false`: the backend ran out of time before checking every ref, so the lists may be short. */
  complete: boolean;
  /** The commit's git notes (#1277), in the order `git show` prints them. */
  notes: CommitNote[];
  /**
   * The nearest tag before the commit, as `git describe --tags` finds it (#1323); `null` when no
   * tag is reachable or `describeComplete` is `false`.
   */
  describe: Describe | null;
  /** `false`: the backend ran out of time before it found the nearest tag. */
  describeComplete: boolean;
}

/** `git describe --tags` of a commit (#1323). */
export interface Describe {
  tag: string;
  /** The commit the tag names. */
  tagCommitId: string;
  /** Commits since the tag; 0 when the tag is on the commit. */
  distance: number;
  /** `<tag>-<distance>-g<abbreviated id>`, or the tag alone at distance 0. */
  text: string;
}

/** A git note on a commit (#1277): the notes ref it is in and its text. */
export interface CommitNote {
  /** Such as `refs/notes/commits`. */
  notesRef: string;
  message: string;
}

/**
 * A commit's note in the notes ref Add/Edit note writes (#1352): `core.notesRef`, else
 * `refs/notes/commits`. `message` is `null` without a note.
 */
export interface EditableNote {
  notesRef: string;
  message: string | null;
}

/** Resolved ends of a branch compare: the merge base with HEAD, and the branch tip. */
export interface CompareRange {
  fromId: string;
  toId: string;
}

/** The commits on each side of a compare (#1397), each side newest first. */
export interface CommitComparison {
  /** On the left revision, not on the right one. */
  left: CompareSide;
  /** On the right revision, not on the left one. */
  right: CompareSide;
}

export interface CompareSide {
  /** The newest commits of the side, at most the limit asked for. */
  commits: ComparedCommit[];
  /** How many commits the side has in all. */
  total: number;
}

export interface ComparedCommit {
  commit: GraphCommit;
  /** The commit of the other side with the same change (cherry mark), or `null`. */
  equivalent: string | null;
}

/** One page of the commit graph (#685). */
export interface GraphPage {
  commits: GraphCommit[];
  /** Resume point for the next page, or `null` once the walk is done. */
  nextCursor: string | null;
  /** The cursor belonged to another walk (a branch moved, the selection changed): no commits;
   *  load the graph from the start. */
  stale: boolean;
  /** The walk and the badges' version the rows come from: a refresh passes them back as
   *  `LoadedGraph` (#835). `badges` is empty on a stale page. */
  walk: string;
  badges: string;
  /** Only for a refresh with `loaded` that could continue the loaded rows: how the refreshed
   *  rows are made of `commits` and those rows (see `applyGraphRefresh`). `null`: `commits` are
   *  the rows. */
  refresh: GraphRefresh | null;
}

/** How a refresh's rows are made (#835): `layout` in order, then `badges` replaces the badges
 *  of kept rows whose branches or tags changed. */
export interface GraphRefresh {
  layout: GraphSegment[];
  badges: RowBadges[];
}

/** `New`: the next `count` rows of the page's `commits`; `Kept`: the loaded rows
 *  `from..from + count`. */
export type GraphSegment = { kind: "New"; count: number } | { kind: "Kept"; from: number; count: number };

/** A kept row's badges as they are now (#835). */
export interface RowBadges {
  id: string;
  branchRefs: string[];
  remoteBranchRefs: string[];
  tags: string[];
}

/** The rows a refresh already has (#835): the `walk` and `badges` of the pages they came from,
 *  and how many there are. */
export interface LoadedGraph {
  walk: string;
  badges: string;
  rows: number;
}

/** One page of a commit search. */
export interface SearchPage {
  commits: GraphCommit[];
  /** Resume point for the next page, or `null` once every commit has been scanned. */
  nextCursor: string | null;
  /** Commits scanned so far across all pages of this search (cumulative). */
  scanned: number;
}

/** One chunk of a search's match count (#776). */
export interface SearchCount {
  /** Matches in this chunk; the total is the sum over the chunks. */
  matches: number;
  /** Resumes the count, or `null` once every commit has been scanned. */
  nextCursor: string | null;
  /** Commits scanned so far across all chunks of this count (cumulative). */
  scanned: number;
}

/**
 * A file's blame (#839, #1158): each commit once, in `commits`, and each line's text with its
 * commit's index there. `lines[i]` is the file's line `i + 1`.
 */
export interface Blame {
  commits: BlameCommit[];
  lines: BlameLine[];
}

export interface BlameCommit {
  commitId: string;
  shortId: string;
  authorName: string;
  /** Unix seconds. */
  timestamp: number;
  /** The file before this commit (#1302): `null` where the commit added the file. */
  previous: BlamePrevious | null;
  /**
   * A shallow boundary (#1319): its parents aren't downloaded, so its lines may be older than it.
   * Absent otherwise.
   */
  boundary?: boolean;
}

/** A commit's first parent and the file's path there (renames followed). */
export interface BlamePrevious {
  commitId: string;
  path: string;
}

export interface BlameLine {
  content: string;
  /** Its commit's index in `Blame.commits`. */
  commit: number;
  /** Its number (1-based) in its commit's version of the file (#1302). */
  origLine: number;
}

export type MergeOutcome =
  | { kind: "UpToDate" }
  | { kind: "FastForwarded" }
  | { kind: "Merged" }
  /** Squash merge: the combined changes are staged and `HeadInfo.squashMessage` is set. */
  | { kind: "Squashed" }
  | { kind: "Conflicted"; files: string[] };

/** `Allow` = fast-forward if possible, `Never` = always a merge commit, `Only` = ff or refuse. */
export type FastForwardMode = "Allow" | "Never" | "Only";
export interface MergeOptions {
  fastForward: FastForwardMode;
  /** Stage the combined changes without committing; ignores `fastForward`. */
  squash: boolean;
  /** "Pull → Merge": named as `git pull` names it, by the remote's branch and URL (#1401). */
  pull?: boolean;
}

/**
 * What merging a branch into the current one would do (#1346), computed without writing
 * anything. `incoming`, `files` and `conflicts` are `null` when the time limit ran out first.
 */
export interface MergePreview {
  /** Nothing to merge: the branch is the current commit or one of its ancestors. */
  upToDate: boolean;
  /** The current branch can fast-forward to it (or has no commits yet). */
  fastForward: boolean;
  /** Commits on the branch not on the current one (`git rev-list --count HEAD..branch`). */
  incoming: number | null;
  /** Files the branch changes since the merge base (`git diff --numstat HEAD...branch`). */
  files: MergePreviewFile[] | null;
  /** Files the merge would stop with as conflicted. */
  conflicts: MergePreviewConflict[] | null;
  /** Why the merge would be refused before it starts, in its own words. */
  refusal: string | null;
}

export interface MergePreviewFile {
  path: string;
  insertions: number;
  deletions: number;
  binary: boolean;
}

export interface MergePreviewConflict {
  path: string;
  /** The configured merge driver git would run on it, which Browsitory doesn't run (#1165). */
  mergeDriver: string | null;
}

/**
 * What force pushing the current branch to a remote replaces (#1493), per remote branch it pushes
 * to.
 */
export interface ForcePushPreview {
  targets: ForcePushTarget[];
}

export interface ForcePushTarget {
  /** The remote branch as a full ref (`refs/heads/<name>`). */
  destination: string;
  /** Its remote-tracking branch (`origin/main`). */
  tracking: string | null;
  /** The lease: what the remote-tracking branch says the remote has; `null`: no such branch. */
  tip: string | null;
  /** Lost commits that were on the local branch once (its reflog): your earlier versions. */
  rewritten: LostCommits;
  /** Lost commits the local branch never had: someone else's, a force push refuses them. */
  foreign: LostCommits;
}

export interface LostCommits {
  count: number;
  /** The newest of them, at most 20. */
  commits: LostCommit[];
}

export interface LostCommit {
  id: string;
  summary: string;
  author: string;
}

/** One remote branch's lease as the force push confirmation showed it (#1493). */
export interface ForcePushLease {
  destination: string;
  tip: string | null;
}

export interface StashOptions {
  /** `null` or blank → git's default "WIP on …" message. */
  message: string | null;
  keepIndex: boolean;
  includeUntracked: boolean;
  /** File paths limiting the stash; empty stashes everything. */
  paths: string[];
  /**
   * File paths the stash leaves alone, of `paths` or of everything (#1107): files under a filter
   * driver or working-tree-encoding Browsitory can't run (`unconvertible`). Absent: none.
   */
  leaveOut?: string[];
}
export type StashApplyOutcome = { kind: "Applied" } | { kind: "Conflicted"; files: string[] };
export interface StashFiles {
  /** Changed against the HEAD the stash was made on. */
  tracked: string[];
  /** Untracked files the stash took; diff them with `getCommitDiff(untrackedCommitId, path)`. */
  untracked: string[];
  untrackedCommitId: string | null;
}

/**
 * How a diverged pull reconciles (#652). `RebaseMerges` (`pull.rebase=merges`, #1326) comes only
 * from git config: a rebase that keeps the branch's merges.
 */
export type PullStrategy = "Merge" | "Rebase" | "RebaseMerges" | "FastForwardOnly";

/** What `fetchHistory` fetches beyond a plain fetch (#1319). */
export type HistoryFetch =
  | { kind: "Deepen"; commits: number }
  | { kind: "Unshallow" }
  | { kind: "AllBranches" };

/** What "Stash and switch" did with the stashed changes on the new branch (#653). */
export type StashSwitchOutcome =
  | { kind: "Stashed" }
  | { kind: "Reapplied" }
  | { kind: "Conflicted"; files: string[] }
  | { kind: "NotReapplied"; reason: string };

export type PullOutcome =
  | { kind: "UpToDate" }
  | { kind: "FastForwarded"; upstreamRef: string }
  | { kind: "Diverged"; upstreamRef: string }
  /**
   * The branch could fast-forward, but git config asks for a merge commit (`pull.ff=false`,
   * `branch.<name>.mergeoptions=--no-ff`, `merge.ff=false`) and configures no rebase (#740).
   * Nothing changed; the caller merges `upstreamRef` with a merge commit.
   */
  | { kind: "NoFastForward"; upstreamRef: string };

export type ConflictSegment =
  | { kind: "Clean"; content: string }
  | { kind: "Conflict"; ours: string; base: string; theirs: string };

export type FileConflictChoice = "Ours" | "Theirs" | "Delete";

/**
 * Which two versions of a file a diff tool compares. `Range.toId === null` compares `fromId`
 * with the working tree (the compare view's "with the working tree" mode). `extension/src/
 * toolUris.ts` holds the same type, checked by `frontendTypes.contract.test.ts` there (#1059).
 */
export type DiffSource =
  | { kind: "Unstaged" }
  | { kind: "Staged"; oldPath: string | null }
  | { kind: "Commit"; commitId: string; oldPath: string | null }
  | { kind: "Range"; fromId: string; toId: string | null; oldPath: string | null };
/** A hunk of a commit's diff as the commit view showed it (#448), whitespace significant. */
export interface CommitHunk extends HunkOptions {
  oldStart: number;
  newStart: number;
}
/** A commit's file, or one hunk of it, to revert or apply in the working tree (#448). */
export interface CommitChangeRequest {
  commitId: string;
  path: string;
  /** The rename's old path, when the commit view paired one. */
  oldPath: string | null;
  /** `null`: the whole file. */
  hunk: CommitHunk | null;
  /** Revert the change rather than apply it. */
  reverse: boolean;
  /** Also stage the result (the touched files must have no unstaged changes). */
  stage: boolean;
}
/**
 * What "Save as patch…" and "Copy as patch" write (#448, #1321). `commitIds` oldest first.
 * `Unstaged`: working-tree files' unstaged changes ("Copy diff"); `WorkingHunk`: one hunk of a
 * working-tree file's staged or unstaged diff as the pane showed it ("Copy hunk").
 */
export type PatchSource =
  | { kind: "Commits"; commitIds: string[] }
  | { kind: "CommitFile"; commitId: string; path: string; oldPath: string | null }
  | { kind: "Staged" }
  | { kind: "Unstaged"; paths: string[] }
  | {
      kind: "WorkingHunk";
      path: string;
      staged: boolean;
      oldStart: number;
      newStart: number;
      contextLines: number;
      algorithm: DiffAlgorithm;
    };
/** A patch's bytes, base64 (a patch may hold file content in any encoding). */
export interface PatchContent {
  base64: string;
}
/**
 * How "Apply patch…" applies a patch file (#658): to the working tree, to the working tree and
 * the index, or each mail as a commit with its author, date and message.
 */
export type PatchApply = "WorkTree" | "Stage" | "Commits";
/** What a patch file holds and whether it applies (#658). */
/**
 * What applying a patch file did (#747): `HookFailed` when `applypatch-msg` or `pre-applypatch`
 * rejected the mail `subject` (nothing was applied), with the hook's output.
 */
export type PatchApplyOutcome =
  | { kind: "Applied" }
  | { kind: "HookFailed"; hook: string; output: string; subject: string };
export interface PatchPreview {
  /** One per mail, in order (one for a plain diff). */
  parts: PatchPreviewPart[];
  /** Why it doesn't apply to the working tree; only the first mail is checked against it. */
  problem: string | null;
}
export interface PatchPreviewPart {
  /** `null` for a plain diff. */
  mail: PatchMail | null;
  files: PatchPreviewFile[];
}
export interface PatchMail {
  subject: string;
  body: string;
  authorName: string;
  authorEmail: string;
  /** Seconds since the epoch; `null` when the mail's date couldn't be read. */
  timestamp: number | null;
}
export type PatchFileStatus = "Added" | "Deleted" | "Modified" | "Renamed" | "Copied";
export interface PatchPreviewFile {
  path: string;
  oldPath: string | null;
  status: PatchFileStatus;
  additions: number;
  deletions: number;
  binary: boolean;
}
/** `HandedOff`: VSCode's merge editor took over, and Browsitory can't see when it's done. */
export type MergeToolOutcome = "Resolved" | "Unresolved" | "HandedOff";
export type MarkResolvedOutcome = "Resolved" | "MarkersRemain";
/** Editor/terminal command lines; `null` means the system default. */
export interface ExternalToolSettings {
  editor: string | null;
  terminal: string | null;
}
/** The SSH program for SSH remotes (#1264); `null` means the built-in transport. */
export interface SshSettings {
  program: string | null;
}
/**
 * What the built-in SSH transport needs answered (#1467): a host key `known_hosts` doesn't list
 * (confirm its fingerprint to add it), one that differs from the recorded key (never accepted
 * here), or a key file's passphrase (`again` when the one given didn't work).
 */
export type SshPrompt =
  | { kind: "UnknownHostKey"; host: string; port: number; keyType: string; fingerprint: string }
  | {
      kind: "ChangedHostKey";
      host: string;
      port: number;
      keyType: string;
      fingerprint: string;
      knownHosts: string;
      line: number;
    }
  | { kind: "Passphrase"; key: string; again: boolean };
export type GitConfigSource = "System" | "Xdg" | "Global" | "Local" | "Worktree" | "Other";
/** Where a user command (#893) appears besides the command palette. */
export type UserCommandTarget = "Commit" | "Branch" | "Tag" | "File" | "Repository";
/** A `${…}` variable a user command line can use (#893). */
export type UserCommandVariable = "repo" | "commit" | "shortCommit" | "branch" | "ref" | "path" | "paths";
/** A user command as stored, app-wide or for one repository (#893). */
export interface UserCommand {
  id: string;
  name: string;
  commandLine: string;
  /** `null`: the repository's root. */
  workingDirectory: string | null;
  targets: UserCommandTarget[];
  confirm: boolean;
  showOutput: boolean;
  refresh: boolean;
  /** The variables the command line and working directory use. */
  variables: UserCommandVariable[];
  /** Why a command written into the config by hand can't run; `null` when it can. */
  problem: string | null;
}
/** A user command to store; a blank `id` gets a new one. */
export interface UserCommandInput {
  id: string;
  name: string;
  commandLine: string;
  workingDirectory: string | null;
  targets: UserCommandTarget[];
  confirm: boolean;
  showOutput: boolean;
  refresh: boolean;
}
/** The app-wide user commands, and the active repository's own. */
export interface UserCommands {
  global: UserCommand[];
  repository: UserCommand[];
}
/** What a user command runs on (#894); `paths` are relative to the work tree root. */
export interface UserCommandContext {
  commitId: string | null;
  branch: string | null;
  refName: string | null;
  paths: string[];
}
/** How a user command ended; `cancelled` when `cancelUserCommand` stopped it (no output then). */
export interface UserCommandRun {
  /** `null` when it was stopped (time limit, cancel or a signal). */
  exitCode: number | null;
  success: boolean;
  timedOut: boolean;
  cancelled: boolean;
  /** The end of its output, stdout and stderr together. */
  output: string;
}
/** How a user command line splits into arguments, for "Test" in Preferences. */
export interface UserCommandCheck {
  /** Each argument as split, variables unexpanded. */
  words: string[];
  /** The program as written, when it names one without a variable. */
  program: string | null;
  /** Where `program` was found on `PATH`; `null` when it wasn't (or has a variable). */
  programPath: string | null;
  variables: UserCommandVariable[];
}
export interface GitToolInfo {
  name: string;
  command: string | null;
  source: GitConfigSource;
  viaMergeTool: boolean;
  /** Why the tool can't be used (e.g. a terminal tool, or set only in repository config). */
  problem: string | null;
}
export interface GitTools {
  diffTool: GitToolInfo | null;
  mergeTool: GitToolInfo | null;
}

export interface RebasePlanCommit {
  id: string;
  shortId: string;
  summary: string;
  authorName: string;
  timestamp: number;
  /** A merge commit (#982): the plan replays first parents only, so it can't be replayed. */
  merge: boolean;
}

export type RebaseAction =
  | { kind: "Pick" }
  | { kind: "Reword"; message: string }
  | { kind: "Edit" }
  | { kind: "Squash" }
  | { kind: "Fixup" }
  | { kind: "Drop" };

export type SignatureStatus =
  | "unsigned"
  | "good"
  | "goodUntrusted"
  | "bad"
  | "unknownKey"
  | "expired"
  | "expiredKey"
  | "revokedKey"
  | "error";

export interface CommitSignature {
  status: SignatureStatus;
  format: "openpgp" | "ssh" | null;
  signer: string | null;
  key: string | null;
  detail: string | null;
}

export interface RebasePlanEntry {
  commitId: string;
  action: RebaseAction;
  combinedMessage: string | null;
}

/** A one-click history edit from the commit menu (#442). */
export type HistoryEditKind = "Reword" | "Squash" | "Fixup" | "MoveUp" | "MoveDown" | "Drop" | "Edit" | "Split";

/** What Continue at an edit stop does with the changes not staged (#884). */
export type EditRest = "Commit" | "Discard";

/**
 * `startRebase`'s `edit`: the one-click history edit the rebase runs, so its Undo entry names it
 * ("Drop 1a2b3c4") instead of "Rebase onto <id>" (#473). It only changes the label.
 */
export interface HistoryEditTarget {
  kind: HistoryEditKind;
  commitId: string;
}

export type RebaseStepResult =
  | { kind: "Conflicted"; files: string[] }
  | { kind: "PausedForEdit" }
  | { kind: "Advanced" }
  | { kind: "Done" };

export type ForgeProvider = "GitHub" | "Bitbucket";

export interface ForgeRepository {
  provider: ForgeProvider;
  host: string;
  owner: string;
  name: string;
  remoteName: string;
}

export interface PullRequest {
  id: string;
  number: number;
  title: string;
  url: string;
  author: string;
  sourceBranch: string;
  targetBranch: string;
  state: string;
  /** The repository the source branch lives in, `owner/name` (#1348); `null` when unknown. */
  headRepository: string | null;
  /** The source branch lives in the pull request's own repository, not a fork. */
  sameRepository: boolean;
}

/** Check out pull request / Fetch only (#1348): the listed pull request to fetch. */
export interface PullRequestCheckout {
  provider: ForgeProvider;
  number: number;
  sourceBranch: string;
  sameRepository: boolean;
  headRepository: string | null;
}

/** A remote branch, as a pull request's local branch tracks it. */
export interface RemoteBranchRef {
  remoteName: string;
  remoteBranch: string;
}

/** What `fetchPullRequest` fetched: the head commit and the local ref that names it now. */
export interface PullRequestHead {
  commitId: string;
  /** `refs/remotes/origin/pr/12`, a remote-tracking branch, or `refs/remotes/pr/12` (a fork). */
  refName: string;
  /** What a local branch for it tracks: the source branch of a same-repository pull request. */
  upstream: RemoteBranchRef | null;
}

/**
 * What `setPullRequestBranch` did: made the branch, found it at the commit, moved it forward,
 * reset it (asked for), or left it alone because it diverged or is checked out.
 */
export type PullRequestBranchKind = "Created" | "UpToDate" | "FastForwarded" | "Reset" | "Diverged" | "CheckedOut";

export interface PullRequestBranch {
  /** `pr/<number>-<source branch>`. */
  name: string;
  outcome: PullRequestBranchKind;
}

export interface CreatePullRequest {
  title: string;
  description: string | null;
  sourceBranch: string;
  targetBranch: string;
}

// GitHub defaults to 30 PRs/page, Bitbucket to 10 — `listPullRequests` asks for a larger
// explicit page (100), but a repository can still have more open PRs than that. `truncated`
// tells the UI whether the provider indicated more results exist beyond this page (a GitHub
// `Link: rel="next"` header, or a non-null Bitbucket `next` field), so it can show an explicit
// "more available" notice instead of silently displaying a partial list.
export interface PullRequestList {
  pullRequests: PullRequest[];
  truncated: boolean;
}

export interface OpenRepoEntry {
  path: string;
  workspaceId: string | null;
}

/** The open tabs: the desktop app keeps them in config.toml, each VSCode window in its own state (#1128). */
export type OpenRepos = { entries: OpenRepoEntry[]; activePath: string | null };

/** A repository's custom tab name (#625), kept by path in the app config. */
export interface RepoAlias {
  repoPath: string;
  alias: string;
}

export interface Workspace {
  id: string;
  name: string;
  rootPath: string;
  memberPaths: string[];
}

/** The work tree root files the tab menu and palette open in the editor (#624), in menu order. */
export const ROOT_FILE_NAMES = [".gitignore", ".gitattributes"] as const;
export type RootFileName = (typeof ROOT_FILE_NAMES)[number];

/**
 * A file dropped on the window without a path the backend could read (#818): the VSCode webview
 * gets files from the file manager only as their content.
 */
export interface DroppedFile {
  name: string;
  /** The file as a patch; rejects for a name not like a patch's or a file larger than 64 MB. */
  read(): Promise<PatchContent>;
}

/**
 * Files or folders dragged onto the window (#649): `over` while they hover (repeated), `leave`
 * when they go without a drop, `drop` with their absolute paths. In VSCode (#818) a drop from the
 * file manager holds `files` instead, and one from VSCode's Explorer the paths.
 */
export type FileDropEvent =
  | { kind: "over" }
  | { kind: "leave" }
  | { kind: "drop"; paths: string[]; files?: DroppedFile[] };

/**
 * What the VSCode extension host asks the app to do (#677, #678, #679, #759); `extension/src/
 * hostRequests.ts` holds the same type, checked by `frontendTypes.contract.test.ts` there (#1059).
 */
export type HostRequest =
  /** Opens each repository as a tab (or keeps its tab) and shows the first one. */
  | { kind: "openRepositories"; paths: string[] }
  /**
   * Opens `repoPath`'s tab and shows the history of `path` (relative to the work tree, with "/"),
   * or of its lines `startLine`..`endLine` as they are in HEAD.
   */
  | { kind: "showHistory"; repoPath: string; path: string; lines?: { startLine: number; endLine: number } }
  /**
   * Opens `repoPath`'s tab and shows the blame of `path` (relative to the work tree, with "/") at
   * HEAD, scrolled to and marking line `line` (1-based) when given (#1322).
   */
  | { kind: "showBlame"; repoPath: string; path: string; line?: number }
  /** Opens `repoPath`'s tab and shows the history of folder `path` (relative, with "/", #1353). */
  | { kind: "showFolderHistory"; repoPath: string; path: string }
  /**
   * Opens `repoPath`'s tab on the working tree with file `path` (relative, with "/") current in
   * the staged or unstaged list (#1353); in the other one when it is only there.
   */
  | { kind: "showChanges"; repoPath: string; path: string; staged: boolean }
  /** Opens `repoPath`'s tab and selects commit `commitId` in the graph, as Go to does (#759). */
  | { kind: "showCommit"; repoPath: string; commitId: string }
  /** A global shortcut (`ShortcutId`) VSCode would otherwise take; `index` is Ctrl/Cmd+1…9's tab. */
  | { kind: "shortcut"; id: string; index?: number }
  /**
   * The keys VSCode runs each shortcut it binds with (#900), by `ShortcutId`, in VSCode's syntax
   * for this platform: the extension's keybindings with the user's `keybindings.json` on top.
   */
  | { kind: "keybindings"; keys: Record<string, string[]> };

export interface RepoClient {
  pickRepoFolder(): Promise<string | null>;
  listRecentRepos(): Promise<string[]>;
  /** Takes `path` off the recent repositories (#690); a path that isn't listed is no error. */
  removeRecentRepo(path: string): Promise<void>;
  /** The recent repositories whose folder is gone (#690), in the list's order. */
  listMissingRecentRepos(): Promise<string[]>;
  /**
   * The pinned repositories (#766), in pin order. `listRecentRepos` lists them first; they don't
   * count against its cap of 10.
   */
  listPinnedRepos(): Promise<string[]>;
  /** Pins `path` (#766): listed first from now on; pinning a pinned path changes nothing. */
  pinRecentRepo(path: string): Promise<void>;
  /** Unpins `path` (#766): it becomes the newest recent repository; a path not pinned is no error. */
  unpinRecentRepo(path: string): Promise<void>;
  getAppVersion(): Promise<string>;
  getLastSeenVersion(): Promise<string | null>;
  setLastSeenVersion(version: string): Promise<void>;
  /**
   * Opens the repository at or above `path` and resolves to its path (#230): canonical, the same
   * whatever spelling opened it (a symbolic link, a subfolder, a trailing separator, another
   * letter case). The app names the repository by it from then on: its tab, its recent entry,
   * its settings and every call.
   */
  openRepo(path: string): Promise<string>;
  /** `openRepo`'s path for the repository at or above each of `paths`; `null` for one in none. */
  canonicalRepoPaths(paths: string[]): Promise<(string | null)[]>;
  /** Closes the repository `openRepo` answered `repoPath` for, whatever spelling opened it. */
  closeRepo(repoPath: string): Promise<void>;
  listOpenRepos(): Promise<OpenRepos>;
  persistOpenRepos(entries: OpenRepoEntry[], activePath: string | null): Promise<void>;
  /** Every stored tab name (#625), also of repositories that aren't open. */
  listRepoAliases(): Promise<RepoAlias[]>;
  /** Stores `alias` (trimmed) as the tab name of `repoPath`; `null` or a blank one removes it. */
  setRepoAlias(repoPath: string, alias: string | null): Promise<void>;
  scanReposInRoot(root: string): Promise<string[]>;
  /** False in the VSCode extension, where VSCode's own Git: Clone / Initialize cover this. */
  readonly supportsCloneAndInit: boolean;
  /**
   * True in the VSCode extension (#680): `runHostGitCommand` runs VSCode's Git: Clone or Git:
   * Initialize Repository, which ask for the URL or folder and offer to open the result.
   */
  readonly supportsHostGitCommands: boolean;
  /** Rejects where `supportsHostGitCommands` is false, without calling the backend. */
  runHostGitCommand(command: "clone" | "init"): Promise<void>;
  /**
   * VSCode only (#900): opens VSCode's Keyboard Shortcuts on Browsitory's shortcut commands,
   * where the keys are rebound there. Rejects in the desktop app without calling the backend.
   */
  openHostKeybindings(): Promise<void>;
  /**
   * Why user commands can't run here (#896): in VSCode, an untrusted workspace (the extension
   * host refuses `run_user_command` there too); `null` when they can. Always `null` in the
   * desktop app, without calling the backend.
   */
  userCommandsBlocked(): Promise<string | null>;
  /**
   * Clones and resolves when done. `operationId` is chosen by the caller so it can
   * `cancelClone` before this resolves; progress arrives on `subscribeTransferProgress` with
   * `operation: "Clone"` (Progress phases only, no Starting/Completed). Rejects with `CloneError`.
   */
  cloneRepo(operationId: string, request: CloneRequest): Promise<CloneOutcome>;
  cancelClone(operationId: string): Promise<void>;
  /** Rejects with `CloneError` (`AlreadyRepository` when `path/.git` exists). */
  initRepo(path: string): Promise<void>;
  listWorkspaces(): Promise<Workspace[]>;
  saveWorkspace(name: string, root: string, members: string[]): Promise<string>;
  updateWorkspace(id: string, name: string, members: string[]): Promise<void>;
  deleteWorkspace(id: string): Promise<void>;
  getStatus(repoPath: string): Promise<StatusEntry[]>;
  /**
   * A fingerprint of everything the app shows of the repository (#650): the work tree as
   * `getStatus` sees it, the index, HEAD, references, stashes, configuration and an operation in
   * progress; ignored files and git's own bookkeeping don't count. Equal stamps mean nothing
   * changed in between. Only compare stamps of one session: the format isn't stable. Two parts
   * (#685): `refs` (HEAD, references, stashes, configuration, an operation in progress, linked
   * worktrees) and `workTree` (the index and the work tree), so a refresh can tell whether the
   * history, branches and tags need reading again.
   */
  getChangeStamp(repoPath: string): Promise<ChangeStamp>;
  /**
   * `getStatus` and `getChangeStamp` from one scan of the work tree (#841), as a refresh reads
   * them. Like `getStatus`, it writes refreshed file times back to the index when it can.
   */
  getStatusWithStamp(repoPath: string): Promise<StatusWithStamp>;
  /** The files of an untracked folder listed as one entry (`untrackedFolder`, #845). */
  listUntrackedFolder(repoPath: string, folder: string): Promise<StatusEntry[]>;
  /**
   * Watches the repository's work tree and git folder for changes made outside the app (#756);
   * reports arrive on `subscribeRepoWatch`. Resolves whether it is watched: not when the system
   * refuses (no watches left, a file system without notifications) or the work tree has too many
   * folders; then the caller polls `getChangeStamp` as before. Watching again is a no-op.
   */
  watchRepo(repoPath: string): Promise<boolean>;
  /** Stops `watchRepo`'s watcher; `closeRepo` stops it too. A no-op when not watched. */
  unwatchRepo(repoPath: string): Promise<void>;
  /**
   * The commits of `selection.local` plus those of `selection.remote`. Exactly one branch in
   * total, or `selection.firstParent`, walks first parents only; its merge rows then carry
   * `mergedCount`. Missing branches are skipped. Paged (#685): at most `limit` commits from
   * `cursor` on (`null`: from the first commit), with the next page's cursor. Without a cursor
   * but with the `loaded` rows a client has (#835), a refresh that sends only the rows new to it
   * when the worker can still continue them (`GraphPage.refresh`), and at least `limit` rows.
   */
  getCommitGraph(
    repoPath: string,
    limit: number,
    selection: GraphSelection,
    cursor: string | null,
    loaded?: LoadedGraph | null,
  ): Promise<GraphPage>;
  /**
   * The commits merge `mergeId` brought in (reachable from its other parents, not from its first
   * parent), children first, at most `limit` (#617): what expanding a collapsed merge shows.
   */
  getMergedCommits(repoPath: string, mergeId: string, limit: number): Promise<GraphCommit[]>;
  /** Whether this repository's graph collapses merges (#617); `false` until set. */
  getGraphCollapseMerges(repoPath: string): Promise<boolean>;
  setGraphCollapseMerges(repoPath: string, collapse: boolean): Promise<void>;
  /**
   * Resolves `revision` (SHA or prefix, branch, tag, any git revision) and finds its commit in
   * the graph `getCommitGraph` returns for the same selection. `null` when it names no commit;
   * rejects for an ambiguous SHA prefix.
   */
  locateCommit(repoPath: string, revision: string, selection: GraphSelection): Promise<CommitLocation | null>;
  getGraphBranchSelection(repoPath: string): Promise<string[] | null>;
  setGraphBranchSelection(repoPath: string, local: string[]): Promise<void>;
  /** Forgets the saved selection: back to every local branch, also ones created later (#402). */
  clearGraphBranchSelection(repoPath: string): Promise<void>;
  getGraphRemoteBranchSelection(repoPath: string): Promise<string[] | null>;
  setGraphRemoteBranchSelection(repoPath: string, remote: string[]): Promise<void>;
  /** Forgets the saved remote selection: no remote commits, every remote badge (#402). */
  clearGraphRemoteBranchSelection(repoPath: string): Promise<void>;
  /** `oldPath` (with `staged`): a staged rename's old path, so only its edits show. */
  getWorkingDiff(repoPath: string, path: string, staged: boolean, opts: DiffOptions, oldPath?: string | null): Promise<DiffHunk[]>;
  getCommitDiff(repoPath: string, commitId: string, path: string, opts: DiffOptions): Promise<DiffHunk[]>;
  /**
   * The commits that changed `path` from HEAD, newest first, at most `limit`. The backend keeps
   * the walk where it stopped, so a larger `limit` continues it, and the same `limit` with HEAD
   * unchanged walks nothing (#860). Each call walks for a bounded time: see `FileHistoryPage`.
   */
  getFileHistory(repoPath: string, path: string, limit: number): Promise<FileHistoryPage>;
  /**
   * The commits that changed lines `startLine`..`endLine` (1-based, inclusive) of `path` as it is
   * in `revision` (a commit id or "HEAD"), newest first, at most `limit`, following the lines
   * back through earlier changes (#447). Rejects when the range isn't in the file.
   */
  getLineHistory(
    repoPath: string,
    revision: string,
    path: string,
    startLine: number,
    endLine: number,
    limit: number,
  ): Promise<LineHistory>;
  /**
   * One page of commits matching `query` (see the search syntax help). `selection` is the one
   * `getCommitGraph` takes, so search walks the graph's commits; a `branch:` term overrides it.
   * `cursor` is a previous page's `nextCursor`, or `null` for the first page. Rejects with the query error text, or "Search cancelled." when a newer search
   * (or `cancelSearch`) superseded this one.
   */
  searchCommits(
    repoPath: string,
    query: string,
    selection: GraphSelection,
    cursor: string | null,
  ): Promise<SearchPage>;
  /**
   * One chunk of how many commits `query` matches (#776), without listing them: time-boxed like a
   * page, resumed through `nextCursor`. It shares the search generation, so a newer
   * `searchCommits` page, count or `cancelSearch` cancels it (`Search cancelled.`), and it
   * cancels a page in flight.
   */
  countSearchMatches(repoPath: string, query: string, selection: GraphSelection, cursor: string | null): Promise<SearchCount>;
  /** Stops the repo's in-flight search, if any. */
  cancelSearch(repoPath: string): Promise<void>;
  getCommitRenameDiff(repoPath: string, commitId: string, oldPath: string, newPath: string, opts: DiffOptions): Promise<DiffHunk[]>;
  getCommitFiles(repoPath: string, commitId: string): Promise<CommitFiles>;
  /** Author, committer and the branches and tags that contain `commitId` (#641). */
  getCommitDetails(repoPath: string, commitId: string): Promise<CommitDetails>;
  /** The note on `commitId` in the notes ref Add/Edit note writes (#1352). */
  getNote(repoPath: string, commitId: string): Promise<EditableNote>;
  /**
   * Writes `message` as the note on `commitId`, as `git notes add -f` does (an empty one removes
   * the note), or removes the note when `null`, as `git notes remove` does (#1352). One undo step.
   */
  setNote(repoPath: string, commitId: string, message: string | null): Promise<void>;
  /**
   * Line counts of `commitIds` (#620), in order. The backend stops starting commits after a short
   * time budget, so the answer can leave out the commits at the end: ask for those again.
   */
  getCommitStats(repoPath: string, commitIds: string[], withFiles: boolean): Promise<CommitStatsEntry[]>;
  /** Files that differ between two commits' trees (`git diff from to`), renames detected. */
  getRangeFiles(repoPath: string, fromId: string, toId: string): Promise<ChangedFile[]>;
  /** One file's diff between two commits; pass `oldPath` from `getRangeFiles` for a rename. */
  getRangeDiff(repoPath: string, fromId: string, toId: string, path: string, oldPath: string | null, opts: DiffOptions): Promise<DiffHunk[]>;
  /** Files that differ between a commit and the working tree (staged, unstaged and untracked). */
  getWorkingTreeCompareFiles(repoPath: string, commitId: string): Promise<ChangedFile[]>;
  getWorkingTreeCompareDiff(repoPath: string, commitId: string, path: string, oldPath: string | null, opts: DiffOptions): Promise<DiffHunk[]>;
  /** `merge-base(HEAD, refName)..refName` for a full ref name (`refs/heads/…`, `refs/remotes/…`). */
  getBranchCompareRange(repoPath: string, refName: string): Promise<CompareRange>;
  /**
   * The commits on `left` and not on `right` and the other way round (#1397), at most `limit` a
   * side: `git rev-list --left-right [--cherry-mark] left...right`. `left`/`right` are commit
   * ids, full ref names or `HEAD`.
   */
  getCompareCommits(repoPath: string, left: string, right: string, cherryMark: boolean, limit: number): Promise<CommitComparison>;
  // Full raw commit message (subject plus body).
  getCommitMessage(repoPath: string, commitId: string): Promise<string>;
  getCommitSignature(repoPath: string, commitId: string): Promise<CommitSignature>;
  /** The signature status of the tag `tagName` (#1298); `unsigned` for a lightweight tag. */
  getTagSignature(repoPath: string, tagName: string): Promise<CommitSignature>;
  stageFile(repoPath: string, path: string): Promise<void>;
  unstageFile(repoPath: string, path: string): Promise<void>;
  /** Stages `paths` as one undo step; rejects, staging none of them, when one fails (#528). */
  stagePaths(repoPath: string, paths: string[]): Promise<void>;
  /** Unstages `paths` as one undo step; rejects, unstaging none of them, when one fails (#528). */
  unstagePaths(repoPath: string, paths: string[]): Promise<void>;
  stageHunk(repoPath: string, path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]): Promise<void>;
  stageLines(repoPath: string, path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]): Promise<void>;
  unstageHunk(repoPath: string, path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]): Promise<void>;
  unstageLines(repoPath: string, path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]): Promise<void>;
  discardHunk(repoPath: string, path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]): Promise<void>;
  /**
   * `path`'s staged (index) text for "Edit staged version…" (#1261), line endings as `\n`.
   * Rejects for a conflicted, intent-to-add or skip-worktree path, a symbolic link or submodule,
   * and a binary, non-UTF-8, mixed line ending or over 2 MiB blob.
   */
  readStagedText(repoPath: string, path: string): Promise<string>;
  /**
   * Saves `text` as `path`'s staged version (#1261), one undo step: a new blob of the same mode,
   * with the staged blob's line endings; the working tree is left alone. Rejects, saving nothing,
   * when the staged text is no longer `expected` (what `readStagedText` gave).
   */
  writeStagedText(repoPath: string, path: string, expected: string, text: string): Promise<void>;
  discardLines(repoPath: string, path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]): Promise<void>;
  discardFile(repoPath: string, path: string): Promise<void>;
  // Discards exactly `paths` (the list the user confirmed); folders are skipped and reported.
  discardAllUnstaged(repoPath: string, paths: string[]): Promise<void>;
  /**
   * Reverts (`reverse`) or applies a commit's file or hunk in the working tree (#448); never
   * commits. Rejects, changing nothing, when it doesn't apply. Recorded for Undo.
   */
  applyCommitChange(repoPath: string, change: CommitChangeRequest): Promise<void>;
  /** The patch text of `source` (#448). */
  getPatch(repoPath: string, source: PatchSource): Promise<PatchContent>;
  /**
   * Applies a patch file's content (a diff, or `git format-patch` mails in order) to the working
   * tree, all or nothing (#448); `how` also stages it, or commits each mail with its authorship
   * (#658). Recorded for Undo. As commits it runs `applypatch-msg`, `pre-applypatch` and
   * `post-applypatch` (#747), reported as `hookProgress` with `source: "Patch"`; a rejecting hook
   * resolves `HookFailed` and nothing is applied.
   */
  applyPatch(repoPath: string, content: PatchContent, how: PatchApply): Promise<PatchApplyOutcome>;
  /** What a patch file's content holds and whether it applies (#658); changes nothing. */
  previewPatch(repoPath: string, content: PatchContent): Promise<PatchPreview>;
  /** Asks the user where to save `content` and writes it: the path, or `null` when cancelled. */
  savePatchFile(suggestedName: string, content: PatchContent): Promise<string | null>;
  /** Asks the user for a patch file: its content, or `null` when cancelled. */
  openPatchFile(): Promise<PatchContent | null>;
  /**
   * Reads the patch file at `path`, one dropped on the window (#649, #818). Rejects for a file not
   * named like a patch (`.patch`, `.diff`, `.mbox`, `.txt`) or larger than 64 MB.
   */
  readPatchFile(path: string): Promise<PatchContent>;
  ignorePath(repoPath: string, pattern: string): Promise<void>;
  /** Adds `patterns` to `.gitignore` in one write and one undo step (#528). */
  ignorePaths(repoPath: string, patterns: string[]): Promise<void>;
  /**
   * Adds `patterns` to `.git/info/exclude` (the common dir's, for a linked worktree), "ignore on
   * this computer only" (#1394): one write and one undo step.
   */
  excludePaths(repoPath: string, patterns: string[]): Promise<void>;
  /**
   * `git rm --cached -r` (#1394): takes `paths` (files, or folders with everything below them)
   * out of the index and leaves them on disk, then adds `ignore`'s patterns to its file. All or
   * nothing, one undo step. Refuses an untracked path, a file whose staged content differs from
   * both the file and HEAD, a file outside the sparse checkout and a conflicted file.
   */
  stopTracking(repoPath: string, paths: string[], ignore: StopTrackingIgnore | null): Promise<void>;
  /**
   * `git update-index --chmod=±x` (#1399): sets the index mode of `paths` to 100755 or 100644,
   * keeping their staged content; with `core.fileMode` the work tree file's bit follows. One
   * undo step. Refuses an untracked or conflicted path, a symbolic link and a submodule.
   */
  setExecutable(repoPath: string, paths: string[], executable: boolean): Promise<void>;
  getDiffSettings(): Promise<DiffSettings>;
  setDiffSettings(settings: DiffSettings): Promise<void>;
  /**
   * Commits the index, running the commit hooks unless `noVerify` (which skips `pre-commit` and
   * `commit-msg`). A failing gate hook resolves `HookFailed`; only real failures reject. Hook
   * progress arrives on `subscribeHookProgress`. `signOff` adds the committer's `Signed-off-by`
   * after the trailers, as `git commit -s` (#1299). `options` (#1349): `all` stages every change
   * to a tracked file first, as `git commit -a` (nothing stays staged when the commit fails);
   * `allowEmpty` commits HEAD's tree unchanged. Without `allowEmpty` an unchanged tree is
   * refused, as `git commit` refuses it.
   */
  commit(
    repoPath: string,
    message: string,
    noVerify: boolean,
    trailers?: Trailer[],
    signOff?: boolean,
    options?: CommitOptions,
  ): Promise<CommitOutcome>;
  listBranches(repoPath: string): Promise<BranchInfo[]>;
  /** Creates `name` at `startPoint`; with `checkout` it switches to it too (#656). */
  createBranch(repoPath: string, name: string, startPoint: string, checkout: boolean): Promise<void>;
  /** Rejects with kind `LocalChanges` when local changes are in the way (#653). */
  switchBranch(repoPath: string, name: string): Promise<void>;
  /** The files whose local changes keep a switch to `name` from running (#653). */
  getSwitchConflicts(repoPath: string, name: string): Promise<string[]>;
  /** Stashes every local change, switches to `name`, and with `reapply` pops them there (#653). */
  stashAndSwitch(repoPath: string, name: string, reapply: boolean): Promise<StashSwitchOutcome>;
  /** Sets `user.name`/`user.email` for this repository, or with `global` for every one (#689). */
  setIdentity(repoPath: string, name: string, email: string, global: boolean): Promise<void>;
  /** How many commits of `name` no other branch has: what deleting it would leave on no branch (#996). */
  countCommitsOnlyOnBranch(repoPath: string, name: string): Promise<number>;
  deleteBranch(repoPath: string, name: string, force: boolean): Promise<void>;
  /** What Clean up branches offers against `target` (a full ref name; null: the default branch, #1318). */
  branchCleanup(repoPath: string, target: string | null): Promise<BranchCleanup>;
  /** Deletes the local branches `names` in one undo step; none when one is protected (#1318). */
  deleteBranches(repoPath: string, names: string[]): Promise<void>;
  /** Every local and remote-tracking branch tip's committer time (#1317). */
  listBranchTipTimes(repoPath: string): Promise<BranchTipTime[]>;
  renameBranch(repoPath: string, oldName: string, newName: string): Promise<void>;
  listWorktrees(repoPath: string): Promise<WorktreeInfo[]>;
  createWorktree(repoPath: string, name: string, path: string, branch: string, startPoint: string | null): Promise<void>;
  removeWorktree(repoPath: string, name: string): Promise<void>;
  pruneWorktrees(repoPath: string): Promise<void>;
  listSubmodules(repoPath: string): Promise<SubmoduleInfo[]>;
  initSubmodule(repoPath: string, path: string): Promise<void>;
  updateSubmodule(repoPath: string, path: string, recursive: boolean): Promise<void>;
  /**
   * `git submodule add [-b branch] url path` (#1258): clones, writes .gitmodules, stages the
   * gitlink. `https` is a token typed for it (#1287), offered once to the URL's host and saved
   * for the submodule's origin once it is added; resolves to whether saving it failed.
   */
  addSubmodule(
    repoPath: string,
    url: string,
    path: string,
    branch: string | null,
    https: { username: string; token: string } | null,
  ): Promise<boolean>;
  /** The Submodules section's actions (#1262), on every submodule; `recursive` goes into the checked-out ones. */
  syncSubmodules(repoPath: string, recursive: boolean): Promise<void>;
  initAllSubmodules(repoPath: string, recursive: boolean): Promise<void>;
  updateAllSubmodules(repoPath: string, recursive: boolean): Promise<void>;
  listReflogRefs(repoPath: string): Promise<string[]>;
  /** The newest `limit` entries of `reference`'s reflog, newest first (#1161). */
  getReflog(repoPath: string, reference: string, limit: number): Promise<ReflogEntry[]>;
  restoreReflogEntry(repoPath: string, reference: string, newId: string): Promise<void>;
  listRemotes(repoPath: string): Promise<RemoteInfo[]>;
  listRemoteBranches(repoPath: string, remoteName: string): Promise<string[]>;
  getCurrentUpstream(repoPath: string): Promise<UpstreamInfo | null>;
  getRemoteUpstreams(repoPath: string, name: string): Promise<UpstreamInfo[]>;
  addRemote(repoPath: string, name: string, fetchUrl: string, pushUrl: string | null): Promise<void>;
  renameRemote(repoPath: string, oldName: string, newName: string): Promise<void>;
  updateRemoteUrls(repoPath: string, name: string, fetchUrl: string, pushUrl: string | null): Promise<void>;
  removeRemote(repoPath: string, name: string, clearUpstreams: boolean): Promise<void>;
  saveHttpsCredential(repoPath: string, remoteName: string, username: string, token: string): Promise<void>;
  forgetHttpsCredential(repoPath: string, remoteName: string): Promise<void>;
  /**
   * Whether the credential `forgetHttpsCredential` would delete is saved (#1031): `null` when that
   * can't be told without the system credential store possibly asking to unlock it (nothing the
   * user did used it in this app session yet). Never returns the token.
   */
  hasHttpsCredential(repoPath: string, remoteName: string): Promise<boolean | null>;
  setRemoteAuthMode(repoPath: string, remoteName: string, mode: RemoteAuthMode, username: string | null): Promise<void>;
  setCurrentUpstream(repoPath: string, remoteName: string, remoteBranch: string): Promise<void>;
  clearCurrentUpstream(repoPath: string): Promise<void>;
  listTags(repoPath: string): Promise<TagInfo[]>;
  /** Tags `target` (a full commit id), or HEAD's commit when `null`; `message` makes it annotated. */
  createTag(repoPath: string, name: string, message: string | null, target: string | null): Promise<void>;
  deleteTag(repoPath: string, name: string): Promise<void>;
  /** `prune` `null` = git config decides (`remote.<name>.prune`, then `fetch.prune`). */
  fetchRemote(repoPath: string, remoteName: string, prune: boolean | null): Promise<string>;
  /**
   * Fetch more history (`git fetch --deepen`), the full history (`--unshallow`) or every branch of
   * a single-branch remote (#1319). Progress, cancel and the operation id as `fetchRemote`.
   */
  fetchHistory(repoPath: string, remoteName: string, history: HistoryFetch): Promise<string>;
  /** Every push runs the `pre-push` hook unless `noVerify`; a failure completes `HookFailed`. */
  pushCurrentBranch(repoPath: string, remoteName: string, noVerify: boolean): Promise<string>;
  pushTags(repoPath: string, remoteName: string, names: string[], noVerify: boolean): Promise<string>;
  /**
   * Push up to a commit (#1398): `commitId` (a full id) to `remoteBranch` on `remoteName`, or with
   * `remoteBranch` null to where Push sends the current branch. The local branch stays; never
   * forced. Reported as a `PushCommit` transfer.
   */
  pushCommit(repoPath: string, remoteName: string, commitId: string, remoteBranch: string | null, noVerify: boolean): Promise<string>;
  /**
   * Push notes (#1377): the notes ref (`core.notesRef`, else `refs/notes/commits`) to the same ref
   * on `remoteName`, as a `PushNotes` transfer; never forced.
   */
  pushNotes(repoPath: string, remoteName: string, noVerify: boolean): Promise<string>;
  /**
   * Fetches every remote in turn under one operation id. A failed remote arrives as a
   * `RemoteFailed` progress event; the operation completes unless every remote failed.
   */
  fetchAllRemotes(repoPath: string, prune: boolean | null): Promise<string>;
  /**
   * The "Fetch automatically" tick: a Fetch all reported as `BackgroundFetch` (with
   * `RemoteFailed` events like `fetchAllRemotes`). Resolves `null`, starting nothing, while the
   * repository has another operation queued or running (a fetch, pull, push, commit, …).
   * `intervalMinutes` is the setting's interval: a remote that can't be reached is skipped for
   * twice the interval, doubling with each failure in a row up to an hour (#462).
   */
  backgroundFetch(repoPath: string, prune: boolean | null, intervalMinutes: number): Promise<string | null>;
  /**
   * Pushes `localBranch` to `remoteBranch` on `remoteName`, and when `setUpstream` is set and the
   * push lands, records it as the branch's upstream.
   */
  pushBranch(repoPath: string, remoteName: string, localBranch: string, remoteBranch: string, setUpstream: boolean, noVerify: boolean): Promise<string>;
  /** Deletes the branch on the remote and its remote-tracking ref (runs `pre-push` unless `noVerify`). */
  deleteRemoteBranch(repoPath: string, remoteName: string, branchName: string, noVerify: boolean): Promise<string>;
  /** Deletes the tag on the remote only; the local tag stays (runs `pre-push` unless `noVerify`). */
  deleteRemoteTag(repoPath: string, remoteName: string, tagName: string, noVerify: boolean): Promise<string>;
  pullCurrentUpstream(repoPath: string): Promise<PullOutcome>;
  /**
   * How a diverged pull reconciles (#652): the strategy remembered for this repository, else the
   * one its git config sets (`pull.rebase`, `pull.ff=only`), else `null` (ask).
   */
  getPullStrategy(repoPath: string): Promise<PullStrategy | null>;
  setPullStrategy(repoPath: string, strategy: PullStrategy): Promise<void>;
  /**
   * Asks the backend to abort the in-flight transfer or hook run `operationId` (commit/amend/
   * Continue ids arrive on `subscribeHookProgress`). Resolves as soon as the
   * request is recorded, not when the transfer stops: the cancellation itself arrives as that
   * operation's terminal `subscribeTransferProgress` event with `errorKind: "Cancelled"`.
   * Unknown or already-finished ids are a no-op.
   */
  cancelTransfer(repoPath: string, operationId: string): Promise<void>;
  subscribeTransferProgress(listener: (progress: TransferProgress) => void): () => void;
  subscribeHookProgress(listener: (event: HookProgress) => void): () => void;
  /** The repository watchers' reports (#756), for every watched repository. */
  subscribeRepoWatch(listener: (event: RepoWatch) => void): () => void;
  /**
   * Up to `limit` entries of the repository's operation log older than entry `before` (from the
   * newest when `null`), newest first (#888). Answers at once, even while a command runs.
   */
  listOperations(repoPath: string, before: number | null, limit: number): Promise<OperationLogPage>;
  /**
   * Each entry added to or ended in any repository's operation log (#888), once the log was
   * listed: the backend starts reporting on the first `listOperations`.
   */
  subscribeOperationLog(listener: (change: OperationLogChange) => void): () => void;
  /**
   * Files dragged onto the window (#649), until the returned function is called. In VSCode
   * (#818) only drags that reach the webview: from the file manager, and from VSCode's Explorer
   * with Shift held.
   */
  subscribeFileDrops(listener: (event: FileDropEvent) => void): () => void;
  /**
   * The VSCode extension host's requests (#677), until the returned function is called; the host
   * holds them until the first subscription. Desktop: never calls `listener`.
   */
  subscribeHostRequests(listener: (request: HostRequest) => void): () => void;
  listStashes(repoPath: string): Promise<StashEntry[]>;
  saveStash(repoPath: string, options: StashOptions): Promise<void>;
  /**
   * Stashes the lines `lineIndices` of the unstaged hunk at `(oldStart, newStart)` of the tracked
   * file `path` (#1320), as `git stash push -p` does, and takes them out of the working tree; the
   * index is left alone. `expectedLines` is the hunk as displayed: rejects, changing nothing, when
   * it reads otherwise. One undo step for the working tree; the stash is kept as any other.
   */
  stashLines(
    repoPath: string,
    path: string,
    oldStart: number,
    newStart: number,
    hunk: HunkOptions,
    lineIndices: number[],
    expectedLines: string[],
    message: string | null,
  ): Promise<void>;
  /**
   * Applies `stash@{index}`; `restoreIndex` also restages what was staged. Resolves `Conflicted`
   * (instead of rejecting) when the stash applied with conflicts. `commitId` is the stash's id as
   * listed: the backend refuses ("The stash list changed; refresh and try again.") when
   * `stash@{index}` is now another stash. Same for `popStash` and `dropStash`.
   */
  applyStash(repoPath: string, index: number, commitId: string, restoreIndex: boolean): Promise<StashApplyOutcome>;
  /** Like `applyStash`, then drops the stash, but only when it applied without conflicts. */
  popStash(repoPath: string, index: number, commitId: string, restoreIndex: boolean): Promise<StashApplyOutcome>;
  /**
   * Branch from stash (#1300), `git stash branch`: creates `name` at the commit `stash@{index}`
   * (still `commitId`) was made on, switches to it and pops the stash there with its staged
   * changes. Refused before anything changes when the stash couldn't apply there.
   */
  branchFromStash(repoPath: string, name: string, index: number, commitId: string): Promise<StashApplyOutcome>;
  /** Files of the stash whose commit is `commitId`; rejects for an id that is not a stash. */
  getStashFiles(repoPath: string, commitId: string): Promise<StashFiles>;
  dropStash(repoPath: string, index: number, commitId: string): Promise<void>;
  /** Rejects with kind `BlameUnavailable` for a file over the size limit or a binary file. */
  getBlame(repoPath: string, commitId: string, path: string): Promise<Blame>;
  /** Merges a local branch name, or a full ref (`refs/remotes/...`), into the current branch. */
  mergeBranch(repoPath: string, branchName: string, options: MergeOptions): Promise<MergeOutcome>;
  /** The merge dialog's preselection: the choice remembered for this repo, else `merge.ff`. */
  getMergeOptions(repoPath: string): Promise<MergeOptions>;
  /** What merging `branchName` (as for `mergeBranch`) into the current branch would do (#1346). */
  getMergePreview(repoPath: string, branchName: string): Promise<MergePreview>;
  setMergeOptions(repoPath: string, options: MergeOptions): Promise<void>;
  getConflictHunks(repoPath: string, path: string): Promise<ConflictSegment[]>;
  resolveConflict(repoPath: string, path: string, resolvedContent: string): Promise<void>;
  abortMerge(repoPath: string): Promise<void>;
  getMergeMessage(repoPath: string): Promise<string | null>;
  getHeadInfo(repoPath: string): Promise<HeadInfo>;
  /** Amends HEAD; hooks and `noVerify` as for `commit`. `options.author` replaces HEAD's author. */
  amendCommit(repoPath: string, message: string, noVerify: boolean, options?: AmendOptions): Promise<CommitOutcome>;
  /** Both sides of `path` in `source`, for the image preview (each capped at 20 MB). */
  getFileSides(repoPath: string, path: string, source: DiffSource): Promise<FileSides>;
  /**
   * One folder (`dir`, `""` for the root) of `commitId`'s tree, folders first. With a non-blank
   * `filter`, every file whose path contains it instead (case-insensitive, at most 500) (#446).
   */
  getCommitTree(repoPath: string, commitId: string, dir: string, filter: string | null): Promise<TreeListing>;
  /** `path` as it is in `commitId`, for the read-only viewer. */
  getFileAtCommit(repoPath: string, commitId: string, path: string): Promise<FileContent>;
  /**
   * Asks where to save `path` as it is in `commitId`, then writes it there byte for byte.
   * Resolves the path written, or `null` when the user cancelled.
   */
  saveFileVersion(repoPath: string, commitId: string, path: string): Promise<string | null>;
  /**
   * "Export as archive…" (#1303): asks where to save (offering `request.suggestedName`), then
   * writes the commit's tree, or `request.folder`, there as `git archive` would, off the
   * repository's worker. Resolves the outcome, or `null` when the user cancelled the dialog.
   * Progress arrives on `subscribeArchiveProgress` with `request.operationId`.
   */
  exportArchive(repoPath: string, request: ArchiveRequest): Promise<ArchiveOutcome | null>;
  /** Every export's progress (#1303), for every repository. */
  subscribeArchiveProgress(listener: (progress: ArchiveProgress) => void): () => void;
  /** Writes `path` as it is in `commitId` to the work tree (not the index); one undo step. */
  restoreFileVersion(repoPath: string, commitId: string, path: string): Promise<void>;
  /**
   * Writes `path` as the stash `stashId` holds it to the work tree (#1396); `untracked`: one of
   * its untracked files, refused when something is already at `path`. One undo step.
   */
  restoreStashFile(repoPath: string, stashId: string, path: string, untracked: boolean): Promise<void>;
  /** Up to 20 recent authors (other than the current user), newest first. */
  listRecentAuthors(repoPath: string): Promise<SignatureInput[]>;
  /**
   * The commit box's starting text from `commit.template` (#1276), without the comment lines (or
   * the scissors line and below) git's cleanup would take out; `null` without a template.
   */
  getCommitTemplate(repoPath: string): Promise<string | null>;
  getCommitMessageSettings(): Promise<CommitMessageSettings>;
  setCommitMessageSettings(settings: CommitMessageSettings): Promise<void>;
  getFetchSettings(): Promise<FetchSettings>;
  setFetchSettings(settings: FetchSettings): Promise<void>;
  getKeybindingSettings(): Promise<KeybindingSettings>;
  setKeybindingSettings(settings: KeybindingSettings): Promise<void>;
  getAppearanceSettings(): Promise<AppearanceSettings>;
  setAppearanceSettings(settings: AppearanceSettings): Promise<void>;
  /**
   * The installed font families, sorted by name, for the code font suggestions (#858). Listed
   * by the backend (the webview can't); read from this computer only, never stored or sent.
   */
  listFontFamilies(): Promise<FontFamily[]>;
  /** Only the desktop app uses these; the VS Code extension updates through its marketplace. */
  getUpdateSettings(): Promise<UpdateSettings>;
  setUpdateSettings(settings: UpdateSettings): Promise<void>;
  /**
   * After a failed "Restart to update" (#1194): shows the window again and answers whether the app
   * has to be restarted. It does when the updater got the app ready to exit first, as it does on
   * Windows before it starts the installer: the window hidden, the repositories stopped and the
   * downloaded update dropped. Desktop only: the VSCode extension rejects without calling anything.
   */
  recoverFromFailedUpdate(): Promise<boolean>;
  /**
   * The running system's version, so the updater can pass over a release that needs a newer one
   * (#1513). Desktop only: the VSCode extension rejects without calling anything.
   */
  getSystemVersion(): Promise<SystemVersion>;
  /**
   * Shows the log a bug report needs (#1491): the desktop app opens the folder of
   * `browsitory.log` in the file manager, the VSCode extension shows its "Browsitory" output
   * channel.
   */
  openLogs(): Promise<void>;
  /**
   * Zooms the desktop window's page by `factor` (1 is the built-in size, #1459). The VSCode
   * extension rejects without calling anything: VSCode's own zoom scales its window.
   */
  setZoom(factor: number): Promise<void>;
  /** Labels of the next undo/redo step for this repo; `null` when the stack is empty. */
  getUndoState(repoPath: string): Promise<UndoState>;
  /** Refusals (`Nothing`, `RepositoryChanged`, `BranchHeld`, `FileNotSaved`, `OperationInProgress`) resolve; only real failures reject. */
  /**
   * Undoes the newest step; with `expected` (its `UndoState.undoId`, #1490) only when it is that
   * step, else resolves `Superseded` and restores nothing.
   */
  undo(repoPath: string, expected?: string): Promise<UndoOutcome>;
  redo(repoPath: string): Promise<UndoOutcome>;
  /**
   * Forgets the undo and redo history of the repository (its open worktree) and removes the refs
   * that keep its snapshots of uncommitted, untracked and discarded files (#1123).
   */
  clearUndoHistory(repoPath: string): Promise<void>;
  /**
   * `mainline` (1-based parent) is required for a merge commit and refused for any other.
   * `recordOrigin` adds `(cherry picked from commit <id>)`, as `git cherry-pick -x` (#1350).
   */
  cherryPick(repoPath: string, commitId: string, mainline?: number | null, recordOrigin?: boolean): Promise<PickOutcome>;
  revertCommit(repoPath: string, commitId: string, mainline?: number | null): Promise<PickOutcome>;
  /**
   * Picks several commits as one sequence. Ids are oldest-first; cherry-pick applies them in that
   * order. A conflict pauses it (see `HeadInfo.sequence`) until `continueSequence`/`abortSequence`.
   * `recordOrigin` as for `cherryPick`, kept for Continue.
   */
  cherryPickMany(repoPath: string, commitIdsOldestFirst: string[], recordOrigin?: boolean): Promise<SequenceOutcome>;
  /**
   * Cherry-picks (`kind` `CherryPick`, oldest first) or reverts (newest first) the commits without
   * committing, as `git cherry-pick -n` / `git revert -n` (#1350): their combined change is
   * staged, `getMergeMessage` holds the last one's message, HEAD stays, no operation is left in
   * progress. One undo step. `mainline` only for a single merge commit.
   */
  applyWithoutCommit(
    repoPath: string,
    kind: SequenceKind,
    commitIdsOldestFirst: string[],
    mainline: number | null,
    recordOrigin: boolean,
  ): Promise<StagedOutcome>;
  /** Like `cherryPickMany`, but reverts, newest-first (as `git revert A..B`). */
  revertMany(repoPath: string, commitIdsOldestFirst: string[]): Promise<SequenceOutcome>;
  /**
   * Continues a paused sequence. The step it commits runs the commit hooks unless `noVerify`
   * (default false); a failing one resolves `HookFailed`. Hook progress arrives on
   * `subscribeHookProgress`.
   */
  continueSequence(repoPath: string, noVerify?: boolean): Promise<SequenceOutcome>;
  /**
   * Aborts the stored sequence; without one, a terminal `git cherry-pick A B C` (see
   * `HeadInfo.terminalSequence`) like `git cherry-pick --abort` (#253). Confirm first when it
   * `rewinds`: its commits are removed. A terminal sequence is aborted only with `confirmed`
   * (what the user saw); if it no longer matches, the call rejects and nothing changes.
   */
  abortSequence(repoPath: string, confirmed?: ConfirmedAbort | null): Promise<SequenceAbort>;
  resetToCommit(repoPath: string, commitId: string, mode: ResetMode): Promise<void>;
  checkoutCommit(repoPath: string, commitId: string): Promise<void>;
  /** Starts a bisect with `bad` (and `good`): `git bisect start <bad> [<good>]` (#1278). */
  bisectStart(repoPath: string, bad: string, good: string | null): Promise<void>;
  /** Marks `commitId` in the bisect, then checks out the next commit to test. */
  bisectMark(repoPath: string, mark: BisectMark, commitId: string): Promise<void>;
  /** Ends the bisect where it started. */
  bisectReset(repoPath: string): Promise<void>;
  /** Resolves with the transfer operation id; progress arrives via `subscribeTransferProgress`. */
  forcePushCurrentBranch(repoPath: string, remoteName: string, noVerify: boolean, leases: ForcePushLease[]): Promise<string>;
  /** What a force push of the current branch to `remoteName` replaces, for its confirmation (#1493). */
  getForcePushPreview(repoPath: string, remoteName: string): Promise<ForcePushPreview>;
  resolveAddDeleteConflict(repoPath: string, path: string, choice: FileConflictChoice): Promise<void>;
  /** Takes one side's whole file for any conflict shape (`git checkout --ours/--theirs` + add). */
  resolveWholeFile(repoPath: string, path: string, side: ConflictSide): Promise<void>;
  /**
   * `resolveWholeFile` for each of `paths` (#1395), in one index write. A symbolic link or
   * submodule conflict is left as it is and named in `leftOut`. Not an undo step, as no conflict
   * resolution is: aborting the merge or rebase undoes it.
   */
  resolveWholeFiles(repoPath: string, paths: string[], side: ConflictSide): Promise<BatchResolution>;
  commitsSince(repoPath: string, onto: string): Promise<RebasePlanCommit[]>;
  /**
   * `edit` names a one-click history edit's Undo entry (#473); omitted for a planned rebase. A
   * refusing `pre-rebase` hook rejects with kind `HookFailed` (#1360); `noVerify` skips it.
   */
  startRebase(
    repoPath: string,
    onto: string,
    plan: RebasePlanEntry[],
    edit?: HistoryEditTarget | null,
    noVerify?: boolean,
  ): Promise<RebaseStepResult>;
  /**
   * "Pull with rebase" onto `upstreamRef` (#1326): the rebase `git pull --rebase` runs (both sides
   * of a local merge replayed, the merge dropped), pausing on a conflict like `startRebase`; with
   * `keepMerges` (`pull.rebase=merges`) one that keeps the merges, which refuses a conflict.
   * `pre-rebase` as for `startRebase`.
   */
  pullRebase(repoPath: string, upstreamRef: string, keepMerges: boolean, noVerify?: boolean): Promise<RebaseStepResult>;
  /**
   * `message` replaces the message of the step Continue commits (an edit stop's, #882). At an
   * edit stop, changes not staged reject with kind `RestLeft` unless `rest` says what to do with
   * them (#884; `getEditRest` names them).
   */
  rebaseContinue(repoPath: string, message?: string, rest?: EditRest): Promise<RebaseStepResult>;
  /**
   * Split a commit (#884): commits what is staged at the edit stop as a part of the edited
   * commit, keeping its author; the rebase stays paused there. Resolves the part's id.
   */
  rebaseCommitPart(repoPath: string, message: string): Promise<string>;
  /** The edit stop's changes not staged (#884), sorted by path; empty without one. */
  getEditRest(repoPath: string): Promise<string[]>;
  /**
   * Folds the staged changes into `commitId`, a commit of the current branch (#883): the latest
   * commit is amended, an older one gets them through a rebase that pauses on a conflict.
   * `pre-rebase` as for `startRebase`.
   */
  foldStagedInto(repoPath: string, commitId: string, noVerify?: boolean): Promise<RebaseStepResult>;
  abortRebase(repoPath: string): Promise<RebaseAbort>;
  detectForgeRepository(repoPath: string): Promise<ForgeRepository[]>;
  saveForgeToken(repoPath: string, provider: ForgeProvider, account: string, token: string): Promise<void>;
  forgetForgeToken(repoPath: string, provider: ForgeProvider, account: string): Promise<void>;
  listPullRequests(repoPath: string, remoteName: string, account: string): Promise<PullRequestList>;
  createPullRequest(repoPath: string, remoteName: string, account: string, pullRequest: CreatePullRequest): Promise<PullRequest>;
  /**
   * Fetches a pull request's head commit from `remoteName` (#1348), reported as a Fetch
   * (transfer progress). Rejects naming a pull ref the remote doesn't have.
   */
  fetchPullRequest(repoPath: string, remoteName: string, pullRequest: PullRequestCheckout): Promise<PullRequestHead>;
  /**
   * Makes or updates pull request `number`'s branch `pr/<number>-<source>` at `commitId`, one
   * undo step; a branch it makes tracks `upstream`. Never switches, and `reset` only moves a
   * diverged branch that isn't checked out.
   */
  setPullRequestBranch(
    repoPath: string,
    number: number,
    sourceBranch: string,
    commitId: string,
    upstream: RemoteBranchRef | null,
    reset: boolean,
  ): Promise<PullRequestBranch>;
  // Opens `url` in the user's default external browser/handler rather than navigating this
  // app's own window away from the app entirely (see `tauriRepoClient.ts`). Callers: the pull
  // request panel, the user guide command and commit message links (#612). Both transports
  // refuse anything but an `http`/`https` URL.
  openExternalUrl(url: string): Promise<void>;
  // External tools. The five launch methods (`openInEditor` … `openMergeTool`) are answered by
  // the VSCode extension host itself (see `sidecarBridge.ts`'s `NATIVE_METHODS`); the desktop
  // app spawns the programs from Rust. `line` is 1-based, `null` when unknown.
  openInEditor(repoPath: string, path: string, line: number | null): Promise<void>;
  // `path === null` reveals the work tree root.
  revealInFileManager(repoPath: string, path: string | null): Promise<void>;
  openTerminal(repoPath: string): Promise<void>;
  // Which of `.gitignore` and `.gitattributes` exist at the work tree root, in that order;
  // `null` for a bare repository (#624). A symbolic link counts as existing.
  getRootFiles(repoPath: string): Promise<RootFileName[] | null>;
  // Creates a missing `.gitignore` or `.gitattributes` at the work tree root, empty, so
  // `openInEditor` can open it; an existing file is left as it is. No other name or path, and
  // never through a symbolic link (#624).
  createRootFile(repoPath: string, name: RootFileName): Promise<void>;
  // Opens `.git/info/exclude` (the main repository's for a linked worktree) in the editor,
  // creating it empty when missing (#1418).
  openInfoExclude(repoPath: string): Promise<void>;
  openDiffTool(repoPath: string, path: string, source: DiffSource): Promise<void>;
  // Resolves when the tool exits on desktop, and at once with "HandedOff" in VSCode.
  openMergeTool(repoPath: string, path: string): Promise<MergeToolOutcome>;
  // With `force: false` a file that still has conflict markers is never staged
  // ("MarkersRemain"); the caller asks and retries with `force: true`.
  markResolved(repoPath: string, path: string, force: boolean): Promise<MarkResolvedOutcome>;
  // `git rerere forget <path>` (#1420): the recorded resolution of the file's conflict is
  // dropped, and the next one is recorded at the commit. The index and the file stay as they are.
  forgetResolution(repoPath: string, path: string): Promise<void>;
  // `markResolved` for each of `paths` (#1395): resolves with the ones left conflicted because
  // they still contain conflict markers (always none with `force: true`).
  markResolvedPaths(repoPath: string, paths: string[], force: boolean): Promise<string[]>;
  getExternalToolSettings(): Promise<ExternalToolSettings>;
  setExternalToolSettings(settings: ExternalToolSettings): Promise<void>;
  getSshSettings(): Promise<SshSettings>;
  /** Refuses a program that can't be found. */
  setSshSettings(settings: SshSettings): Promise<void>;
  /**
   * What the built-in SSH transport's last failed connection needs answered (#1467): after a
   * transfer failed with `SshHostKey` or `SshKeyPassphrase`; `null` when nothing is waiting.
   */
  sshPrompt(): Promise<SshPrompt | null>;
  /** Adds the unknown host key shown with `fingerprint` to `~/.ssh/known_hosts`. */
  acceptSshHostKey(host: string, port: number, fingerprint: string): Promise<void>;
  /** The passphrase of the key file `key`, for its next connection only: never stored. */
  unlockSshKey(key: string, passphrase: string): Promise<void>;
  /** The app-wide user commands and, with `repoPath`, that repository's own (#893). */
  listUserCommands(repoPath: string | null): Promise<UserCommands>;
  /**
   * Replaces the app-wide user commands (`repoPath` `null`) or one repository's, in order, and
   * resolves them as stored. Rejects, storing nothing, when one is invalid.
   */
  setUserCommands(repoPath: string | null, commands: UserCommandInput[]): Promise<UserCommand[]>;
  /** Splits and checks a user command line without running it; rejects when it is invalid. */
  checkUserCommand(commandLine: string, workingDirectory: string | null): Promise<UserCommandCheck>;
  /**
   * Runs the stored user command `commandId` on `context` (#894) as run `runId`, which
   * `cancelUserCommand` stops. Resolves when it ends, also when it failed; rejects when it can't
   * start (gone, a value missing, its program not found).
   */
  runUserCommand(repoPath: string, commandId: string, runId: string, context: UserCommandContext): Promise<UserCommandRun>;
  /** Stops the run `runId`; nothing when it already ended. */
  cancelUserCommand(runId: string): Promise<void>;
  // The `diff.tool`/`merge.tool` git would use for this repo (repository-level tool settings
  // are reported with a `problem`, because Browsitory ignores them).
  getGitTools(repoPath: string): Promise<GitTools>;
  // Single choke point for frontend failure logging (see `frontend/src/lib/logger.ts`'s global
  // `error`/`unhandledrejection` handlers, the only caller): each transport routes it into its
  // own durable log sink — `tauriRepoClient.ts` writes to the same rotated log file as the Rust
  // backend via `@tauri-apps/plugin-log`, `vscodeRepoClient.ts` forwards it to the extension
  // host's "Browsitory" output channel — so a bug report doesn't need console access to a
  // running session to diagnose, regardless of transport.
  logFrontendError(context: string, error: unknown): Promise<void>;
}
