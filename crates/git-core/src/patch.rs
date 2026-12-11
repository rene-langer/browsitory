//! Patches (#448): a commit's file or hunk reverted or applied in the working tree, patch text
//! for a commit, several commits, a commit's file or the staged changes, and a patch file
//! applied to the working tree.
//!
//! Nothing here commits. Every apply runs libgit2's check first and changes nothing when the
//! patch doesn't apply, like `git apply`. libgit2 applies a hunk only at the exact line its header
//! names, so before the check each text hunk is moved to where its old lines are now (the nearest
//! match to that line, as `git apply` searches), which lets a commit's hunk land in a file that
//! has changed above it since. No fuzz: the old lines must match exactly.
//!
//! The guards are those of discarding a hunk: no path outside the repository or in `.git`,
//! nothing written through a symbolic link, no folder recreated over a file, and on a file system
//! that ignores case no file created next to one whose name differs only in case.
//!
//! libgit2 reads a symbolic link in the working tree through it, so it would compare a link's
//! patch with the file the link points to (#563). Changes to links are left out of its apply and
//! made here instead, as `git apply` makes them: each link the patch changes or removes must
//! point where the patch says it did, checked with the rest before anything is written.

use std::ffi::OsStr;
use std::path::{Component, Path};

use thiserror::Error;

use crate::hooks::{self, HookInvocation, HookOptions};

use crate::diff::{DiffOptions, HunkOptions};
use crate::line_patch::{self, Direction, FileRef, HunkRef, PatchLine};
use crate::worktree_guard;

#[derive(Debug, Error)]
pub enum PatchError {
    #[error("{0}")]
    Git(#[from] git2::Error),
    #[error("repository has no working directory (bare repository)")]
    NoWorkdir,
    #[error("hunk not found (the commit's diff has changed since it was shown)")]
    HunkNotFound,
    #[error("The commit doesn't change {0}.")]
    NothingToApply(String),
    #[error("There are no staged changes.")]
    NothingStaged,
    #[error("There are no unstaged changes in those files.")]
    NothingUnstaged,
    #[error("Pick at least one commit.")]
    NoCommits,
    /// libgit2's check refused the patch; nothing was written.
    #[error("The patch doesn't apply to the working tree, which was left unchanged: {0}")]
    DoesNotApply(String),
    #[error("The file holds no patch.")]
    EmptyPatch,
    #[error("That file isn't a patch Browsitory can read: {0}")]
    Unreadable(String),
    #[error("The patch names '{0}', which is outside the repository.")]
    InvalidPath(String),
    #[error("'{0}' is beyond a symbolic link.")]
    BeyondSymlink(String),
    #[error("'{0}' is a symbolic link in the working tree; the patch changes a file there.")]
    LinkInPlace(String),
    /// A link the patch writes would point into the repository's git folder.
    #[error(
        "The patch makes '{path}' a symbolic link into the repository's .git folder ('{target}')."
    )]
    LinkIntoGitDir { path: String, target: String },
    /// A folder on the way to `path` is a file in the working tree (#154).
    #[error("Couldn't apply to '{path}': '{parent}' is now a file, not a folder.")]
    FolderIsNowAFile { path: String, parent: String },
    /// The patch creates `path` next to `existing`, which differs only in case (#403).
    #[error("The patch creates '{path}', but '{existing}' differs from it only in case and this file system can't hold both.")]
    CasePair { path: String, existing: String },
    /// Applying and staging: the work tree's `path` differs from the index (#536).
    #[error("'{0}' has unstaged changes, so the result can't be staged. Stage or stash them first, or apply without staging.")]
    UnstagedChanges(String),
    /// "Apply as commits" (#658): a part of the file has no mail headers to commit it with.
    #[error("The patch isn't a series of git format-patch mails, so it has no author or message to commit with. Apply it, or apply and stage it, instead.")]
    NotMails,
    /// "Apply as commits" with staged changes, which the commits would take in.
    #[error(
        "There are staged changes. Commit or unstage them before applying a patch as commits."
    )]
    StagedChanges,
    /// "Apply as commits" while a merge, rebase, cherry-pick or revert is in progress.
    #[error("Finish or abort the operation in progress before applying a patch as commits.")]
    OperationInProgress,
    #[error("Set your name and email for commits before applying a patch as commits.")]
    MissingIdentity,
    /// "Apply as commits": the `Date:` header of the mail `subject` is one git can't read, which
    /// `git am` refuses (#1410).
    #[error("The mail \"{subject}\" has a date git can't read (invalid date format: {date}). Nothing was applied.")]
    InvalidDate { subject: String, date: String },
    /// "Apply as commits" (#747): `applypatch-msg` or `pre-applypatch` rejected the mail
    /// `subject` (or couldn't start), so the whole patch was taken back. `output` is what the
    /// user sees.
    #[error("The {hook} hook failed on \"{subject}\". Nothing was applied.")]
    HookFailed {
        hook: String,
        output: String,
        subject: String,
    },
    /// A hook was cancelled; the whole patch was taken back.
    #[error("{0}")]
    Hook(#[from] hooks::HookError),
    #[error("{0}")]
    Sign(#[from] crate::signing::SignError),
    #[error("{0}")]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// A file the patch writes uses an external filter driver (#1063); nothing changed.
    #[error(transparent)]
    ExternalFilter(#[from] crate::ExternalFilter),
    /// A setting written without a value that libgit2 would crash on (#1182); nothing
    /// changed.
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
}

impl From<crate::diff::DiffError> for PatchError {
    fn from(error: crate::diff::DiffError) -> Self {
        match error {
            crate::diff::DiffError::Diff(e) => PatchError::Git(e),
            crate::diff::DiffError::Io(e) => PatchError::Io(e),
            other => PatchError::Git(git2::Error::from_str(&other.to_string())),
        }
    }
}

/// A hunk of a commit's diff, as the commit view showed it: `(old_start, new_start)` read with
/// `options` (whitespace significant, as for staging).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitHunk {
    pub old_start: u32,
    pub new_start: u32,
    pub options: HunkOptions,
}

/// Where an apply lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyTarget {
    /// The working tree only: the result shows as unstaged changes.
    WorkTree,
    /// The working tree and the index (`git apply --index`): the touched files must have no
    /// unstaged changes.
    WorkTreeAndIndex,
}

impl ApplyTarget {
    fn location(self) -> git2::ApplyLocation {
        match self {
            ApplyTarget::WorkTree => git2::ApplyLocation::WorkDir,
            ApplyTarget::WorkTreeAndIndex => git2::ApplyLocation::Both,
        }
    }
}

/// How a patch file is applied (#658).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchApply {
    /// To the working tree only, as unstaged changes.
    WorkTree,
    /// To the working tree and the index (`git apply --index`).
    Stage,
    /// Each mail committed with its author, date and message (like `git am`); the committer is
    /// the current user.
    Commits,
}

/// What applying a patch file produced, as it crosses IPC (#747): a hook rejecting a mail is an
/// expected outcome the UI renders, like `commit::CommitOutcome::HookFailed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchApplyOutcome {
    Applied,
    /// See [`PatchError::HookFailed`]: nothing was applied.
    HookFailed {
        hook: String,
        output: String,
        subject: String,
    },
}

impl PatchApplyOutcome {
    /// `Ok` for a patch applied or rejected by a hook; any other failure stays an error.
    pub fn from_result<T>(result: Result<T, PatchError>) -> Result<Self, PatchError> {
        match result {
            Ok(_) => Ok(PatchApplyOutcome::Applied),
            Err(PatchError::HookFailed {
                hook,
                output,
                subject,
            }) => Ok(PatchApplyOutcome::HookFailed {
                hook,
                output,
                subject,
            }),
            Err(error) => Err(error),
        }
    }
}

/// What a patch file holds and whether it applies (#658), read without changing anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchPreview {
    /// One part per mail, in order (one part for a plain diff).
    pub parts: Vec<PreviewPart>,
    /// Why the patch doesn't apply to the working tree (the reason applying it would give), or
    /// `None`. Every part is checked for the paths it names; the first part is also checked
    /// against the working tree, the later ones only when they are applied (they build on it).
    pub problem: Option<String>,
}

/// One mail of a patch file, or the whole of a plain diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewPart {
    /// The mail's author and message; `None` for a plain diff.
    pub mail: Option<PreviewMail>,
    pub files: Vec<PreviewFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewMail {
    pub subject: String,
    pub body: String,
    pub author_name: String,
    pub author_email: String,
    /// Seconds since the epoch, when the mail's date could be read.
    pub timestamp: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewFile {
    pub path: String,
    /// The old path of a rename or copy.
    pub old_path: Option<String>,
    pub status: PreviewStatus,
    pub additions: usize,
    pub deletions: usize,
    pub binary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewStatus {
    Added,
    Deleted,
    Modified,
    Renamed,
    Copied,
}

/// The context a hunk keeps when it is applied: what the commit view shows may be the whole
/// file, which would only apply to an unchanged file.
const APPLY_CONTEXT_LINES: usize = 3;

/// Applies (`reverse: false`) or reverts (`reverse: true`) `path`'s change in `commit_id` (against
/// its first parent), or only `hunk` of it, in the working tree. `old_path` is set for a rename
/// the commit view paired (the hunk is then one of the rename's diff).
pub fn apply_commit_change(
    repo: &git2::Repository,
    commit_id: &str,
    path: &str,
    old_path: Option<&str>,
    hunk: Option<CommitHunk>,
    reverse: bool,
    target: ApplyTarget,
) -> Result<(), PatchError> {
    crate::valueless_setting::refuse_for_checkout::<PatchError>(repo)?;
    let patch = match hunk {
        None => commit_file_diff_bytes(repo, commit_id, path, old_path, reverse)?,
        Some(hunk) => commit_hunk_patch(repo, commit_id, path, old_path, hunk, reverse)?,
    };
    if patch.is_empty() {
        return Err(PatchError::NothingToApply(path.to_string()));
    }
    apply_one(repo, &patch, target)
}

/// `path`'s change in `commit_id` (and `old_path`'s, for a paired rename), as patch text: a
/// plain `git diff` of that file, binary content included.
pub fn commit_file_patch(
    repo: &git2::Repository,
    commit_id: &str,
    path: &str,
    old_path: Option<&str>,
) -> Result<Vec<u8>, PatchError> {
    let patch = commit_file_diff_bytes(repo, commit_id, path, old_path, false)?;
    if patch.is_empty() {
        return Err(PatchError::NothingToApply(path.to_string()));
    }
    Ok(patch)
}

/// `commit_ids` (oldest first) as one mailbox of `git format-patch` mails, `[PATCH n/m]` when
/// there are several. Each commit is diffed against its first parent, renames detected and
/// binary content included.
pub fn commits_patch(
    repo: &git2::Repository,
    commit_ids: &[String],
) -> Result<Vec<u8>, PatchError> {
    if commit_ids.is_empty() {
        return Err(PatchError::NoCommits);
    }
    let mut out = Vec::new();
    let count = commit_ids.len();
    for (index, id) in commit_ids.iter().enumerate() {
        let commit = repo.find_commit(git2::Oid::from_str(id)?)?;
        let parent_tree = commit.parent(0).ok().map(|p| p.tree()).transpose()?;
        let tree = commit.tree()?;
        let mut opts = git2::DiffOptions::new();
        opts.show_binary(true);
        let mut diff =
            repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), Some(&mut opts))?;
        crate::diff::detect_renames(&mut diff)?;
        let message = crate::message_text::message(&commit);
        let (summary, body) = split_message(&message);
        let author = crate::message_text::author(&commit)?;
        let mut email_opts = git2::EmailCreateOptions::new();
        let email = git2::Email::from_diff(
            &diff,
            index + 1,
            count,
            &commit.id(),
            &summary,
            &body,
            &author,
            &mut email_opts,
        )?;
        let from = crate::patch_mail::from_header(
            &String::from_utf8_lossy(author.name_bytes()),
            &String::from_utf8_lossy(author.email_bytes()),
        );
        let subject = crate::patch_mail::subject_headers(&summary, index + 1, count, &message);
        // `git format-patch --stdout` puts a blank line between two mails.
        if index > 0 {
            out.push(b'\n');
        }
        out.extend_from_slice(&with_git_headers(email.as_slice(), &from, &subject));
    }
    Ok(out)
}

/// libgit2's `email` with its `From:` and `Subject:` header lines replaced by `from` and
/// `subject`, and its signature after a `-- ` line, as `git format-patch` writes them (#1228).
fn with_git_headers(email: &[u8], from: &str, subject: &str) -> Vec<u8> {
    let header_end = email
        .windows(2)
        .position(|pair| pair == b"\n\n")
        .map_or(email.len(), |at| at + 1);
    let (header, rest) = email.split_at(header_end);
    let mut out = Vec::with_capacity(email.len() + from.len() + subject.len());
    for line in header.split_inclusive(|&b| b == b'\n') {
        if line.starts_with(b"From: ") {
            out.extend_from_slice(from.as_bytes());
        } else if line.starts_with(b"Subject: ") {
            out.extend_from_slice(subject.as_bytes());
        } else {
            out.extend_from_slice(line);
        }
    }
    // libgit2 writes its signature after "--"; git (and RFC 3676) after "-- ".
    const LIBGIT2_SIGNATURE: &[u8] = b"\n--\nlibgit2 ";
    match rest
        .windows(LIBGIT2_SIGNATURE.len())
        .rposition(|window| window == LIBGIT2_SIGNATURE)
    {
        Some(at) => {
            out.extend_from_slice(&rest[..at]);
            out.extend_from_slice(b"\n-- \nlibgit2 ");
            out.extend_from_slice(&rest[at + LIBGIT2_SIGNATURE.len()..]);
        }
        None => out.extend_from_slice(rest),
    }
    out
}

/// The staged changes (HEAD → index) as patch text, renames detected and binary content
/// included.
pub fn staged_patch(repo: &git2::Repository) -> Result<Vec<u8>, PatchError> {
    let head_tree = match repo.head() {
        Ok(head) => Some(head.peel_to_tree()?),
        Err(e)
            if e.code() == git2::ErrorCode::UnbornBranch
                || e.code() == git2::ErrorCode::NotFound =>
        {
            None
        }
        Err(e) => return Err(e.into()),
    };
    let mut opts = git2::DiffOptions::new();
    opts.show_binary(true);
    let mut diff = repo.diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))?;
    crate::diff::detect_renames(&mut diff)?;
    let mut out = Vec::new();
    for index in 0..diff.deltas().len() {
        if let Some(mut patch) = git2::Patch::from_diff(&diff, index)? {
            out.extend_from_slice(&patch.to_buf()?);
        }
    }
    if out.is_empty() {
        return Err(PatchError::NothingStaged);
    }
    Ok(out)
}

/// The unstaged changes (index → working tree) of `paths` as patch text, like `git diff --
/// <paths>`, binary content included; an untracked file among them is a new file (#1321).
pub fn unstaged_patch(repo: &git2::Repository, paths: &[String]) -> Result<Vec<u8>, PatchError> {
    if paths.is_empty() {
        return Err(PatchError::NothingUnstaged);
    }
    let mut opts = git2::DiffOptions::new();
    opts.show_binary(true)
        .disable_pathspec_match(true)
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .show_untracked_content(true);
    for path in paths {
        opts.pathspec(path);
    }
    let diff = repo.diff_index_to_workdir(None, Some(&mut opts))?;
    let mut out = Vec::new();
    for index in 0..diff.deltas().len() {
        if let Some(mut patch) = git2::Patch::from_diff(&diff, index)? {
            out.extend_from_slice(&patch.to_buf()?);
        }
    }
    if out.is_empty() {
        return Err(PatchError::NothingUnstaged);
    }
    Ok(out)
}

/// One hunk of a working-tree file's diff as a one-hunk patch (#1321): the hunk the diff pane
/// showed at `(old_start, new_start)` with `options`, of the staged diff (HEAD → index) or the
/// unstaged one (index → working tree, an untracked file as a new file), its context trimmed to
/// `APPLY_CONTEXT_LINES` on each side.
pub fn working_hunk_patch(
    repo: &git2::Repository,
    path: &str,
    staged: bool,
    old_start: u32,
    new_start: u32,
    options: HunkOptions,
) -> Result<Vec<u8>, PatchError> {
    let mut opts = crate::diff::working_diff_options(path, staged, &options.diff_options());
    let diff = if staged {
        let head_tree = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
        repo.diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))?
    } else {
        repo.diff_index_to_workdir(None, Some(&mut opts))?
    };
    let found = crate::stage::find_hunk(&diff, path, old_start, new_start)
        .map_err(|_| PatchError::HunkNotFound)?;
    let (lines, old_start, new_start) = trim_context(&found.lines, old_start, new_start);
    let selected: Vec<u32> = (0..lines.len() as u32)
        .filter(|&i| matches!(lines[i as usize].origin, '+' | '-'))
        .collect();
    let file = FileRef {
        path,
        old_absent: found.old_absent,
        new_absent: found.new_absent,
        old_mode: found.old_mode,
        new_mode: found.new_mode,
        allow_delete: true,
    };
    line_patch::build(
        &file,
        &HunkRef {
            old_start,
            new_start,
        },
        &lines,
        &selected,
        Direction::Forward,
    )
    .map_err(|_| PatchError::HunkNotFound)
}

/// Applies the patch file `content` to the working tree: a plain diff, or one or more
/// `git format-patch` mails, applied in order. When any of them doesn't apply, the files the
/// earlier ones changed are put back and the folders they created removed, so the working tree
/// is left as it was.
pub fn apply_patch(repo: &git2::Repository, content: &[u8]) -> Result<(), PatchError> {
    apply_patch_as(repo, content, PatchApply::WorkTree).map(|_| ())
}

/// [`apply_patch`], choosing how (#658): to the working tree, to the working tree and the index,
/// or as commits, each mail committed with its own author, date and message (the committer is
/// the current user, signed when `commit.gpgSign` asks for it). All or nothing: when a mail
/// doesn't apply (or can't be committed), the working tree, the index and HEAD are put back.
/// Returns the commits made, oldest first (none unless `PatchApply::Commits`).
///
/// Every part goes through the same checks as [`apply_patch`] before anything is written.
/// "As commits" also needs every part to be a mail, no staged changes, no operation in
/// progress and a name and email to commit with. It runs `git am`'s hooks with default options
/// (see [`apply_patch_with`]).
pub fn apply_patch_as(
    repo: &git2::Repository,
    content: &[u8],
    how: PatchApply,
) -> Result<Vec<String>, PatchError> {
    apply_patch_with(repo, content, how, HookOptions::default())
}

/// [`apply_patch_as`] with hook options (#747). As commits it runs the hooks `git am` runs, for
/// each mail in turn: `applypatch-msg <message file>` before the mail is applied (it may
/// rewrite the message, or reject the mail), then, once the mail is in the index,
/// `pre-applypatch` (it may reject the mail; files it stages are committed). Both are skipped by
/// `hooks.no_verify`. A rejection is [`PatchError::HookFailed`], a cancel
/// [`PatchError::Hook`], and either takes the whole patch back like a mail that doesn't apply.
/// `post-applypatch` runs once per commit, oldest first, only after the whole series landed (so
/// none runs for commits that are taken back; `git am` runs it right after each commit); its
/// result is ignored. Applying without committing runs no hooks.
pub fn apply_patch_with(
    repo: &git2::Repository,
    content: &[u8],
    how: PatchApply,
    mut hooks: HookOptions<'_>,
) -> Result<Vec<String>, PatchError> {
    crate::valueless_setting::refuse_for_checkout::<PatchError>(repo)?;
    let target = match how {
        PatchApply::WorkTree => ApplyTarget::WorkTree,
        PatchApply::Stage | PatchApply::Commits => ApplyTarget::WorkTreeAndIndex,
    };
    let parts = split_mails(content);
    if parts.len() <= 1 && how != PatchApply::Commits {
        apply_one(repo, content, target)?;
        return Ok(Vec::new());
    }
    // Parse and guard every mail before anything is written.
    let mut diffs = Vec::with_capacity(parts.len());
    for part in &parts {
        let diff = parse(part)?;
        guard(repo, &diff)?;
        diffs.push(diff);
    }
    let mails = match how {
        PatchApply::Commits => Some(commit_mails(repo, &parts)?),
        _ => None,
    };
    let workdir = repo.workdir().ok_or(PatchError::NoWorkdir)?;
    let mut touched: Vec<String> = Vec::new();
    for diff in &diffs {
        for delta in diff.deltas() {
            for file in [delta.old_file(), delta.new_file()] {
                if let Some(path) = file.path().and_then(Path::to_str) {
                    if !touched.iter().any(|t| t == path) {
                        touched.push(path.to_string());
                    }
                }
            }
        }
    }
    let saved = Saved::take(workdir, &touched)?;
    let staged = match target {
        ApplyTarget::WorkTree => None,
        ApplyTarget::WorkTreeAndIndex => Some(SavedIndex::take(repo, &touched)?),
    };
    let head = match how {
        PatchApply::Commits => Some(SavedHead::take(repo)?),
        _ => None,
    };
    let mut commits = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        let result = match &mails {
            Some(mails) => {
                apply_mail(repo, part, &mails[at], &mut hooks).map(|id| commits.push(id))
            }
            None => apply_one(repo, part, target),
        };
        if let Err(error) = result {
            if let Some(head) = &head {
                head.restore(repo);
            }
            if let Some(staged) = &staged {
                staged.restore(repo);
            }
            saved.restore(workdir);
            return Err(error);
        }
    }
    if mails.is_some() {
        for _ in &commits {
            run_post_applypatch(repo, &mut hooks);
        }
    }
    Ok(commits)
}

/// One mail applied as a commit, with `git am`'s gate hooks around it (see
/// [`apply_patch_with`]): `applypatch-msg`, the mail into the working tree and the index,
/// `pre-applypatch`, the commit.
fn apply_mail(
    repo: &git2::Repository,
    part: &[u8],
    mail: &crate::patch_mail::Mail,
    options: &mut HookOptions<'_>,
) -> Result<String, PatchError> {
    let message = run_applypatch_msg(repo, mail, options)?;
    apply_one(repo, part, ApplyTarget::WorkTreeAndIndex)?;
    let reload_index =
        !options.no_verify && gate(repo, "pre-applypatch", &[], &mail.subject, options)?;
    commit_mail(repo, mail, &message, reload_index)
}

/// The environment `git am`'s hooks get, as the commit hooks do.
fn hook_env(index_path: &Path) -> [(&'static str, &OsStr); 2] {
    [
        ("GIT_INDEX_FILE", index_path.as_os_str()),
        ("GIT_EDITOR", OsStr::new(":")),
    ]
}

/// Runs gate hook `name` for the mail `subject`; `Ok(true)` when it ran (and succeeded). A
/// failing hook, or one that can't start, is `HookFailed`.
fn gate(
    repo: &git2::Repository,
    name: &str,
    args: &[&str],
    subject: &str,
    options: &mut HookOptions<'_>,
) -> Result<bool, PatchError> {
    let index_path = repo.path().join("index");
    let env = hook_env(&index_path);
    let invocation = HookInvocation {
        name,
        args,
        stdin: None,
        env: &env,
    };
    let failed = |output: String| PatchError::HookFailed {
        hook: name.to_string(),
        output,
        subject: subject.to_string(),
    };
    let outcome = match hooks::run_reported(repo, &invocation, options) {
        Ok(outcome) => outcome,
        Err(error @ hooks::HookError::Spawn { .. }) => {
            return Err(failed(hooks::spawn_failure_output(&error)))
        }
        Err(error) => return Err(error.into()),
    };
    if let Some(output) = hooks::failure_output(&outcome, options.timeout) {
        return Err(failed(output));
    }
    Ok(matches!(outcome, hooks::HookOutcome::Ran(_)))
}

/// `applypatch-msg <git dir>/COMMIT_EDITMSG` with `mail`'s message, when installed (and not
/// skipped by `no_verify`): the message, as the hook left the file.
fn run_applypatch_msg(
    repo: &git2::Repository,
    mail: &crate::patch_mail::Mail,
    options: &mut HookOptions<'_>,
) -> Result<String, PatchError> {
    let message = mail.message();
    if options.no_verify || !hooks::will_run(repo, "applypatch-msg")? {
        return Ok(message);
    }
    let path = repo.path().join("COMMIT_EDITMSG");
    std::fs::write(&path, &message)?;
    let path_arg = path.to_string_lossy().into_owned();
    gate(repo, "applypatch-msg", &[&path_arg], &mail.subject, options)?;
    Ok(String::from_utf8_lossy(&std::fs::read(&path)?).into_owned())
}

/// `post-applypatch`; its failure (and a cancel) is ignored, the reporter logs it.
fn run_post_applypatch(repo: &git2::Repository, options: &mut HookOptions<'_>) {
    let index_path = repo.path().join("index");
    let env = hook_env(&index_path);
    let _ = hooks::run_reported(
        repo,
        &HookInvocation {
            name: "post-applypatch",
            args: &[],
            stdin: None,
            env: &env,
        },
        options,
    );
}

/// What `content` holds, mail by mail, and whether it applies to the working tree (#658),
/// without changing anything: the same checks [`apply_patch`] runs before it writes.
pub fn preview_patch(repo: &git2::Repository, content: &[u8]) -> Result<PatchPreview, PatchError> {
    let parts = split_mails(content);
    let mut diffs = Vec::with_capacity(parts.len());
    for part in &parts {
        diffs.push(parse(part)?);
    }
    let mut preview_parts = Vec::with_capacity(parts.len());
    for (part, diff) in parts.iter().zip(&diffs) {
        let mail = crate::patch_mail::parse(part).map(|mail| PreviewMail {
            subject: mail.subject,
            body: mail.body,
            author_name: mail.author_name,
            author_email: mail.author_email,
            timestamp: mail.time.map(|(seconds, _)| seconds),
        });
        preview_parts.push(PreviewPart {
            mail,
            files: preview_files(diff)?,
        });
    }
    let mut problem = None;
    for diff in &diffs {
        if let Err(error) = guard(repo, diff) {
            problem = Some(error.to_string());
            break;
        }
    }
    if problem.is_none() {
        let first = parts.first().copied().unwrap_or(content);
        if let Err(error) = prepare(repo, first, ApplyTarget::WorkTree) {
            problem = Some(error.to_string());
        }
    }
    Ok(PatchPreview {
        parts: preview_parts,
        problem,
    })
}

fn preview_files(diff: &git2::Diff) -> Result<Vec<PreviewFile>, PatchError> {
    let mut files = Vec::new();
    for (at, delta) in diff.deltas().enumerate() {
        let path_of = |file: git2::DiffFile| {
            file.path()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let status = match delta.status() {
            git2::Delta::Added => PreviewStatus::Added,
            git2::Delta::Deleted => PreviewStatus::Deleted,
            git2::Delta::Renamed => PreviewStatus::Renamed,
            git2::Delta::Copied => PreviewStatus::Copied,
            _ => PreviewStatus::Modified,
        };
        // libgit2 gives a deletion's new side the old path.
        let path = path_of(delta.new_file());
        let old_path = match status {
            PreviewStatus::Renamed | PreviewStatus::Copied => Some(path_of(delta.old_file())),
            _ => None,
        };
        let binary = delta.flags().is_binary();
        // A binary file's patch has no lines: 0 and 0.
        let (additions, deletions) = match git2::Patch::from_diff(diff, at)? {
            Some(patch) => {
                let (_, additions, deletions) = patch.line_stats()?;
                (additions, deletions)
            }
            _ => (0, 0),
        };
        files.push(PreviewFile {
            path,
            old_path,
            status,
            additions,
            deletions,
            binary,
        });
    }
    Ok(files)
}

/// The mails of a patch applied as commits, once the repository can take them: no operation in
/// progress, no staged changes (or conflicts) and a name and email for the committer.
fn commit_mails(
    repo: &git2::Repository,
    parts: &[&[u8]],
) -> Result<Vec<crate::patch_mail::Mail>, PatchError> {
    let mails = parts
        .iter()
        .map(|part| crate::patch_mail::parse(part))
        .collect::<Option<Vec<_>>>()
        .ok_or(PatchError::NotMails)?;
    if let Some(mail) = mails.iter().find(|mail| mail.invalid_date.is_some()) {
        return Err(PatchError::InvalidDate {
            subject: mail.subject.clone(),
            date: mail.invalid_date.clone().unwrap_or_default(),
        });
    }
    if repo.state() != git2::RepositoryState::Clean {
        return Err(PatchError::OperationInProgress);
    }
    crate::identity::check(repo).map_err(|_| PatchError::MissingIdentity)?;
    let index = repo.index()?;
    if index.has_conflicts() {
        return Err(PatchError::OperationInProgress);
    }
    // No HEAD commit (an unborn branch): everything in the index is staged.
    let head_tree = repo.head().ok().map(|h| h.peel_to_tree()).transpose()?;
    let staged = repo.diff_tree_to_index(head_tree.as_ref(), Some(&index), None)?;
    if staged.deltas().len() > 0 {
        return Err(PatchError::StagedChanges);
    }
    Ok(mails)
}

/// Commits the index as `mail` on HEAD: the mail's author and date (now, when it has no `Date:`),
/// `message`, the current user as committer. `reload_index`: a hook ran and may have staged
/// files, so the index is read from disk first.
fn commit_mail(
    repo: &git2::Repository,
    mail: &crate::patch_mail::Mail,
    message: &str,
    reload_index: bool,
) -> Result<String, PatchError> {
    let mut index = repo.index()?;
    if reload_index {
        index.read(true)?;
    }
    let tree = repo.find_tree(crate::index_marks::committed_tree(repo, &mut index)?)?;
    let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let author = match mail.time {
        Some((seconds, offset)) => git2::Signature::new(
            &mail.author_name,
            &mail.author_email,
            &git2::Time::new(seconds, offset),
        )?,
        None => git2::Signature::now(&mail.author_name, &mail.author_email)?,
    };
    let committer = crate::identity::committer(repo)?;
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    let oid = crate::signing::create_commit(
        repo,
        Some(crate::signing::HeadUpdate {
            expected: parent.as_ref().map(git2::Commit::id),
            reflog_operation: "am",
        }),
        &author,
        &committer,
        message,
        &tree,
        &parents,
    )?;
    Ok(oid.to_string())
}

/// The index entries of the paths a patch series touches, to put back when a later patch of
/// the series doesn't apply.
struct SavedIndex(Vec<(String, Option<git2::IndexEntry>)>);

impl SavedIndex {
    fn take(repo: &git2::Repository, paths: &[String]) -> Result<Self, PatchError> {
        let index = repo.index()?;
        Ok(SavedIndex(
            paths
                .iter()
                .map(|path| (path.clone(), index.get_path(Path::new(path), 0)))
                .collect(),
        ))
    }

    /// Best effort, like [`Saved::restore`].
    fn restore(&self, repo: &git2::Repository) {
        let Ok(mut index) = repo.index() else {
            return;
        };
        if index.read(true).is_err() {
            return;
        }
        for (path, entry) in &self.0 {
            let _ = match entry {
                Some(entry) => index.add(entry),
                None => index.remove_path(Path::new(path)),
            };
        }
        let _ = index.write();
    }
}

/// Where HEAD pointed before a patch was applied as commits.
struct SavedHead {
    /// The ref HEAD moves: its branch, or `HEAD` itself when detached.
    name: String,
    /// `None`: the branch was unborn.
    id: Option<git2::Oid>,
}

impl SavedHead {
    fn take(repo: &git2::Repository) -> Result<Self, PatchError> {
        let head = repo.find_reference("HEAD")?;
        let name = match head.symbolic_target() {
            Ok(Some(branch)) => branch.to_string(),
            _ => "HEAD".to_string(),
        };
        let id = repo.refname_to_id(&name).ok();
        Ok(SavedHead { name, id })
    }

    /// Best effort: moves the ref back, or removes a branch the series gave its first commit.
    fn restore(&self, repo: &git2::Repository) {
        match self.id {
            Some(id) => {
                let _ = repo.reference(&self.name, id, true, "am: put back");
            }
            None => {
                if let Ok(mut reference) = repo.find_reference(&self.name) {
                    let _ = reference.delete();
                }
            }
        }
    }
}

/// The forward (or, `reverse`, the backward) diff of `path` in `commit_id`, only `path`'s own
/// deltas (and `old_path`'s), as patch text.
fn commit_file_diff_bytes(
    repo: &git2::Repository,
    commit_id: &str,
    path: &str,
    old_path: Option<&str>,
    reverse: bool,
) -> Result<Vec<u8>, PatchError> {
    let (old_tree, new_tree) = crate::diff::commit_and_parent_trees(repo, commit_id)?;
    let mut opts = crate::diff::literal_path_options(path, old_path, &DiffOptions::default());
    opts.show_binary(true);
    let (from, to) = if reverse {
        (Some(&new_tree), old_tree.as_ref())
    } else {
        (old_tree.as_ref(), Some(&new_tree))
    };
    let mut diff = repo.diff_tree_to_tree(from, to, Some(&mut opts))?;
    if old_path.is_some() {
        crate::diff::detect_renames(&mut diff)?;
    }
    let wanted: Vec<&str> = std::iter::once(path).chain(old_path).collect();
    let mut out = Vec::new();
    for (index, delta) in diff.deltas().enumerate() {
        if !crate::diff::delta_is_one_of(&delta, &wanted) {
            continue;
        }
        if let Some(mut patch) = git2::Patch::from_diff(&diff, index)? {
            out.extend_from_slice(&patch.to_buf()?);
        }
    }
    Ok(out)
}

/// A one-hunk patch of the commit view's hunk at `(old_start, new_start)`, forward or reversed,
/// trimmed to `APPLY_CONTEXT_LINES` of context on each side.
fn commit_hunk_patch(
    repo: &git2::Repository,
    commit_id: &str,
    path: &str,
    old_path: Option<&str>,
    hunk: CommitHunk,
    reverse: bool,
) -> Result<Vec<u8>, PatchError> {
    let (old_tree, new_tree) = crate::diff::commit_and_parent_trees(repo, commit_id)?;
    // The same options as the commit view's diff (`diff::commit_diff`/`commit_rename_diff`),
    // whitespace significant, so the hunk identity matches.
    let mut opts = crate::diff::literal_path_options(path, old_path, &hunk.options.diff_options());
    let mut diff = repo.diff_tree_to_tree(old_tree.as_ref(), Some(&new_tree), Some(&mut opts))?;
    if old_path.is_some() {
        crate::diff::detect_renames(&mut diff)?;
    }
    let found = crate::stage::find_hunk(&diff, path, hunk.old_start, hunk.new_start)
        .map_err(|_| PatchError::HunkNotFound)?;
    let (lines, old_start, new_start) = trim_context(&found.lines, hunk.old_start, hunk.new_start);
    let selected: Vec<u32> = (0..lines.len() as u32)
        .filter(|&i| matches!(lines[i as usize].origin, '+' | '-'))
        .collect();
    let file = FileRef {
        path,
        old_absent: found.old_absent,
        new_absent: found.new_absent,
        old_mode: found.old_mode,
        new_mode: found.new_mode,
        // Reverting an added file's only hunk removes the file, as reverting the commit would.
        allow_delete: true,
    };
    let direction = if reverse {
        Direction::Reverse
    } else {
        Direction::Forward
    };
    line_patch::build(
        &file,
        &HunkRef {
            old_start,
            new_start,
        },
        &lines,
        &selected,
        direction,
    )
    .map_err(|_| PatchError::DoesNotApply("the hunk can't be written as a patch".to_string()))
}

/// `lines` without the context beyond `APPLY_CONTEXT_LINES` before the first and after the last
/// change, and the hunk's starts moved past the lines dropped in front.
fn trim_context(lines: &[PatchLine], old_start: u32, new_start: u32) -> (Vec<PatchLine>, u32, u32) {
    let is_change = |l: &PatchLine| matches!(l.origin, '+' | '-');
    let Some(first) = lines.iter().position(is_change) else {
        return (lines.to_vec(), old_start, new_start);
    };
    let last = lines.iter().rposition(is_change).unwrap_or(first);
    let start = first.saturating_sub(APPLY_CONTEXT_LINES);
    let mut end = last + 1;
    let mut context = 0;
    while end < lines.len() {
        match lines[end].origin {
            // An end-of-file marker belongs to the line before it.
            '=' | '>' | '<' => end += 1,
            ' ' if context < APPLY_CONTEXT_LINES => {
                context += 1;
                end += 1;
            }
            _ => break,
        }
    }
    let dropped = start as u32;
    (
        lines[start..end].to_vec(),
        old_start + dropped,
        new_start + dropped,
    )
}

/// `message`'s first paragraph (joined into one line, as `git format-patch` does) and the rest.
fn split_message(message: &str) -> (String, String) {
    let trimmed = message.trim_start_matches('\n');
    let (head, rest) = match trimmed.find("\n\n") {
        Some(at) => (&trimmed[..at], &trimmed[at + 2..]),
        None => (trimmed, ""),
    };
    let summary = head.lines().map(str::trim).collect::<Vec<_>>().join(" ");
    (summary, rest.trim_matches('\n').to_string())
}

/// The mails of a `git format-patch` mailbox (each starting at its `From <id> Mon Sep 17
/// 00:00:00 2001` line), or the whole content as one part.
fn split_mails(content: &[u8]) -> Vec<&[u8]> {
    let is_mail_start = |line: &[u8]| {
        line.starts_with(b"From ")
            && line.len() >= 5 + 40
            && line[5..45].iter().all(u8::is_ascii_hexdigit)
            && line[45..].starts_with(b" Mon Sep 17 00:00:00 2001")
    };
    let mut starts = Vec::new();
    let mut offset = 0;
    for line in content.split_inclusive(|&b| b == b'\n') {
        if is_mail_start(line) {
            starts.push(offset);
        }
        offset += line.len();
    }
    if starts.len() <= 1 {
        return vec![content];
    }
    let mut parts = Vec::with_capacity(starts.len());
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(content.len());
        parts.push(&content[start..end]);
    }
    parts
}

/// Every path the patch file `content` names (old and new, each mail's), sorted; `None` when it
/// can't be parsed. What applying it can change (#1104).
pub fn touched_paths(content: &[u8]) -> Option<Vec<String>> {
    let mut paths = std::collections::BTreeSet::new();
    for part in split_mails(content) {
        let diff = parse(part).ok()?;
        for delta in diff.deltas() {
            for file in [delta.old_file(), delta.new_file()] {
                if let Some(path) = file.path() {
                    paths.insert(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    Some(paths.into_iter().collect())
}

fn parse(content: &[u8]) -> Result<git2::Diff<'static>, PatchError> {
    let diff = git2::Diff::from_buffer(content)
        .map_err(|e| PatchError::Unreadable(e.message().to_string()))?;
    if diff.deltas().len() == 0 {
        return Err(PatchError::EmptyPatch);
    }
    Ok(diff)
}

/// Guards, moves the hunks to where they apply now, checks, then applies one patch.
fn apply_one(
    repo: &git2::Repository,
    content: &[u8],
    target: ApplyTarget,
) -> Result<(), PatchError> {
    let prepared = prepare(repo, content, target)?;
    write(repo, &prepared, target)
}

/// A patch that passed every check, with its hunks moved to where they apply now.
struct Prepared {
    diff: git2::Diff<'static>,
    links: Vec<LinkChange>,
}

/// Everything [`apply_one`] checks before it writes; writes nothing. The preview (#658) runs it
/// too, so it reports what applying would.
fn prepare(
    repo: &git2::Repository,
    content: &[u8],
    target: ApplyTarget,
) -> Result<Prepared, PatchError> {
    let diff = parse(content)?;
    guard(repo, &diff)?;
    let relocated = rewrite_headers(content, &relocate(repo, &diff)?);
    let diff = git2::Diff::from_buffer(&relocated)
        .map_err(|e| PatchError::Unreadable(e.message().to_string()))?;
    // libgit2's check reads only the files a patch changes: one it creates over an untracked
    // file would pass it and then stop the checkout (#448: nothing is written either way, but
    // the reason is clearer here).
    let workdir = repo.workdir().ok_or(PatchError::NoWorkdir)?;
    for delta in diff.deltas() {
        let creates = match delta.status() {
            git2::Delta::Added | git2::Delta::Copied => true,
            git2::Delta::Renamed => delta.old_file().path() != delta.new_file().path(),
            _ => false,
        };
        if let (true, Some(path)) = (creates, delta.new_file().path()) {
            if workdir.join(path).symlink_metadata().is_ok() {
                return Err(PatchError::DoesNotApply(format!(
                    "{} already exists in the working tree",
                    path.display()
                )));
            }
        }
    }
    if target == ApplyTarget::WorkTreeAndIndex {
        refuse_unstaged(repo, &diff)?;
    }
    // libgit2 reads a link in the working tree through it (#563): the links are this code's,
    // the rest libgit2's. Both are checked before either writes.
    let links = check_links(repo, workdir, &diff, target)?;
    let location = target.location();
    // The options are set up where they stay: git2 keeps a pointer to them for the callback.
    let mut check = git2::ApplyOptions::new();
    skip_links(&mut check);
    check.check(true);
    repo.apply(&diff, location, Some(&mut check))
        .map_err(does_not_apply)?;
    Ok(Prepared { diff, links })
}

/// Applying with the index (#536): libgit2 would refuse a file whose working tree differs from
/// the index with a bare "does not match index"; this names the file and what to do. An
/// addition is left to the existing-file check above.
fn refuse_unstaged(repo: &git2::Repository, diff: &git2::Diff) -> Result<(), PatchError> {
    // (`status_file` detects no renames; a link in place of a file is refused by `guard` first.)
    let unstaged =
        git2::Status::WT_MODIFIED | git2::Status::WT_DELETED | git2::Status::WT_TYPECHANGE;
    for delta in diff.deltas() {
        // A link's own check (`check_links`) compares it with the index.
        if delta.status() == git2::Delta::Added || is_link(&delta) {
            continue;
        }
        let Some(path) = delta.old_file().path() else {
            continue;
        };
        if let Ok(status) = repo.status_file(path) {
            if status.intersects(unstaged) {
                return Err(PatchError::UnstagedChanges(path.display().to_string()));
            }
        }
    }
    Ok(())
}

/// Writes a [`prepare`]d patch.
fn write(
    repo: &git2::Repository,
    prepared: &Prepared,
    target: ApplyTarget,
) -> Result<(), PatchError> {
    let Prepared { diff, links } = prepared;
    let workdir = repo.workdir().ok_or(PatchError::NoWorkdir)?;
    let location = target.location();
    let mut before = git2::ApplyOptions::new();
    skip_links(&mut before);
    crate::hardlink::before_apply(repo, diff, location, &mut before);
    let mut apply = git2::ApplyOptions::new();
    skip_links(&mut apply);
    repo.apply(diff, location, Some(&mut apply))
        .map_err(does_not_apply)?;
    write_links(repo, workdir, links, target)
}

/// Whether `delta` changes, adds or removes a symbolic link.
pub(crate) fn is_link(delta: &git2::DiffDelta) -> bool {
    delta.old_file().mode() == git2::FileMode::Link
        || delta.new_file().mode() == git2::FileMode::Link
}

/// Has libgit2 leave the links to [`write_links`]. `options` must not move afterwards.
pub(crate) fn skip_links(options: &mut git2::ApplyOptions<'_>) {
    options.delta_callback(|delta| !delta.is_some_and(|d| is_link(&d)));
}

/// A symbolic link a patch changes, as `git apply` writes it.
pub(crate) struct LinkChange {
    /// The link removed (or replaced).
    remove: Option<String>,
    /// The link written, and its target.
    write: Option<(String, Vec<u8>)>,
}

/// The link changes of `diff`, once each link it changes or removes is there and points where
/// the patch says it did, and (`WorkTreeAndIndex`) the index holds the same.
pub(crate) fn check_links(
    repo: &git2::Repository,
    workdir: &Path,
    diff: &git2::Diff,
    target: ApplyTarget,
) -> Result<Vec<LinkChange>, PatchError> {
    let index = match target {
        ApplyTarget::WorkTree => None,
        ApplyTarget::WorkTreeAndIndex => Some(repo.index()?),
    };
    let mut changes = Vec::new();
    for at in 0..diff.deltas().len() {
        let Some(patch) = git2::Patch::from_diff(diff, at)? else {
            continue;
        };
        let delta = patch.delta();
        if !is_link(&delta) {
            continue;
        }
        let path_of = |file: git2::DiffFile| {
            file.path()
                .and_then(Path::to_str)
                .map(str::to_string)
                .ok_or_else(|| PatchError::Unreadable("a path that isn't UTF-8".to_string()))
        };
        let old_path = path_of(delta.old_file())?;
        let new_path = path_of(delta.new_file())?;
        let status = delta.status();
        let had = !matches!(status, git2::Delta::Added);
        let keeps = !matches!(status, git2::Delta::Deleted);
        let old_link = delta.old_file().mode() == git2::FileMode::Link;
        let new_link = delta.new_file().mode() == git2::FileMode::Link;
        if (had && !old_link) || (keeps && !new_link) {
            return Err(PatchError::DoesNotApply(format!(
                "{new_path} changes between a symbolic link and a file"
            )));
        }
        let (old_target, new_target) = link_targets(&patch)?;
        let mut current = None;
        if had {
            let now = read_link(&workdir.join(&old_path)).ok_or_else(|| {
                PatchError::DoesNotApply(format!(
                    "{old_path} is not a symbolic link in the working tree"
                ))
            })?;
            if old_target.as_ref().is_some_and(|old| *old != now) {
                return Err(PatchError::DoesNotApply(format!(
                    "{old_path} points elsewhere in the working tree"
                )));
            }
            if let Some(index) = &index {
                let staged = index
                    .get_path(Path::new(&old_path), 0)
                    .filter(|entry| entry.mode == 0o120000)
                    .and_then(|entry| repo.find_blob(entry.id).ok())
                    .is_some_and(|blob| blob.content() == now.as_slice());
                if !staged {
                    return Err(PatchError::DoesNotApply(format!(
                        "{old_path} differs between the index and the working tree"
                    )));
                }
            }
            current = Some(now);
        }
        let creates = keeps && (!had || old_path != new_path);
        if let (Some(index), true) = (&index, creates) {
            if index.get_path(Path::new(&new_path), 0).is_some() {
                return Err(PatchError::DoesNotApply(format!(
                    "{new_path} already exists in the index"
                )));
            }
        }
        let write = match (keeps, new_target.or(current)) {
            (false, _) => None,
            (true, Some(target)) if points_into_git_dir(repo, workdir, &new_path, &target) => {
                return Err(PatchError::LinkIntoGitDir {
                    path: new_path,
                    target: String::from_utf8_lossy(&target).into_owned(),
                })
            }
            (true, Some(target)) => Some((new_path.clone(), target)),
            (true, None) => {
                return Err(PatchError::DoesNotApply(format!(
                    "the patch gives {new_path} no target"
                )))
            }
        };
        let remove = match status {
            git2::Delta::Added | git2::Delta::Copied => None,
            _ => Some(old_path),
        };
        changes.push(LinkChange { remove, write });
    }
    Ok(changes)
}

/// The old and new target a link's patch names (`None` for a side without hunks, such as a
/// rename that keeps the target).
type Targets = (Option<Vec<u8>>, Option<Vec<u8>>);

fn link_targets(patch: &git2::Patch) -> Result<Targets, PatchError> {
    if patch.num_hunks() == 0 {
        return Ok((None, None));
    }
    let mut old = Vec::new();
    let mut new = Vec::new();
    for hunk in 0..patch.num_hunks() {
        let lines = hunk_lines(patch, hunk)?;
        old.extend(lines.old.concat());
        new.extend(lines.new.concat());
    }
    Ok((Some(old), Some(new)))
}

/// Removes and writes the links of `changes` (all removals first: a rename's new name may be
/// another's old one), and stages them for `WorkTreeAndIndex`.
pub(crate) fn write_links(
    repo: &git2::Repository,
    workdir: &Path,
    changes: &[LinkChange],
    target: ApplyTarget,
) -> Result<(), PatchError> {
    if changes.is_empty() {
        return Ok(());
    }
    let mut index = match target {
        ApplyTarget::WorkTree => None,
        ApplyTarget::WorkTreeAndIndex => Some(repo.index()?),
    };
    for path in changes.iter().filter_map(|c| c.remove.as_deref()) {
        std::fs::remove_file(workdir.join(path))?;
        if let Some(index) = &mut index {
            index.remove_path(Path::new(path))?;
        }
    }
    for (path, link_target) in changes.iter().filter_map(|c| c.write.as_ref()) {
        let full = workdir.join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        make_link(&target_path(link_target), &full)?;
        if let Some(index) = &mut index {
            index.add_frombuffer(&link_entry(path, link_target), link_target)?;
        }
    }
    if let Some(index) = &mut index {
        index.write()?;
    }
    Ok(())
}

/// An index entry for the link `path` to `target` (the stat data left empty, so the next status
/// reads the link again).
fn link_entry(path: &str, target: &[u8]) -> git2::IndexEntry {
    git2::IndexEntry {
        ctime: git2::IndexTime::new(0, 0),
        mtime: git2::IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode: 0o120000,
        uid: 0,
        gid: 0,
        file_size: target.len() as u32,
        id: git2::Oid::ZERO_SHA1,
        flags: 0,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}

/// A refusal of the patch itself is "doesn't apply"; anything else (I/O, a locked index) is
/// reported as it is.
fn does_not_apply(e: git2::Error) -> PatchError {
    if e.code() == git2::ErrorCode::ApplyFail
        || e.class() == git2::ErrorClass::Patch
        || e.code() == git2::ErrorCode::Exists
        || e.code() == git2::ErrorCode::NotFound
        || (e.class() == git2::ErrorClass::Checkout && e.code() == git2::ErrorCode::Conflict)
    {
        PatchError::DoesNotApply(e.message().to_string())
    } else {
        PatchError::Git(e)
    }
}

/// Refuses a patch that names a path outside the repository or in `.git`, would write through
/// a symbolic link or over a file standing where a folder should be, or creates a name that
/// differs only in case from a tracked one where case folds.
fn guard(repo: &git2::Repository, diff: &git2::Diff) -> Result<(), PatchError> {
    let workdir = repo.workdir().ok_or(PatchError::NoWorkdir)?;
    crate::external_filter::refuse_diff::<PatchError>(repo, diff)?;
    let folds = worktree_guard::try_folds_case(repo)?;
    let index = if folds { Some(repo.index()?) } else { None };
    // The links this patch writes. The checks below look at the working tree as it is before the
    // patch, so a path below one of these would be written through the new link: `git apply`
    // refuses that as "beyond a symbolic link", and so does this.
    let new_links: Vec<Vec<Vec<u8>>> = diff
        .deltas()
        .filter(|d| {
            d.status() != git2::Delta::Deleted && d.new_file().mode() == git2::FileMode::Link
        })
        .filter_map(|d| d.new_file().path_bytes().map(|p| name_parts(p, folds)))
        .collect();
    for delta in diff.deltas() {
        for file in [delta.old_file(), delta.new_file()] {
            let Some(bytes) = file.path_bytes() else {
                continue;
            };
            let path = std::str::from_utf8(bytes).map_err(|_| {
                PatchError::InvalidPath(String::from_utf8_lossy(bytes).into_owned())
            })?;
            let parts = name_parts(bytes, folds);
            if new_links
                .iter()
                .any(|link| link.len() < parts.len() && parts.starts_with(link))
            {
                return Err(PatchError::BeyondSymlink(path.to_string()));
            }
            let rel = Path::new(path);
            // Every spelling a file system may take for `.git` (`git~1`, `.git.`, `.Git `,
            // HFS+ ignorables), split at `\` too: libgit2 validates only the files it writes,
            // and the links are written here.
            if path.is_empty()
                || rel.is_absolute()
                || path.split(['/', '\\']).any(is_git_dir_name)
                || rel.components().any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err(PatchError::InvalidPath(path.to_string()));
            }
            // A link named like git's own control files is refused, as `git apply` does.
            if u32::from(file.mode()) == 0o120000
                && path
                    .rsplit(['/', '\\'])
                    .next()
                    .is_some_and(is_git_control_file_name)
            {
                return Err(PatchError::InvalidPath(path.to_string()));
            }
            if worktree_guard::has_symlinked_ancestor(workdir, path) {
                return Err(PatchError::BeyondSymlink(path.to_string()));
            }
            crate::stage::ensure_no_symlinked_parent(workdir, rel)
                .map_err(|_| PatchError::BeyondSymlink(path.to_string()))?;
            if let Some(parent) = worktree_guard::file_in_place_of_folder(workdir, path)? {
                return Err(PatchError::FolderIsNowAFile {
                    path: path.to_string(),
                    parent,
                });
            }
            // A link the patch treats as a file would be read through.
            let mode = u32::from(file.mode());
            if mode != 0 && mode != 0o120000 {
                if let Ok(meta) = workdir.join(rel).symlink_metadata() {
                    if meta.file_type().is_symlink() {
                        return Err(PatchError::LinkInPlace(path.to_string()));
                    }
                }
            }
        }
        if let (Some(index), git2::Delta::Added | git2::Delta::Renamed | git2::Delta::Copied) =
            (&index, delta.status())
        {
            if let Some(new) = delta.new_file().path_bytes() {
                let folded = worktree_guard::fold_name(new);
                if let Some(existing) = index.iter().find(|entry| {
                    entry.path != new && worktree_guard::fold_name(&entry.path) == folded
                }) {
                    return Err(PatchError::CasePair {
                        path: String::from_utf8_lossy(new).into_owned(),
                        existing: String::from_utf8_lossy(&existing.path).into_owned(),
                    });
                }
            }
        }
    }
    Ok(())
}

/// `path`'s names, split at `/` and `\` (Windows reads both as separators), folded as this file
/// system compares names when `folds`.
fn name_parts(path: &[u8], folds: bool) -> Vec<Vec<u8>> {
    path.split(|&b| b == b'/' || b == b'\\')
        .filter(|name| !name.is_empty())
        .map(|name| {
            if folds {
                worktree_guard::fold_name(name)
            } else {
                name.to_vec()
            }
        })
        .collect()
}

/// `name` as a file system may store it, with what git's `is_ntfs_dotgit` and `is_hfs_dotgit`
/// strip: HFS+'s ignorable code points, and NTFS's trailing dots and spaces and an alternate
/// data stream (`.git::$INDEX_ALLOCATION`).
fn file_system_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|&c| !worktree_guard::hfs_ignorable(c))
        .collect();
    let name = name.split(':').next().unwrap_or_default();
    name.trim_end_matches(['.', ' ']).to_string()
}

/// Whether `name` opens the git folder on some file system: `.git` in any case, its NTFS short
/// name `git~1`, or either with what NTFS and HFS+ ignore (see [`file_system_name`]).
fn is_git_dir_name(name: &str) -> bool {
    let name = file_system_name(name);
    name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case("git~1")
}

/// Whether `name` is one of the files git reads from the working tree for its own settings,
/// which `git apply` won't write as a symbolic link.
fn is_git_control_file_name(name: &str) -> bool {
    let name = file_system_name(name);
    [".gitmodules", ".gitattributes", ".gitignore", ".mailmap"]
        .iter()
        .any(|control| name.eq_ignore_ascii_case(control))
}

/// Whether a link at `link_path` (relative to `workdir`) to `target` would point into the
/// repository's git folder (or the common one of a linked worktree), read lexically: the
/// target names it, or climbs out of the work tree and back in through it.
fn points_into_git_dir(
    repo: &git2::Repository,
    workdir: &Path,
    link_path: &str,
    target: &[u8],
) -> bool {
    let text = String::from_utf8_lossy(target);
    let target = Path::new(text.as_ref());
    let full = if target.has_root() || target.is_absolute() {
        lexical(target)
    } else {
        let parent = Path::new(link_path).parent().unwrap_or(Path::new(""));
        lexical(&workdir.join(parent).join(text.replace('\\', "/")))
    };
    let workdir = lexical(workdir);
    if let Ok(rel) = full.strip_prefix(&workdir) {
        if rel
            .components()
            .next()
            .and_then(|c| c.as_os_str().to_str())
            .is_some_and(is_git_dir_name)
        {
            return true;
        }
    }
    [repo.path(), repo.commondir()]
        .into_iter()
        .any(|git_dir| full.starts_with(lexical(git_dir)))
}

/// `path` with `.` dropped and each `..` taking off the name before it, without reading the
/// file system.
fn lexical(path: &Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// One hunk's lines as libgit2 matches them: the content of each line (a line followed by an
/// end-of-file marker loses its newline).
struct HunkLines {
    old: Vec<Vec<u8>>,
    new: Vec<Vec<u8>>,
}

fn hunk_lines(patch: &git2::Patch, hunk: usize) -> Result<HunkLines, git2::Error> {
    let count = patch.num_lines_in_hunk(hunk)?;
    let mut old: Vec<Vec<u8>> = Vec::new();
    let mut new: Vec<Vec<u8>> = Vec::new();
    // Which side(s) the previous line went to, for an end-of-file marker.
    let mut last: (bool, bool) = (false, false);
    for i in 0..count {
        let line = patch.line_in_hunk(hunk, i)?;
        let content = line.content().to_vec();
        match line.origin() {
            ' ' => {
                old.push(content.clone());
                new.push(content);
                last = (true, true);
            }
            '-' => {
                old.push(content);
                last = (true, false);
            }
            '+' => {
                new.push(content);
                last = (false, true);
            }
            '=' | '<' | '>' => {
                if last.0 {
                    if let Some(l) = old.last_mut() {
                        if l.ends_with(b"\n") {
                            l.pop();
                        }
                    }
                }
                if last.1 {
                    if let Some(l) = new.last_mut() {
                        if l.ends_with(b"\n") {
                            l.pop();
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(HunkLines { old, new })
}

/// Lines compared as libgit2 compares the filtered working tree file: a CRLF line ending counts
/// as LF.
fn same_line(a: &[u8], b: &[u8]) -> bool {
    fn strip(l: &[u8]) -> &[u8] {
        if l.ends_with(b"\r\n") {
            &l[..l.len() - 2]
        } else if l.ends_with(b"\n") {
            &l[..l.len() - 1]
        } else {
            l
        }
    }
    let ends = |l: &[u8]| l.ends_with(b"\n");
    ends(a) == ends(b) && strip(a) == strip(b)
}

/// The position nearest to `expected` where `needle` is in `image`.
fn nearest_match(image: &[Vec<u8>], needle: &[Vec<u8>], expected: usize) -> Option<usize> {
    if needle.len() > image.len() {
        return None;
    }
    let last = image.len() - needle.len();
    let matches_at = |pos: usize| {
        image[pos..pos + needle.len()]
            .iter()
            .zip(needle)
            .all(|(a, b)| same_line(a, b))
    };
    let expected = expected.min(last);
    for distance in 0..=last {
        let below = expected + distance;
        if below <= last && matches_at(below) {
            return Some(below);
        }
        if distance > 0 && distance <= expected && matches_at(expected - distance) {
            return Some(expected - distance);
        }
        if below > last && distance > expected {
            break;
        }
    }
    None
}

fn split_lines(content: &[u8]) -> Vec<Vec<u8>> {
    content
        .split_inclusive(|&b| b == b'\n')
        .map(<[u8]>::to_vec)
        .collect()
}

/// For each text hunk of `diff`, in order, where its old lines are in the working tree file now
/// (see the module docs): the header's new `(old_start, new_start)`, or `None` to keep it (a hunk
/// that matches nowhere; the check then refuses it). Binary and whole-file (added, deleted)
/// changes have no hunks to move.
fn relocate(
    repo: &git2::Repository,
    diff: &git2::Diff,
) -> Result<Vec<Option<(u32, u32)>>, PatchError> {
    let workdir = repo.workdir().ok_or(PatchError::NoWorkdir)?;
    let mut headers = Vec::new();
    for index in 0..diff.deltas().len() {
        let Some(patch) = git2::Patch::from_diff(diff, index)? else {
            continue;
        };
        let hunks = patch.num_hunks();
        let delta = patch.delta();
        let movable = !delta.flags().is_binary()
            && !is_link(&delta)
            && matches!(
                delta.status(),
                git2::Delta::Modified | git2::Delta::Renamed | git2::Delta::Copied
            );
        let current = if movable && hunks > 0 {
            delta
                .old_file()
                .path()
                .and_then(|rel| std::fs::read(workdir.join(rel)).ok())
        } else {
            None
        };
        let Some(current) = current else {
            headers.extend(std::iter::repeat_n(None, hunks));
            continue;
        };
        let mut image = split_lines(&current);
        // How far the earlier hunks were moved from where their headers said, and how many
        // lines they added.
        let mut drift: isize = 0;
        let mut growth: isize = 0;
        let mut lost = false;
        for h in 0..hunks {
            if lost {
                headers.push(None);
                continue;
            }
            let (hunk, _) = patch.hunk(h)?;
            let lines = hunk_lines(&patch, h)?;
            let said = hunk.new_start().saturating_sub(1) as isize;
            let expected = (said + drift).max(0) as usize;
            let found = if lines.old.is_empty() {
                Some(expected.min(image.len()))
            } else {
                nearest_match(&image, &lines.old, expected)
            };
            let Some(pos) = found else {
                headers.push(None);
                lost = true;
                continue;
            };
            drift = pos as isize - said;
            let old_start = (pos as isize - growth + 1).max(1) as u32;
            headers.push(Some((old_start, pos as u32 + 1)));
            growth += lines.new.len() as isize - lines.old.len() as isize;
            let end = pos + lines.old.len();
            image.splice(pos..end, lines.new);
        }
    }
    Ok(headers)
}

/// `@@ -a[,b] +c[,d] @@`'s old and new line counts.
fn header_counts(line: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(line).ok()?;
    let (ranges, _) = text.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let count = |range: &str| match range.split_once(',') {
        Some((_, c)) => c.parse().ok(),
        None => Some(1),
    };
    Some((count(old)?, count(new)?))
}

/// The patch `text` with its `n`th hunk header's starts replaced by `headers[n]`. A hunk header
/// is an `@@ -` line inside a file's patch (after `diff --git` or `---`/`+++`, before anything
/// that isn't part of it), never one in a hunk's body or a mail's text, which is the order
/// libgit2's parser reads hunks in.
fn rewrite_headers(text: &[u8], headers: &[Option<(u32, u32)>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut n = 0;
    let mut in_file = false;
    let mut hunk_seen = false;
    // Old and new lines left in the current hunk's body.
    let mut body = (0u32, 0u32);
    for line in text.split_inclusive(|&b| b == b'\n') {
        if body != (0, 0) {
            match line.first() {
                Some(b' ') | Some(b'\n') | Some(b'\r') => {
                    body = (body.0.saturating_sub(1), body.1.saturating_sub(1));
                }
                Some(b'-') => body.0 = body.0.saturating_sub(1),
                Some(b'+') => body.1 = body.1.saturating_sub(1),
                Some(b'\\') => {}
                _ => {
                    body = (0, 0);
                    in_file = false;
                }
            }
            if in_file {
                out.extend_from_slice(line);
                continue;
            }
        }
        if line.starts_with(b"diff --git ") {
            in_file = true;
            hunk_seen = false;
        } else if line.starts_with(b"--- ") || line.starts_with(b"+++ ") {
            if !hunk_seen {
                in_file = true;
            }
        } else if in_file && line.starts_with(b"@@ -") {
            hunk_seen = true;
            body = header_counts(line).unwrap_or((0, 0));
            let rewritten = headers
                .get(n)
                .copied()
                .flatten()
                .and_then(|(old_start, new_start)| rewrite_header(line, old_start, new_start));
            n += 1;
            out.extend_from_slice(rewritten.as_deref().unwrap_or(line));
            continue;
        } else if hunk_seen && !line.starts_with(b"\\") {
            // Past the file's last hunk: a mail's trailer or the next mail's text.
            in_file = false;
            hunk_seen = false;
        }
        out.extend_from_slice(line);
    }
    out
}

/// `@@ -a,b +c,d @@rest` with `a` and `c` replaced.
fn rewrite_header(line: &[u8], old_start: u32, new_start: u32) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(line).ok()?;
    let rest = text.strip_prefix("@@ -")?;
    let (ranges, tail) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let count = |range: &str| range.split_once(',').map(|(_, c)| c.to_string());
    let old_count = count(old);
    let new_count = count(new);
    let side = |start: u32, count: Option<String>| match count {
        Some(c) => format!("{start},{c}"),
        None => start.to_string(),
    };
    Some(
        format!(
            "@@ -{} +{} @@{tail}",
            side(old_start, old_count),
            side(new_start, new_count)
        )
        .into_bytes(),
    )
}

/// The working tree files a patch series touches, as they were before it, to put back when a
/// later patch of the series doesn't apply.
struct Saved(Vec<(String, Before)>);

enum Before {
    File {
        bytes: Vec<u8>,
        executable: bool,
    },
    Link(std::path::PathBuf),
    /// Not there; `folders` of its folders (from the top) were, so the others are the series'
    /// own (#539).
    Missing {
        folders: usize,
    },
}

impl Saved {
    fn take(workdir: &Path, paths: &[String]) -> Result<Self, PatchError> {
        let mut saved = Vec::with_capacity(paths.len());
        for path in paths {
            let full = workdir.join(path);
            let file = match full.symlink_metadata() {
                Ok(meta) if meta.file_type().is_symlink() => {
                    Before::Link(std::fs::read_link(&full)?)
                }
                Ok(meta) if meta.is_file() => Before::File {
                    bytes: std::fs::read(&full)?,
                    executable: is_executable(&meta),
                },
                // A folder is never written by a patch to a file of that name: the check refuses.
                Ok(_) => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) =>
                {
                    Before::Missing {
                        folders: folders_there(workdir, path),
                    }
                }
                Err(e) => return Err(e.into()),
            };
            saved.push((path.clone(), file));
        }
        Ok(Saved(saved))
    }

    /// Best effort: a file that was missing is removed, with the folders the series made for
    /// it that are empty now (from the deepest up; never one that was there before, #539). In
    /// any order: the last file to go from a folder takes the folder with it. Then each
    /// other file is removed and written anew (never through a link or a hard link's other
    /// names).
    fn restore(&self, workdir: &Path) {
        // The removals first: a folder the series made may stand where a file comes back.
        let missing = self.0.iter().filter_map(|(path, before)| match before {
            Before::Missing { folders } => Some((path.as_str(), *folders)),
            _ => None,
        });
        for (path, folders) in missing {
            if worktree_guard::has_symlinked_ancestor(workdir, path) {
                continue;
            }
            let _ =
                worktree_guard::remove_and_prune_beneath_keeping(workdir, Path::new(path), folders);
        }
        for (path, before) in &self.0 {
            if matches!(before, Before::Missing { .. }) {
                continue;
            }
            if worktree_guard::has_symlinked_ancestor(workdir, path) {
                continue;
            }
            let full = workdir.join(path);
            if let Ok(meta) = full.symlink_metadata() {
                if meta.is_dir() {
                    continue;
                }
                let _ = std::fs::remove_file(&full);
            }
            if let Some(parent) = full.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match before {
                Before::File { bytes, executable } => {
                    if std::fs::write(&full, bytes).is_ok() {
                        set_executable(&full, *executable);
                    }
                }
                Before::Link(target) => {
                    let _ = make_link(target, &full);
                }
                Before::Missing { .. } => {}
            }
        }
    }
}

/// How many of `path`'s folders (relative to `workdir`, from the top) are there now.
fn folders_there(workdir: &Path, path: &str) -> usize {
    let mut at = workdir.to_path_buf();
    let mut folders = 0;
    if let Some(parent) = Path::new(path).parent() {
        for part in parent.components() {
            at.push(part);
            match at.symlink_metadata() {
                Ok(meta) if meta.is_dir() => folders += 1,
                _ => break,
            }
        }
    }
    folders
}

#[cfg(unix)]
fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_meta: &std::fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
fn set_executable(path: &Path, executable: bool) {
    use std::os::unix::fs::PermissionsExt;
    if executable {
        if let Ok(meta) = std::fs::metadata(path) {
            let mut permissions = meta.permissions();
            permissions.set_mode(permissions.mode() | 0o111);
            let _ = std::fs::set_permissions(path, permissions);
        }
    }
}

#[cfg(not(unix))]
fn set_executable(_path: &Path, _executable: bool) {}

#[cfg(unix)]
fn make_link(target: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(not(unix))]
fn make_link(target: &Path, at: &Path) -> std::io::Result<()> {
    // Without symbolic links git writes the link's target as a plain file.
    std::fs::write(at, target.to_string_lossy().as_bytes())
}

/// The target of the link at `full` as git stores it, or `None` when no link is there.
#[cfg(unix)]
fn read_link(full: &Path) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;
    let meta = full.symlink_metadata().ok()?;
    if !meta.file_type().is_symlink() {
        return None;
    }
    Some(std::fs::read_link(full).ok()?.into_os_string().into_vec())
}

/// The target of the link at `full` as git stores it: a link, or the plain file git writes
/// in its place without symbolic links (see [`make_link`]).
#[cfg(not(unix))]
fn read_link(full: &Path) -> Option<Vec<u8>> {
    let meta = full.symlink_metadata().ok()?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(full).ok()?;
        Some(target.to_string_lossy().replace('\\', "/").into_bytes())
    } else if meta.is_file() {
        std::fs::read(full).ok()
    } else {
        None
    }
}

#[cfg(unix)]
fn target_path(target: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(target.to_vec()).into()
}

#[cfg(not(unix))]
fn target_path(target: &[u8]) -> std::path::PathBuf {
    String::from_utf8_lossy(target).into_owned().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_message_joins_the_first_paragraph() {
        assert_eq!(
            split_message("Fix the\nthing\n\nBody line\n"),
            ("Fix the thing".to_string(), "Body line".to_string())
        );
        assert_eq!(split_message("Only"), ("Only".to_string(), String::new()));
    }

    #[test]
    fn rewrite_header_keeps_counts_and_function_context() {
        assert_eq!(
            rewrite_header(b"@@ -10,3 +10,4 @@ fn main\n", 2, 3).unwrap(),
            b"@@ -2,3 +3,4 @@ fn main\n".to_vec()
        );
        assert_eq!(
            rewrite_header(b"@@ -1 +1 @@\n", 5, 6).unwrap(),
            b"@@ -5 +6 @@\n".to_vec()
        );
    }

    #[test]
    fn nearest_match_prefers_the_closest_position() {
        let image: Vec<Vec<u8>> = ["a\n", "x\n", "x\n", "a\n", "x\n"]
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect();
        let needle = vec![b"a\n".to_vec()];
        assert_eq!(nearest_match(&image, &needle, 2), Some(3));
        assert_eq!(nearest_match(&image, &needle, 1), Some(0));
        assert_eq!(nearest_match(&image, &needle, 4), Some(3));
        assert_eq!(nearest_match(&image, &[b"zz\n".to_vec()], 0), None);
    }

    #[test]
    fn split_mails_finds_each_format_patch_mail() {
        let id = "0123456789abcdef0123456789abcdef01234567";
        let text = format!(
            "From {id} Mon Sep 17 00:00:00 2001\nA\nFrom {id} Mon Sep 17 00:00:00 2001\nB\n"
        );
        let parts = split_mails(text.as_bytes());
        assert_eq!(parts.len(), 2);
        assert!(parts[1].ends_with(b"B\n"));
        assert_eq!(split_mails(b"diff --git a/x b/x\n").len(), 1);
    }

    #[test]
    fn trim_context_keeps_three_lines_around_the_changes() {
        let line = |origin: char, text: &str| PatchLine {
            origin,
            content: text.as_bytes().to_vec(),
        };
        let mut lines: Vec<PatchLine> = (0..6).map(|i| line(' ', &format!("{i}\n"))).collect();
        lines.push(line('-', "old\n"));
        lines.push(line('+', "new\n"));
        lines.extend((0..5).map(|i| line(' ', &format!("t{i}\n"))));
        let (kept, old_start, new_start) = trim_context(&lines, 1, 1);
        assert_eq!(kept.len(), 3 + 2 + 3);
        assert_eq!((old_start, new_start), (4, 4));
    }
}
