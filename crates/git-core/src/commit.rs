use std::ffi::OsStr;

use thiserror::Error;

use crate::hooks::{self, HookInvocation, HookOptions};

/// What a commit or amend produced, as it crosses IPC: a hook failure is an expected outcome,
/// not an error, like `pick::PickOutcome::Conflicted`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitOutcome {
    Committed { commit_id: String },
    HookFailed { hook: String, output: String },
}

#[derive(Debug, Error)]
pub enum CommitError {
    #[error("failed to create commit: {0}")]
    Write(#[from] git2::Error),
    #[error("There is no commit to amend yet.")]
    NothingToAmend,
    #[error("Finish or abort the current merge/cherry-pick/revert/rebase first.")]
    OperationInProgress,
    /// A `git rebase` or `git am` started in a terminal isn't finished (#263).
    #[error(transparent)]
    TerminalRebase(#[from] crate::repo::TerminalRebaseInProgress),
    #[error("{0}")]
    Sign(#[from] crate::signing::SignError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// A gate hook (`pre-commit`, `prepare-commit-msg`, `commit-msg`) failed; nothing was
    /// committed. `output` is what the user sees.
    #[error("The {hook} hook failed.")]
    HookFailed { hook: String, output: String },
    #[error("{0}")]
    Hook(#[from] hooks::HookError),
    #[error("Aborting commit due to empty commit message.")]
    EmptyMessage,
    /// `"{key}: {value}"` as given.
    #[error("Invalid trailer \"{0}\".")]
    InvalidTrailer(String),
    #[error("Invalid author. Use a name and an email address.")]
    InvalidAuthor,
    /// The merge a clean-merge commit concludes was aborted, restarted or moved while its pre
    /// hooks ran (#183); nothing was committed.
    #[error("The merge changed while its hooks ran. Nothing was committed; check the merge and commit again.")]
    MergeChanged,
    /// The merge was already committed but its MERGE_HEAD can't be removed (#183).
    #[error("This merge was already committed, but git's merge state can't be cleared. Check the permissions of the .git folder, then commit again.")]
    LeftoverMergeState,
    /// The cherry-pick was already committed but its CHERRY_PICK_HEAD can't be removed (#226).
    #[error("This cherry-pick was already committed, but git's cherry-pick state can't be cleared. Check the permissions of the .git folder, then commit again.")]
    LeftoverPickState,
    /// The revert was already committed but its REVERT_HEAD can't be removed (#232).
    #[error("This revert was already committed, but git's revert state can't be cleared. Check the permissions of the .git folder, then commit again.")]
    LeftoverRevertState,
    /// No name or email for the author or committer (`crate::identity`, #689, #1324); checked
    /// before any hook runs, nothing was committed.
    #[error("Set your name and email for git before committing.")]
    MissingIdentity,
    /// The commit would record HEAD's tree unchanged and `CommitOptions::allow_empty` is off
    /// (#1349), as `git commit` refuses it; nothing was committed (and nothing staged by `all`
    /// stays staged).
    #[error("{0}")]
    NothingToCommit(NothingToCommit),
    /// `CommitOptions::all` couldn't stage the tracked changes; nothing was committed or staged.
    #[error("{0}")]
    Stage(#[from] crate::stage::StageError),
}

/// Why there is nothing to commit, as `git commit` words it (#1349).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NothingToCommit {
    /// No change anywhere.
    Clean,
    /// Tracked files have changes that aren't staged.
    Unstaged,
    /// Only untracked files.
    UntrackedOnly,
}

impl std::fmt::Display for NothingToCommit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            NothingToCommit::Clean => "Nothing to commit, working tree clean.",
            NothingToCommit::Unstaged => "No changes added to commit: stage changes first.",
            NothingToCommit::UntrackedOnly => {
                "Nothing added to commit but untracked files present: stage them first."
            }
        })
    }
}

/// What a commit takes besides the message (#1349).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommitOptions {
    /// Commit even when the tree is HEAD's (`git commit --allow-empty`).
    pub allow_empty: bool,
    /// Stage every change to a tracked file first, untracked files left out (`git commit -a`).
    pub all: bool,
}

/// Refuses a commit without a git identity, as `git commit` does before it runs any hook
/// ("Please tell me who you are"), so the app can offer to set it (#689).
fn require_identity(repo: &git2::Repository) -> Result<(), CommitError> {
    match crate::identity::check(repo) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == git2::ErrorCode::NotFound => {
            Err(CommitError::MissingIdentity)
        }
        Err(error) => Err(error.into()),
    }
}

/// Sets `user.name` and `user.email` in `config` (one level: the repository's own config, or
/// the user's global one), after checking them as git would: neither blank, and no `<`, `>`,
/// newline or other control character (#689).
pub fn set_identity(config: &mut git2::Config, name: &str, email: &str) -> Result<(), CommitError> {
    let (name, email) = (name.trim(), email.trim());
    let valid = |value: &str| {
        !value.is_empty()
            && !value
                .chars()
                .any(|c| c == '<' || c == '>' || c.is_control())
    };
    if !valid(name) || !valid(email) || email.chars().any(char::is_whitespace) {
        return Err(CommitError::InvalidAuthor);
    }
    config.set_str("user.name", name)?;
    config.set_str("user.email", email)?;
    Ok(())
}

/// The config level [`set_identity`] writes for `global`: the user's global config
/// (`~/.gitconfig`, created when missing), else the repository's own `.git/config`.
pub fn identity_config(repo: &git2::Repository, global: bool) -> Result<git2::Config, CommitError> {
    if global {
        let path = match git2::Config::find_global() {
            Ok(path) => path,
            // No global config yet: create the one git itself would read first.
            Err(_) => {
                let home = std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .ok_or_else(|| {
                        git2::Error::from_str("no home folder for the global git config")
                    })?;
                std::path::PathBuf::from(home).join(".gitconfig")
            }
        };
        Ok(git2::Config::open(&path)?)
    } else {
        Ok(repo.config()?.open_level(git2::ConfigLevel::Local)?)
    }
}

/// A person as typed or listed in the UI: an amend author override, or a recent author.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureInput {
    pub name: String,
    pub email: String,
}

/// One `Key: value` line for a commit message's trailer block (e.g. `Co-authored-by`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trailer {
    pub key: String,
    pub value: String,
}

fn is_trailer_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// `Key: value` (or `Key:value`) with a valid key: the key (lowercase) and the trimmed value.
fn parse_trailer_line(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once(':')?;
    let key = key.trim_end();
    is_trailer_key(key).then(|| (key.to_ascii_lowercase(), value.trim().to_string()))
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// Adds `trailers` to `message`'s trailer block the way `git interpret-trailers` places them:
/// the last paragraph is the trailer block when the message has more than one paragraph and
/// every line of it is a `Key: value` trailer (or a whitespace-led continuation of one), and the
/// new lines are appended to it; otherwise a blank line and a new block follow the message.
/// Trailing blank lines are dropped. Lines starting with `#` are message text here, so trailers
/// go at the very end ([`append_trailers_for`] goes before what the cleanup drops). A trailer
/// already in the block (same key
/// and value, both ignoring ASCII case, as git compares them) is not added again. No trailers leaves `message` byte-identical, and so
/// does a call whose every trailer is already there. A blank `message` with trailers is
/// [`CommitError::EmptyMessage`]: trailers alone must not turn an empty message into a commit.
pub fn append_trailers(message: &str, trailers: &[Trailer]) -> Result<String, CommitError> {
    if trailers.is_empty() {
        return Ok(message.to_string());
    }
    if message.trim().is_empty() {
        return Err(CommitError::EmptyMessage);
    }
    let mut lines_to_add: Vec<(String, String, String)> = Vec::new();
    for trailer in trailers {
        let value = trailer.value.trim();
        if !is_trailer_key(&trailer.key) || value.is_empty() || value.contains(['\n', '\r', '\0']) {
            return Err(CommitError::InvalidTrailer(format!(
                "{}: {}",
                trailer.key, trailer.value
            )));
        }
        lines_to_add.push((
            trailer.key.to_ascii_lowercase(),
            value.to_string(),
            format!("{}: {}", trailer.key, value),
        ));
    }

    // `#` lines are ordinary text here, as in a commit's default (`whitespace`) cleanup, so
    // moving them after the trailers, as `git interpret-trailers` does, would reorder the
    // user's message.
    let body = message.trim_end();

    let body_lines: Vec<&str> = body.split('\n').collect();
    let last_blank = body_lines.iter().rposition(|line| is_blank(line));
    let block: Option<&[&str]> = match last_blank {
        Some(blank) if body_lines[..blank].iter().any(|line| !is_blank(line)) => {
            let paragraph = &body_lines[blank + 1..];
            let first_is_trailer = paragraph
                .first()
                .is_some_and(|line| parse_trailer_line(line).is_some());
            let all_trailers = paragraph
                .iter()
                .all(|line| line.starts_with([' ', '\t']) || parse_trailer_line(line).is_some());
            (first_is_trailer && all_trailers).then_some(paragraph)
        }
        _ => None,
    };

    let mut present: Vec<(String, String)> = block
        .unwrap_or_default()
        .iter()
        .filter_map(|line| parse_trailer_line(line))
        .collect();
    let mut new_lines = Vec::new();
    for (key, value, line) in lines_to_add {
        // Like git's `addIfDifferent`: key and value both compared ignoring ASCII case.
        if present
            .iter()
            .any(|(k, v)| *k == key && v.eq_ignore_ascii_case(&value))
        {
            continue;
        }
        present.push((key, value));
        new_lines.push(line);
    }
    if new_lines.is_empty() {
        return Ok(message.to_string());
    }

    let mut out = String::with_capacity(message.len() + 64);
    if !body.is_empty() {
        out.push_str(body);
        out.push_str(if block.is_some() { "\n" } else { "\n\n" });
    }
    out.push_str(&new_lines.join("\n"));
    out.push('\n');
    Ok(out)
}

/// [`append_trailers`] for a commit in `repo` (#1328): before what its cleanup drops at the end
/// of the message (a scissors cut with `commit.verbose`, comment and blank lines with
/// `commit.cleanup=strip`), which follows the trailers unchanged.
pub fn append_trailers_for(
    repo: &git2::Repository,
    message: &str,
    trailers: &[Trailer],
) -> Result<String, CommitError> {
    let (head, tail) = MessageCleanup::for_commit(repo).trailer_split(message);
    Ok(append_trailers(head, trailers)? + tail)
}

/// `git commit -s` (#1299): adds `Signed-off-by: <name> <email>` (the committer identity,
/// `crate::identity::committer`) to `message`'s trailer block, or a new block after a blank line,
/// unless the block's last line is already that sign-off. The block is the last paragraph
/// (never the subject's) when it is all trailers, or holds a sign-off or `(cherry picked from
/// commit` line and at least a quarter trailers, as `git interpret-trailers` finds it; a line
/// led by whitespace continues the trailer before it and counts neither way. Trailing blank
/// lines are dropped. As [`append_trailers_for`], it goes before what the cleanup drops at the
/// end. A blank message is [`CommitError::EmptyMessage`], no identity
/// [`CommitError::MissingIdentity`].
pub fn append_signoff(repo: &git2::Repository, message: &str) -> Result<String, CommitError> {
    let (message, tail) = MessageCleanup::for_commit(repo).trailer_split(message);
    if message.trim().is_empty() {
        return Err(CommitError::EmptyMessage);
    }
    require_identity(repo)?;
    let signature = crate::identity::committer(repo)?;
    let sign_off = format!(
        "Signed-off-by: {} <{}>",
        String::from_utf8_lossy(signature.name_bytes()),
        String::from_utf8_lossy(signature.email_bytes())
    );
    Ok(signed_off(message, &sign_off) + tail)
}

/// `message` with `sign_off` added where [`append_signoff`] puts it.
fn signed_off(message: &str, sign_off: &str) -> String {
    let body = message.trim_end();
    let lines: Vec<&str> = body.split('\n').collect();
    let paragraph = lines
        .iter()
        .rposition(|line| is_blank(line))
        .filter(|&blank| lines[..blank].iter().any(|line| !is_blank(line)))
        .map(|blank| &lines[blank + 1..]);
    let in_block = paragraph.is_some_and(is_signoff_block);
    if in_block && lines.last() == Some(&sign_off) {
        return message.to_string();
    }
    let mut out = String::with_capacity(body.len() + sign_off.len() + 3);
    out.push_str(body);
    out.push_str(if in_block { "\n" } else { "\n\n" });
    out.push_str(sign_off);
    out.push('\n');
    out
}

/// `message` with `git cherry-pick -x`'s `(cherry picked from commit <picked>)` line (#1350),
/// placed as git places it: on a line of its own after the message, joining the trailer block
/// when the last paragraph is one (found as [`append_signoff`] finds it), else after a blank
/// line. A message whose last line already is that line is left as it is.
pub(crate) fn append_origin(message: &str, picked: git2::Oid) -> String {
    let line = format!("(cherry picked from commit {picked})");
    if message.trim_end().lines().last() == Some(line.as_str()) {
        return message.to_string();
    }
    let mut out = message.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    let lines: Vec<&str> = message.trim_end().split('\n').collect();
    let in_block = lines
        .iter()
        .rposition(|line| is_blank(line))
        .filter(|&blank| lines[..blank].iter().any(|line| !is_blank(line)))
        .is_some_and(|blank| is_signoff_block(&lines[blank + 1..]));
    if !in_block {
        out.push('\n');
    }
    out.push_str(&line);
    out.push('\n');
    out
}

/// Whether `paragraph` is a trailer block for [`append_signoff`].
fn is_signoff_block(paragraph: &[&str]) -> bool {
    const GENERATED: [&str; 2] = ["Signed-off-by: ", "(cherry picked from commit "];
    let (mut trailers, mut others, mut generated) = (0usize, 0usize, false);
    let mut after_trailer = false;
    for line in paragraph {
        // A continuation line counts neither as a trailer nor as other text, as in git.
        if after_trailer && line.starts_with([' ', '\t']) {
            continue;
        } else if GENERATED.iter().any(|prefix| line.starts_with(prefix)) {
            generated = true;
            trailers += 1;
            after_trailer = true;
        } else if parse_trailer_line(line).is_some() {
            trailers += 1;
            after_trailer = true;
        } else {
            others += 1;
            after_trailer = false;
        }
    }
    // The paragraph isn't empty and starts with no continuation, so `others == 0` means at
    // least one trailer.
    others == 0 || (generated && trailers * 3 >= others)
}

fn valid_author(author: &SignatureInput) -> Option<(&str, &str)> {
    let name = author.name.trim();
    let email = author.email.trim();
    let name_ok = !name.is_empty()
        && !name
            .chars()
            .any(|c| matches!(c, '<' | '>') || c.is_control());
    let email_ok = !email.is_empty()
        && !email
            .chars()
            .any(|c| matches!(c, '<' | '>') || c.is_whitespace() || c.is_control());
    (name_ok && email_ok).then_some((name, email))
}

/// The commit box's starting text from `commit.template` (#1276): the file `git commit` starts
/// its editor with (`~/` expanded, a relative path read from the top of the work tree), less
/// what git's cleanup takes out of an edited message again, since the commit box commits its
/// text as typed. `None` without a setting, a readable file or any text left.
pub fn commit_template(repo: &git2::Repository) -> Option<String> {
    let config = crate::remote_url_includes::config(repo)
        .and_then(|mut config| config.snapshot())
        .ok()?;
    // An absolute path replaces the work tree's in `join`.
    let path = repo
        .workdir()?
        .join(config.get_path("commit.template").ok()?);
    let text = crate::message_text::text(&std::fs::read(path).ok()?);
    let comment = comment_prefix(&config);
    let kept = match config.get_string("commit.cleanup").as_deref() {
        Ok("verbatim" | "whitespace") => text,
        Ok("scissors") => before_scissors(&text, comment.as_deref().unwrap_or("#")).to_string(),
        // `strip`, and git's default for a message edited in the editor.
        _ => match comment {
            Some(comment) => text
                .split_inclusive('\n')
                .filter(|line| !line.starts_with(comment.as_str()))
                .collect(),
            None => text,
        },
    };
    let kept = kept.trim_end();
    (!kept.trim_start().is_empty()).then(|| kept.to_string())
}

/// The comment lines' prefix: `core.commentString` or `core.commentChar` (`#` when unset).
/// `None` for `auto`, where git picks a character no line of the message starts with, so none
/// of the template's lines is a comment.
pub(crate) fn comment_prefix(config: &git2::Config) -> Option<String> {
    let value = config
        .get_string("core.commentString")
        .or_else(|_| config.get_string("core.commentChar"))
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "#".to_string());
    (value != "auto").then_some(value)
}

/// git's scissors line, with its line break.
pub(crate) fn cut_line(comment: &str) -> String {
    format!("{comment} ------------------------ >8 ------------------------\n")
}

/// `text` up to git's scissors line (`wt_status_truncate_message_at_cut_line`).
fn before_scissors<'t>(text: &'t str, comment: &str) -> &'t str {
    let cut = cut_line(comment);
    if text.starts_with(&cut) {
        return "";
    }
    match text.find(&format!("\n{cut}")) {
        Some(at) => &text[..=at],
        None => text,
    }
}

/// How a message is cleaned up before it is committed or tagged (#1328), as `git commit -m`
/// and `git tag -a -m` clean it (`cleanup_message`, `strbuf_stripspace`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MessageCleanup {
    mode: CleanupMode,
    /// The comment lines' prefix; `None` with `core.commentChar=auto` for a commit, where git
    /// picks one no line starts with.
    comment: Option<String>,
    /// `commit.verbose`: the message ends at the scissors line.
    cut: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CleanupMode {
    /// `verbatim`: as typed.
    Verbatim,
    /// `whitespace`: trailing whitespace, leading and trailing blank lines and runs of blank
    /// lines go.
    Whitespace,
    /// `strip`: also the comment lines.
    Strip,
}

impl MessageCleanup {
    /// `git commit -m`'s: `commit.cleanup` for a message not edited in the editor, where
    /// `default` and `scissors` are `whitespace` (an unknown mode too, which git refuses).
    pub(crate) fn for_commit(repo: &git2::Repository) -> Self {
        let Ok(config) =
            crate::remote_url_includes::config(repo).and_then(|mut config| config.snapshot())
        else {
            return Self {
                mode: CleanupMode::Whitespace,
                comment: Some("#".to_string()),
                cut: false,
            };
        };
        let mode = match config.get_string("commit.cleanup").as_deref() {
            Ok("verbatim") => CleanupMode::Verbatim,
            Ok("strip") => CleanupMode::Strip,
            _ => CleanupMode::Whitespace,
        };
        // git reads it as a boolean or a count; a negative count is off.
        let cut = match config.get_i64("commit.verbose") {
            Ok(count) => count > 0,
            Err(_) => config.get_bool("commit.verbose").unwrap_or(false),
        };
        Self {
            mode,
            comment: comment_prefix(&config),
            cut,
        }
    }

    /// `git tag -a -m`'s: `strip`, whatever `commit.cleanup` says; `auto` is `#` here.
    pub(crate) fn for_tag(repo: &git2::Repository) -> Self {
        let comment = crate::remote_url_includes::config(repo)
            .and_then(|mut config| config.snapshot())
            .ok()
            .and_then(|config| comment_prefix(&config))
            .unwrap_or_else(|| "#".to_string());
        Self {
            mode: CleanupMode::Strip,
            comment: Some(comment),
            cut: false,
        }
    }

    /// What the message hooks get: the message with its last line completed (`git commit -m`'s
    /// `strbuf_complete_line`) and, unless verbatim, its whitespace cleaned up, its comment lines
    /// kept (`clean_message_contents`).
    fn before_hooks(&self, message: &str) -> String {
        match self.mode {
            CleanupMode::Verbatim if !message.is_empty() && !message.ends_with('\n') => {
                format!("{message}\n")
            }
            CleanupMode::Verbatim => message.to_string(),
            _ => stripspace(message, None),
        }
    }

    /// The message to commit or tag.
    pub(crate) fn apply(&self, message: &str) -> String {
        let message = match (&self.comment, self.cut) {
            (Some(comment), true) => before_scissors(message, comment),
            _ => message,
        };
        match self.mode {
            CleanupMode::Verbatim => message.to_string(),
            CleanupMode::Whitespace => stripspace(message, None),
            CleanupMode::Strip => stripspace(message, self.comment.as_deref()),
        }
    }

    /// git's `message_is_empty`: nothing but whitespace and `Signed-off-by:` lines, unless
    /// verbatim, where only no text at all is empty.
    fn is_empty(&self, message: &str) -> bool {
        if self.mode == CleanupMode::Verbatim && !message.is_empty() {
            return false;
        }
        message.split('\n').all(|line| {
            line.starts_with("Signed-off-by: ")
                || line.chars().all(|c| matches!(c, ' ' | '\t' | '\r'))
        })
    }

    /// The message after the hooks, cleaned up; `EmptyMessage` when nothing is left.
    fn finish(&self, message: &str) -> Result<String, CommitError> {
        let message = self.apply(message);
        if self.is_empty(&message) {
            return Err(CommitError::EmptyMessage);
        }
        Ok(message)
    }

    /// Splits `message` where trailers go: before the scissors line when the cleanup cuts
    /// there, and in strip mode before the comment and blank lines that end it, which the
    /// cleanup drops (git's `ignored_log_message_bytes`). In the other modes those lines are
    /// message text, so trailers go after them.
    fn trailer_split<'m>(&self, message: &'m str) -> (&'m str, &'m str) {
        let mut head = match (&self.comment, self.cut) {
            (Some(comment), true) => before_scissors(message, comment),
            _ => message,
        };
        if let (CleanupMode::Strip, Some(comment)) = (self.mode, &self.comment) {
            let (mut offset, mut run) = (0, None);
            for line in head.split_inclusive('\n') {
                if line == "\n" || line.starts_with(comment.as_str()) {
                    run.get_or_insert(offset);
                } else {
                    run = None;
                }
                offset += line.len();
            }
            if let Some(start) = run {
                head = &head[..start];
            }
        }
        (head, &message[head.len()..])
    }
}

/// git's `strbuf_stripspace`: each line loses its trailing whitespace, lines starting with
/// `comment` go, leading and trailing blank lines go and a run of them becomes one; every line
/// ends with a newline.
pub(crate) fn stripspace(message: &str, comment: Option<&str>) -> String {
    let mut out = String::with_capacity(message.len() + 1);
    let mut blank_lines = false;
    for line in message.split_inclusive('\n') {
        if comment.is_some_and(|comment| line.starts_with(comment)) {
            continue;
        }
        let text = line.trim_end_matches([' ', '\t', '\n', '\r']);
        if text.is_empty() {
            blank_lines = true;
            continue;
        }
        if blank_lines && !out.is_empty() {
            out.push('\n');
        }
        blank_lines = false;
        out.push_str(text);
        out.push('\n');
    }
    out
}

/// What [`recent_authors_cached`] keeps between calls (#140): the authors found for one HEAD.
/// The worker keeps one per repository, so opening "Add co-author" again doesn't walk again.
#[derive(Default)]
pub struct RecentAuthorsCache {
    kept: Option<(RecentAuthorsKey, Vec<SignatureInput>)>,
    walks: usize,
}

/// What the authors depend on: the repository, HEAD's commit, the current user's email (left
/// out of the list) and how many were asked for. The walk's commits never change, so the same
/// HEAD gives the same authors.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RecentAuthorsKey {
    repository: std::path::PathBuf,
    head: git2::Oid,
    me: Option<String>,
    limit: usize,
}

impl RecentAuthorsCache {
    /// How many times the history was walked: for tests and measurements.
    pub fn walks(&self) -> usize {
        self.walks
    }
}

/// [`recent_authors`], walked again only when HEAD, the current user's email or `limit`
/// changed since the cache's last walk.
pub fn recent_authors_cached(
    repo: &git2::Repository,
    cache: &mut RecentAuthorsCache,
    limit: usize,
) -> Result<Vec<SignatureInput>, CommitError> {
    let head = match repo.head() {
        Ok(head) => head.peel_to_commit()?.id(),
        Err(error)
            if matches!(
                error.code(),
                git2::ErrorCode::UnbornBranch | git2::ErrorCode::NotFound
            ) =>
        {
            return Ok(Vec::new())
        }
        Err(error) => return Err(error.into()),
    };
    let key = RecentAuthorsKey {
        repository: repo.commondir().to_path_buf(),
        head,
        me: current_email(repo),
        limit,
    };
    if let Some((kept, authors)) = &cache.kept {
        if *kept == key {
            return Ok(authors.clone());
        }
    }
    cache.walks += 1;
    let authors = recent_authors(repo, limit)?;
    cache.kept = Some((key, authors.clone()));
    Ok(authors)
}

/// The current user's email (the author identity's), lowercased: the author `recent_authors`
/// leaves out.
fn current_email(repo: &git2::Repository) -> Option<String> {
    crate::identity::author(repo)
        .ok()
        .and_then(|s| s.email().ok().map(str::to_lowercase))
}

/// How many commits from HEAD `recent_authors` looks at, at most.
pub const RECENT_AUTHORS_WALK_LIMIT: usize = 1000;

/// Up to `limit` distinct authors (by case-insensitive email) of the newest
/// `RECENT_AUTHORS_WALK_LIMIT` commits reachable from HEAD, newest first, without the current
/// user (the author identity's email). An unborn HEAD has none.
pub fn recent_authors(
    repo: &git2::Repository,
    limit: usize,
) -> Result<Vec<SignatureInput>, CommitError> {
    let mut authors = Vec::new();
    if limit == 0 {
        return Ok(authors);
    }
    match repo.head() {
        Ok(_) => {}
        Err(error)
            if matches!(
                error.code(),
                git2::ErrorCode::UnbornBranch | git2::ErrorCode::NotFound
            ) =>
        {
            return Ok(authors)
        }
        Err(error) => return Err(error.into()),
    }
    let me = current_email(repo);
    let mut seen = std::collections::HashSet::new();
    let mut walk = repo.revwalk()?;
    // Unsorted on purpose: any sort mode makes libgit2 walk (and sort) the whole history before
    // yielding the first commit, so `take` would bound only the output, not the work. The
    // unsorted walk is lazy and already roughly newest-first (a commit-time priority queue).
    walk.set_sorting(git2::Sort::NONE)?;
    walk.push_head()?;
    for oid in walk.take(RECENT_AUTHORS_WALK_LIMIT) {
        let commit = repo.find_commit(oid?)?;
        let author = commit.author();
        let name = crate::message_text::name(&commit, &author);
        let email = crate::message_text::email(&commit, &author);
        let key = email.to_lowercase();
        if email.trim().is_empty() || Some(&key) == me.as_ref() || !seen.insert(key) {
            continue;
        }
        authors.push(SignatureInput { name, email });
        if authors.len() == limit {
            break;
        }
    }
    Ok(authors)
}

pub(crate) struct HookedMessage {
    pub(crate) message: String,
    /// A pre-commit ran, so the on-disk index may differ from the cached one.
    pub(crate) reload_index: bool,
}

/// Runs one gate hook; `Ok(true)` when it actually ran (and succeeded).
fn gate(
    repo: &git2::Repository,
    invocation: &HookInvocation<'_>,
    options: &mut HookOptions<'_>,
) -> Result<bool, CommitError> {
    let outcome = match hooks::run_reported(repo, invocation, options) {
        Ok(outcome) => outcome,
        // A hook that cannot start blocks like a failing one, and is retryable without hooks.
        Err(error @ hooks::HookError::Spawn { .. }) => {
            return Err(CommitError::HookFailed {
                hook: invocation.name.to_string(),
                output: hooks::spawn_failure_output(&error),
            })
        }
        Err(error) => return Err(error.into()),
    };
    if let Some(output) = hooks::failure_output(&outcome, options.timeout) {
        return Err(CommitError::HookFailed {
            hook: invocation.name.to_string(),
            output,
        });
    }
    Ok(matches!(outcome, hooks::HookOutcome::Ran(_)))
}

fn installed(repo: &git2::Repository, name: &str) -> Result<bool, CommitError> {
    Ok(hooks::will_run(repo, name)?)
}

/// The file the message hooks get the message in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MessageFile {
    /// `<git dir>/COMMIT_EDITMSG`, as `git commit` and `git cherry-pick` use.
    CommitEditmsg,
    /// `<git dir>/MERGE_MSG`, as `git merge` uses for the commit concluding a clean merge (#183).
    MergeMsg,
}

impl MessageFile {
    fn path(self, repo: &git2::Repository) -> std::path::PathBuf {
        repo.path().join(match self {
            MessageFile::CommitEditmsg => "COMMIT_EDITMSG",
            MessageFile::MergeMsg => "MERGE_MSG",
        })
    }
}

/// `pre_hook` (`pre-commit`, or `pre-merge-commit` for a clean merge's commit) ->
/// `prepare-commit-msg` -> `commit-msg`, as `git commit -m` (or `git merge`) runs them. The
/// message goes through `message_file` only when a message hook will run, and is re-read
/// afterwards so hook edits apply.
pub(crate) fn run_commit_hooks(
    repo: &git2::Repository,
    message: &str,
    pre_hook: &str,
    source: &str,
    message_file: MessageFile,
    options: &mut HookOptions<'_>,
) -> Result<HookedMessage, CommitError> {
    let reload_index = run_pre_hook(repo, pre_hook, options)?;
    let message = run_message_hooks(repo, message, source, message_file, options)?;
    Ok(HookedMessage {
        message,
        reload_index,
    })
}

/// The pre hook of `run_commit_hooks` alone (skipped by `no_verify`); `Ok(true)` when it ran.
fn run_pre_hook(
    repo: &git2::Repository,
    pre_hook: &str,
    options: &mut HookOptions<'_>,
) -> Result<bool, CommitError> {
    if options.no_verify {
        return Ok(false);
    }
    let index_path = repo.path().join("index");
    let env: [(&str, &OsStr); 2] = [
        ("GIT_INDEX_FILE", index_path.as_os_str()),
        ("GIT_EDITOR", OsStr::new(":")),
    ];
    gate(
        repo,
        &HookInvocation {
            name: pre_hook,
            args: &[],
            stdin: None,
            env: &env,
        },
        options,
    )
}

/// The message hooks of `run_commit_hooks` alone: the message, possibly rewritten.
fn run_message_hooks(
    repo: &git2::Repository,
    message: &str,
    source: &str,
    message_file: MessageFile,
    options: &mut HookOptions<'_>,
) -> Result<String, CommitError> {
    let index_path = repo.path().join("index");
    let env: [(&str, &OsStr); 2] = [
        ("GIT_INDEX_FILE", index_path.as_os_str()),
        ("GIT_EDITOR", OsStr::new(":")),
    ];
    let message_hooks = installed(repo, "prepare-commit-msg")?
        || (!options.no_verify && installed(repo, "commit-msg")?);
    if !message_hooks {
        return Ok(message.to_string());
    }
    let path = message_file.path(repo);
    std::fs::write(&path, message)?;
    let path_arg = path.to_string_lossy().into_owned();
    let prepare_args = [path_arg.as_str(), source];
    gate(
        repo,
        &HookInvocation {
            name: "prepare-commit-msg",
            args: &prepare_args,
            stdin: None,
            env: &env,
        },
        options,
    )?;
    if !options.no_verify {
        let msg_args = [path_arg.as_str()];
        gate(
            repo,
            &HookInvocation {
                name: "commit-msg",
                args: &msg_args,
                stdin: None,
                env: &env,
            },
            options,
        )?;
    }
    let edited = String::from_utf8_lossy(&std::fs::read(&path)?).into_owned();
    if edited.trim().is_empty() {
        return Err(CommitError::EmptyMessage);
    }
    Ok(edited)
}

/// Only `prepare-commit-msg <COMMIT_EDITMSG> <source>`, as git's sequencer runs it for each
/// commit a cherry-pick or revert creates by itself (no `pre-commit`, no `commit-msg`, #183).
/// The message goes through the file only when the hook is installed; a failing hook is
/// `HookFailed` and a message the hook emptied `EmptyMessage`.
pub(crate) fn run_message_hook(
    repo: &git2::Repository,
    message: &str,
    source: &str,
    options: &mut HookOptions<'_>,
) -> Result<String, CommitError> {
    if !installed(repo, "prepare-commit-msg")? {
        return Ok(message.to_string());
    }
    let index_path = repo.path().join("index");
    let env: [(&str, &OsStr); 2] = [
        ("GIT_INDEX_FILE", index_path.as_os_str()),
        ("GIT_EDITOR", OsStr::new(":")),
    ];
    let path = MessageFile::CommitEditmsg.path(repo);
    std::fs::write(&path, message)?;
    let path_arg = path.to_string_lossy().into_owned();
    gate(
        repo,
        &HookInvocation {
            name: "prepare-commit-msg",
            args: &[path_arg.as_str(), source],
            stdin: None,
            env: &env,
        },
        options,
    )?;
    let edited = String::from_utf8_lossy(&std::fs::read(&path)?).into_owned();
    if edited.trim().is_empty() {
        return Err(CommitError::EmptyMessage);
    }
    Ok(edited)
}

/// Clears git's operation state after a commit that already landed. A failure is logged, not
/// returned: the commit counts, the caller still runs the post hooks, and the leftover state
/// stays visible (Abort clears it harmlessly) instead of inviting a second commit (#183).
pub(crate) fn cleanup_after_commit(repo: &git2::Repository) {
    if let Err(error) = clear_commit_state(repo) {
        eprintln!(
            "browsitory: the commit was created, but git's merge/cherry-pick state could not be cleared: {error}"
        );
    }
    // A merge's autostash comes back once its commit lands, as after `git commit` (#1332).
    if let Err(error) = crate::autostash::apply(repo, &crate::autostash::merge_file(repo)) {
        eprintln!(
            "browsitory: the commit was created, but the autostash couldn't be applied: {error}"
        );
    }
}

/// git's cleanup after a commit (`sequencer_post_commit_cleanup` + `remove_merge_branch_state`),
/// not libgit2's `cleanup_state`. Removes the merge's and the pick's own files (`MERGE_HEAD`,
/// `MERGE_MODE`, `MERGE_MSG`, `AUTO_MERGE`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`). A terminal
/// `git cherry-pick A B C` keeps the rest of its list in `.git/sequencer`: it is kept, so
/// `git cherry-pick --continue` carries on, and removed only when the commit finished a pick and
/// the todo has at most one line left (git's `have_finished_the_last_pick`). A missing or
/// unreadable todo keeps the folder. `BISECT_LOG`, `rebase-*` and `SQUASH_MSG` are never
/// touched, so a commit no longer ends a terminal `git bisect` (#241).
pub(crate) fn clear_commit_state(repo: &git2::Repository) -> std::io::Result<()> {
    let git_dir = repo.path();
    let had_pick =
        git_dir.join("CHERRY_PICK_HEAD").exists() || git_dir.join("REVERT_HEAD").exists();
    clear_operation_files(repo)?;
    let sequencer = git_dir.join("sequencer");
    if had_pick {
        if let Ok(todo) = std::fs::read(sequencer.join("todo")) {
            if is_last_pick(&todo) {
                std::fs::remove_dir_all(&sequencer)?;
            }
        }
    }
    Ok(())
}

/// The files of a paused merge, cherry-pick or revert, as git keeps them in the repository's
/// git folder (per worktree).
const OPERATION_FILES: [&str; 6] = [
    "MERGE_HEAD",
    "MERGE_MODE",
    "MERGE_MSG",
    "AUTO_MERGE",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
];

/// Ends a paused merge, cherry-pick or revert by removing only its own files: `MERGE_HEAD`,
/// `MERGE_MODE`, `MERGE_MSG`, `AUTO_MERGE`, `CHERRY_PICK_HEAD` and `REVERT_HEAD`, in
/// `repo.path()` (so per worktree). Use it instead of libgit2's `cleanup_state` (#249), which
/// also deletes the state of operations that run in a terminal and that Browsitory doesn't own:
///
/// - `BISECT_LOG` (ending a `git bisect`);
/// - `rebase-merge/` and `rebase-apply/` (a `git rebase`);
/// - `sequencer/` (the rest of a `git cherry-pick A B C` / `git revert A B` list).
///
/// None of these is touched here, nor `SQUASH_MSG` (`merge::clear_squash_message` handles it).
/// It touches neither HEAD, the index nor the work tree: callers reset those first. To also end
/// a terminal list whose last pick this was (git's `remove_branch_state`, as after a commit or
/// `git reset --merge`), use `clear_commit_state`.
///
/// A missing file is fine. Every file is tried even when one can't be removed, so as much of
/// the operation as possible is gone; the first error is returned.
pub(crate) fn clear_operation_files(repo: &git2::Repository) -> std::io::Result<()> {
    let git_dir = repo.path();
    let mut first_error = None;
    for name in OPERATION_FILES {
        match std::fs::remove_file(git_dir.join(name)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                first_error.get_or_insert(error);
            }
            _ => {}
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// git's `have_finished_the_last_pick`: the todo holds at most one line (no newline, or nothing
/// after the first one).
fn is_last_pick(todo: &[u8]) -> bool {
    match todo.iter().position(|&byte| byte == b'\n') {
        None => true,
        Some(end) => todo[end + 1..].is_empty(),
    }
}

/// Failure is ignored: the commit already exists. The reporter (the worker) logs it.
pub(crate) fn run_post_commit(repo: &git2::Repository, options: &mut HookOptions<'_>) {
    let index_path = repo.path().join("index");
    let env: [(&str, &OsStr); 2] = [
        ("GIT_INDEX_FILE", index_path.as_os_str()),
        ("GIT_EDITOR", OsStr::new(":")),
    ];
    let _ = hooks::run_reported(
        repo,
        &HookInvocation {
            name: "post-commit",
            args: &[],
            stdin: None,
            env: &env,
        },
        options,
    );
}

/// `prepare-commit-msg`'s second argument, as `git commit` picks it when the message came from a
/// file: `merge` while finishing a merge, cherry-pick or revert (MERGE_MSG, which pre-fills
/// Browsitory's message box too), `squash` for a pending squash merge, else `message`.
fn message_source(repo: &git2::Repository, is_merging: bool) -> &'static str {
    if is_merging || repo.path().join("MERGE_MSG").exists() {
        "merge"
    } else if repo.path().join("SQUASH_MSG").exists() {
        "squash"
    } else {
        "message"
    }
}

/// Commits the current index. Author and committer are the identities `crate::identity` finds
/// (`CommitError::MissingIdentity` without one).
/// Parent is the current `HEAD` commit if one exists, or no parents for a repo's first commit —
/// plus, if a merge is in progress (`RepositoryState::Merge`), `MERGE_HEAD`'s commit(s) as
/// additional parents, matching real `git commit`'s own behavior of producing a merge commit
/// once conflicts (if any) are resolved and staged. `repo` needs to be `&mut` only because
/// reading `MERGE_HEAD` via `mergehead_foreach` requires it — no other part of this function
/// does.
///
/// Finishing a paused cherry-pick (`CherryPick`/`CherryPickSequence`) authors the commit as the
/// picked commit's author (read from `CHERRY_PICK_HEAD`, like `git cherry-pick --continue`) with
/// the current user as committer. Finishing a paused revert authors it as the current user. Either
/// way the result is single-parent and the operation state is cleared.
///
/// Runs the commit hooks like `git commit -m`: `pre-commit` (files it stages are committed),
/// `prepare-commit-msg`, `commit-msg` (both may rewrite the message), then `post-commit` after
/// the commit landed (its failure is ignored). `hooks.no_verify` skips `pre-commit` and
/// `commit-msg`. A failing gate hook is `CommitError::HookFailed`, nothing committed.
pub fn commit(
    repo: &mut git2::Repository,
    message: &str,
    hooks: HookOptions<'_>,
) -> Result<String, CommitError> {
    commit_with_options(repo, message, CommitOptions::default(), hooks)
}

/// [`commit`] with `options` (#1349).
pub fn commit_with_options(
    repo: &mut git2::Repository,
    message: &str,
    options: CommitOptions,
    hooks: HookOptions<'_>,
) -> Result<String, CommitError> {
    commit_configured(repo, message, CommitHookSet::Commit, options, hooks)
        .map(|committed| committed.commit_id)
}

/// Which hooks a commit runs: `git commit`'s, or `git merge`'s when it concludes a clean merge.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CommitHookSet {
    /// `pre-commit`, `prepare-commit-msg`, `commit-msg`, `post-commit`.
    #[default]
    Commit,
    /// For the commit concluding a merge that Browsitory started and that stopped without
    /// conflicts (#124): what `git merge` runs when it creates the commit, `pre-merge-commit`
    /// (in place of `pre-commit`, also skipped by `no_verify`), `prepare-commit-msg <MERGE_MSG>
    /// merge` and `commit-msg <MERGE_MSG>` (#183), and **no** `post-commit`. The caller (the
    /// worker) runs `post-merge 0` after it when `Committed::merge_hooks` says these hooks ran.
    ///
    /// `head` and `merge_heads` name the merge the caller saw staged. Only while the repository
    /// shows exactly that merge does the commit run these hooks (otherwise `Commit`'s); if the
    /// merge changes while they run (aborted and restarted in a terminal during
    /// `pre-merge-commit`), the commit is refused with `CommitError::MergeChanged`.
    CleanMerge {
        head: git2::Oid,
        merge_heads: Vec<git2::Oid>,
    },
}

/// What `commit_with` committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    pub commit_id: String,
    /// `git merge`'s hooks ran (`CleanMerge` while a merge was in progress), so the caller owes
    /// `post-merge 0`. False when `CleanMerge` fell back to `git commit`'s hooks, for example
    /// because the merge was aborted after the caller chose the set.
    pub merge_hooks: bool,
}

/// `commit` with a choice of hook set (see `CommitHookSet`). Whether the merge hooks really
/// ran is decided here, from the repository's state at commit time, and reported in
/// `Committed::merge_hooks`.
pub fn commit_with(
    repo: &mut git2::Repository,
    message: &str,
    set: CommitHookSet,
    hooks: HookOptions<'_>,
) -> Result<Committed, CommitError> {
    commit_configured(repo, message, set, CommitOptions::default(), hooks)
}

/// [`commit_with`] with `options` (#1349).
pub fn commit_configured(
    repo: &mut git2::Repository,
    message: &str,
    set: CommitHookSet,
    options: CommitOptions,
    hooks: HookOptions<'_>,
) -> Result<Committed, CommitError> {
    require_identity(repo)?;
    let merge = MergeAtCommit::read(repo)?;
    clear_landed_pick_or_revert(repo)?;
    if !options.all {
        return commit_staged(repo, message, set, options, merge, hooks);
    }
    // `git commit -a` stages into a temporary index and keeps it only once the commit landed:
    // a refusal or a failing hook leaves the index as it was.
    let saved = crate::stage::IndexSnapshot::take(repo)?;
    let result = crate::stage::stage_tracked(repo)
        .map_err(CommitError::from)
        .and_then(|()| commit_staged(repo, message, set, options, merge, hooks));
    if result.is_err() {
        saved.restore(repo)?;
    }
    result
}

/// [`commit_configured`] once the index holds what the commit takes.
fn commit_staged(
    repo: &mut git2::Repository,
    message: &str,
    set: CommitHookSet,
    options: CommitOptions,
    merge: MergeAtCommit,
    mut hooks: HookOptions<'_>,
) -> Result<Committed, CommitError> {
    // Concluding a merge, cherry-pick or revert keeps its own rules (#1349).
    let refuse_unchanged =
        !options.allow_empty && !merge.is_merging && !picking_now(repo) && !reverting_now(repo);
    let pick_author = pick_author(repo);
    // `git merge`'s hooks only for the very clean merge the caller saw; otherwise `git commit`'s.
    let merge_hooks = match &set {
        CommitHookSet::CleanMerge { head, merge_heads } => {
            merge.is_merging && merge.head_before == Some(*head) && merge.parent_ids == *merge_heads
        }
        CommitHookSet::Commit => false,
    };
    let cleanup = MessageCleanup::for_commit(repo);
    let message = cleanup.before_hooks(message);
    let mut hooked = run_hooks_checking_merge(
        repo,
        &message,
        &merge,
        merge_hooks,
        refuse_unchanged,
        &mut hooks,
    )?;
    hooked.message = cleanup.finish(&hooked.message)?;
    let oid = write_commit(repo, &mut hooks, &merge, &hooked, pick_author.as_ref())?;
    finish_commit(repo, merge.is_merging, merge_hooks, &mut hooks);
    Ok(Committed {
        commit_id: oid.to_string(),
        merge_hooks,
    })
}

/// The merge a commit concludes (if any), read before its hooks run. `merge_heads` needs
/// `&mut repo` (`mergehead_foreach`), so this is read before anything borrows `repo` for the
/// commit itself.
struct MergeAtCommit {
    is_merging: bool,
    /// The MERGE_HEADs: the commit's parents after HEAD.
    parent_ids: Vec<git2::Oid>,
    head_before: Option<git2::Oid>,
}

impl MergeAtCommit {
    fn read(repo: &mut git2::Repository) -> Result<Self, CommitError> {
        let mut is_merging = merging_now(repo);
        let mut parent_ids = if is_merging {
            merge_heads(repo)?
        } else {
            Vec::new()
        };
        let head_before = head_commit_id(repo);
        // A merge whose commit already landed but whose state could not be cleared (D7-A): every
        // MERGE_HEAD is already in HEAD's history. Committing "the merge" again would make a
        // second merge commit, so the leftover state is cleared and this is an ordinary commit
        // (#183). Never with conflict stages in the index: that merge is still being resolved.
        if is_merging
            && !index_conflicted(repo)
            && merge_already_committed(repo, head_before, &parent_ids)
        {
            clear_commit_state(repo).map_err(|_| CommitError::LeftoverMergeState)?;
            is_merging = false;
            parent_ids.clear();
        }
        Ok(MergeAtCommit {
            is_merging,
            parent_ids,
            head_before,
        })
    }

    /// The parents were read before the hooks, which may run for minutes: a merge aborted and
    /// restarted meanwhile must not be committed with the old merge's parents (#183).
    fn changed(&self, repo: &mut git2::Repository) -> Result<bool, CommitError> {
        Ok(self.is_merging
            && (!merging_now(repo)
                || head_commit_id(repo) != self.head_before
                || merge_heads(repo)? != self.parent_ids))
    }
}

/// Clears the state of a cherry-pick or revert whose commit already landed (D7-A), so it
/// doesn't shape this unrelated commit.
fn clear_landed_pick_or_revert(repo: &git2::Repository) -> Result<(), CommitError> {
    // A cherry-pick: HEAD is the pick's own commit (`pick_already_committed`). Its
    // CHERRY_PICK_HEAD must not make the picked author the author of this unrelated commit, so
    // the leftover is cleared first and the commit is the user's (#226, decision D3-A: no
    // message check, since hooks may rewrite it).
    if pick_already_committed(repo) {
        // A terminal `git cherry-pick A B C` keeps the rest of its todo (#241).
        clear_commit_state(repo).map_err(|_| CommitError::LeftoverPickState)?;
    }
    // A revert (#232): its REVERT_HEAD and MERGE_MSG must not make this commit look like the
    // revert (`prepare-commit-msg … merge`).
    if revert_already_committed(repo) {
        clear_commit_state(repo).map_err(|_| CommitError::LeftoverRevertState)?;
    }
    Ok(())
}

/// The picked commit's author while a cherry-pick is being concluded; the commit keeps it.
fn pick_author(repo: &git2::Repository) -> Option<git2::Signature<'static>> {
    if picking_now(repo) {
        repo.find_reference("CHERRY_PICK_HEAD")
            .ok()
            .and_then(|r| r.peel_to_commit().ok())
            .map(|c| crate::message_text::author(&c).unwrap_or_else(|_| c.author().to_owned()))
    } else {
        None
    }
}

/// Runs the pre hook (`pre-commit`, or `pre-merge-commit` with `merge_hooks`) and the message
/// hooks, and returns the message they leave. The merge is checked again after each, so a
/// restarted merge's fresh MERGE_MSG isn't overwritten by the message file of the old one.
fn run_hooks_checking_merge(
    repo: &mut git2::Repository,
    message: &str,
    merge: &MergeAtCommit,
    merge_hooks: bool,
    refuse_unchanged: bool,
    hooks: &mut HookOptions<'_>,
) -> Result<HookedMessage, CommitError> {
    let (pre_hook, message_file) = if merge_hooks {
        ("pre-merge-commit", MessageFile::MergeMsg)
    } else {
        ("pre-commit", MessageFile::CommitEditmsg)
    };
    let source = message_source(repo, merge.is_merging);
    let reload_index = run_pre_hook(repo, pre_hook, hooks)?;
    if merge.changed(repo)? {
        return Err(CommitError::MergeChanged);
    }
    // As `git commit`: after `pre-commit`, which may stage something, before the message hooks.
    if refuse_unchanged {
        refuse_unchanged_tree(repo)?;
    }
    let hooked = HookedMessage {
        message: run_message_hooks(repo, message, source, message_file, hooks)?,
        reload_index,
    };
    if merge.changed(repo)? {
        return Err(CommitError::MergeChanged);
    }
    Ok(hooked)
}

/// `git commit`'s refusal of a commit that records HEAD's tree unchanged (an unborn branch: the
/// empty tree), with git's reason (#1349).
fn refuse_unchanged_tree(repo: &git2::Repository) -> Result<(), CommitError> {
    let mut index = repo.index()?;
    index.read(false)?;
    let tree_id = crate::index_marks::committed_tree(repo, &mut index)?;
    let head_tree = match repo.head() {
        Ok(head) => head.peel_to_tree()?.id(),
        Err(error) if error.code() == git2::ErrorCode::UnbornBranch => {
            git2::Oid::hash_object(git2::ObjectType::Tree, &[])?
        }
        Err(error) => return Err(error.into()),
    };
    if tree_id != head_tree {
        return Ok(());
    }
    let entries = crate::status::status(repo).map_err(|error| {
        CommitError::Write(git2::Error::from_str(&format!(
            "failed to read status: {error}"
        )))
    })?;
    let unstaged = entries.iter().any(|entry| {
        !entry.staged && (entry.kind != crate::status::StatusKind::New || entry.intent_to_add)
    });
    let reason = if unstaged {
        NothingToCommit::Unstaged
    } else if entries.iter().any(|entry| !entry.staged) {
        NothingToCommit::UntrackedOnly
    } else {
        NothingToCommit::Clean
    };
    Err(CommitError::NothingToCommit(reason))
}

/// Writes the index's tree as a commit on HEAD, with the merge's parents, the picked author if
/// any, and the hooked message.
fn write_commit(
    repo: &git2::Repository,
    hooks: &mut HookOptions<'_>,
    merge: &MergeAtCommit,
    hooked: &HookedMessage,
    pick_author: Option<&git2::Signature<'_>>,
) -> Result<git2::Oid, CommitError> {
    let mut index = repo.index()?;
    if hooked.reload_index {
        index.read(true)?;
    }
    let tree_id = crate::index_marks::committed_tree(repo, &mut index)?;
    let tree = repo.find_tree(tree_id)?;
    let author = crate::identity::author(repo)?;
    let committer = crate::identity::committer(repo)?;

    let head_parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let merge_parents: Vec<git2::Commit> = merge
        .parent_ids
        .iter()
        .filter_map(|oid| repo.find_commit(*oid).ok())
        .collect();

    let mut parents: Vec<&git2::Commit> = head_parent.iter().collect();
    parents.extend(merge_parents.iter());
    // `git commit` drops the parents another parent already contains (#227).
    if merge.is_merging && !merge_mode_no_ff(repo) {
        parents = reduce_heads(repo, parents);
    }

    // `git commit` concluding a cherry-pick says so (#1406); during a terminal rebase it is the
    // rebase's step.
    let picking = matches!(
        repo.state(),
        git2::RepositoryState::CherryPick | git2::RepositoryState::CherryPickSequence
    );
    create_commit_reporting(
        repo,
        hooks,
        crate::signing::HeadUpdate {
            expected: head_parent.as_ref().map(|commit| commit.id()),
            reflog_operation: if picking {
                "commit (cherry-pick)"
            } else {
                "commit"
            },
        },
        pick_author.unwrap_or(&author),
        &committer,
        &hooked.message,
        &tree,
        &parents,
    )
}

/// After the commit landed, nothing fails it any more (#183): clears the merge, cherry-pick or
/// revert state it concluded and a used SQUASH_MSG, and runs `post-commit` (not after
/// `git merge`'s hooks; the caller runs `post-merge`).
fn finish_commit(
    repo: &git2::Repository,
    is_merging: bool,
    merge_hooks: bool,
    hooks: &mut HookOptions<'_>,
) {
    // Cherry-pick/revert leave CHERRY_PICK_HEAD/REVERT_HEAD + MERGE_MSG behind on conflict; the
    // commit that lands the resolved result is single-parent (HEAD only — they are not merges),
    // but the state files must still be cleared or `repo.state()` stays non-Clean.
    let finishes_pick = picking_now(repo) || reverting_now(repo);
    if is_merging || finishes_pick {
        cleanup_after_commit(repo);
    } else if let Err(error) = remove_if_present(&repo.path().join("MERGE_MSG")) {
        // The message a cherry-pick or revert without committing left (#1350) has been used, as
        // `git commit` removes it after any commit.
        eprintln!(
            "browsitory: the commit was created, but MERGE_MSG could not be removed: {error}"
        );
    }
    // A squash merge's message has been used (or replaced) by this commit.
    if let Err(error) = crate::merge::clear_squash_message(repo) {
        eprintln!(
            "browsitory: the commit was created, but SQUASH_MSG could not be removed: {error}"
        );
    }
    // `git commit` records the resolutions of the conflicts rerere saw (#1404).
    crate::rerere::run(repo);

    if !merge_hooks {
        run_post_commit(repo, hooks);
    }
}

fn remove_if_present(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// A merge is paused for the commit to conclude: libgit2's `Merge` state, or the MERGE_HEAD git
/// writes for a merge step of a terminal `rebase --rebase-merges`, which libgit2 reports as the
/// rebase. `git commit` makes the merge commit in both (#263 review).
fn merging_now(repo: &git2::Repository) -> bool {
    repo.state() == git2::RepositoryState::Merge
        || (crate::repo::terminal_rebase(repo).is_some() && repo.path().join("MERGE_HEAD").exists())
}

/// A cherry-pick is paused for the commit to conclude: libgit2's `CherryPick` states, or the
/// CHERRY_PICK_HEAD of a terminal rebase's step (an empty pick during `rebase -i`). `git commit`
/// keeps the picked commit's author in both (#263 review).
fn picking_now(repo: &git2::Repository) -> bool {
    matches!(
        repo.state(),
        git2::RepositoryState::CherryPick | git2::RepositoryState::CherryPickSequence
    ) || (crate::repo::terminal_rebase(repo).is_some()
        && repo.path().join("CHERRY_PICK_HEAD").exists())
}

/// A revert is paused for the commit to conclude: libgit2's `Revert` states, or a REVERT_HEAD
/// left by a `git revert` started during a terminal rebase, which libgit2 reports as the rebase.
/// `git commit` clears it in both (#263 review).
fn reverting_now(repo: &git2::Repository) -> bool {
    matches!(
        repo.state(),
        git2::RepositoryState::Revert | git2::RepositoryState::RevertSequence
    ) || (crate::repo::terminal_rebase(repo).is_some() && repo.path().join("REVERT_HEAD").exists())
}

/// Every one of `merge_heads` is HEAD or in HEAD's history: the merge was already committed.
fn merge_already_committed(
    repo: &git2::Repository,
    head: Option<git2::Oid>,
    merge_heads: &[git2::Oid],
) -> bool {
    let Some(head) = head else {
        return false;
    };
    !merge_heads.is_empty()
        && merge_heads.iter().all(|merge_head| {
            *merge_head == head || repo.graph_descendant_of(head, *merge_head).unwrap_or(false)
        })
}

/// The index has conflict stages (or can't be read): an operation paused there is still being
/// resolved, never a leftover, whatever HEAD looks like.
/// Read from disk if it changed there (a terminal may have written it).
fn index_conflicted(repo: &git2::Repository) -> bool {
    repo.index()
        .and_then(|mut index| index.read(false).map(|()| index.has_conflicts()))
        .unwrap_or(true)
}

/// A cherry-pick is in progress and HEAD already carries its change (decision D3-A): no conflict
/// stages in the index, one parent, the picked commit's author (name, email and time), and
/// exactly the pick's result on every path it changes cleanly, at least one
/// (`pick::commit_carries_pick` with `Coverage::Exact`). The message isn't compared, since hooks
/// may rewrite it. This is a heuristic, not a proof.
///
/// Two cases match, and both are treated alike on purpose. One is the pick's own commit whose
/// state wasn't cleared (D7-A). The other is the common duplicate pick: `git cherry-pick X` run
/// again in a terminal once HEAD is X's pick stops as empty ("The previous cherry-pick is now
/// empty") and leaves CHERRY_PICK_HEAD. Clearing it then is what `git cherry-pick --skip` does;
/// a terminal sequence keeps its todo (`clear_commit_state`), so `--continue` goes on with the
/// next step. Not recognised (the state stays, the commit takes the picked author as before): a
/// pick with no clean change, and a merge commit picked with a mainline (which parent was used
/// isn't recorded). An error while checking counts as "not a leftover", so the check never
/// blocks a commit.
fn pick_already_committed(repo: &git2::Repository) -> bool {
    if !matches!(
        repo.state(),
        git2::RepositoryState::CherryPick | git2::RepositoryState::CherryPickSequence
    ) || index_conflicted(repo)
    {
        return false;
    }
    let Some(picked) = repo
        .find_reference("CHERRY_PICK_HEAD")
        .ok()
        .and_then(|r| r.peel_to_commit().ok())
    else {
        return false;
    };
    let Ok(head) = repo.head().and_then(|head| head.peel_to_commit()) else {
        return false;
    };
    if head.parent_count() != 1 || picked.parent_count() != 1 {
        return false;
    }
    let Ok(parent) = head.parent_id(0) else {
        return false;
    };
    matches!(
        crate::pick::commit_carries_pick(
            repo,
            &head,
            parent,
            &picked,
            crate::pick::Coverage::Exact
        ),
        Ok(Some(changes)) if changes > 0
    )
}

/// A revert is in progress and HEAD already carries it: no conflict stages in the index, one
/// parent, a message that names the reverted commit as git's revert message does ("This reverts
/// commit <full id>"), and exactly the revert's result on every path it changes cleanly onto
/// HEAD's parent, at least one (`pick::commit_carries_revert`). A heuristic like
/// `pick_already_committed`: the author can't tell (a revert is authored by the user), so the
/// message line takes its place, and a commit that undoes the same change by hand is not taken
/// for the revert. It matches the revert's own commit (D7-A) and a duplicate `git revert X` that
/// stopped as empty, treated like `git revert --skip`. Not recognised (the state stays and the
/// commit finishes the revert, as before): a revert of a merge commit (the mainline used isn't
/// recorded), a message hook that dropped the line, and any error while checking. The message
/// is checked before the in-memory revert, so a paused revert costs little.
fn revert_already_committed(repo: &git2::Repository) -> bool {
    if !matches!(
        repo.state(),
        git2::RepositoryState::Revert | git2::RepositoryState::RevertSequence
    ) || index_conflicted(repo)
    {
        return false;
    }
    let Some(reverted) = repo
        .find_reference("REVERT_HEAD")
        .ok()
        .and_then(|r| r.peel_to_commit().ok())
    else {
        return false;
    };
    let Ok(head) = repo.head().and_then(|head| head.peel_to_commit()) else {
        return false;
    };
    if head.parent_count() != 1 || reverted.parent_count() != 1 {
        return false;
    }
    let names_it = String::from_utf8_lossy(head.message_bytes())
        .contains(&format!("This reverts commit {}", reverted.id()));
    names_it
        && matches!(
            crate::pick::commit_carries_revert(repo, &head, &reverted),
            Ok(Some(changes)) if changes > 0
        )
}

/// A merge is in progress, the index has no conflict stages, and every one of its `MERGE_HEAD`
/// commits is already in HEAD's history (`merge_already_committed`). Reads MERGE_HEAD from the
/// file, so `&Repository` is enough; an unreadable file counts as "not a leftover".
fn merge_leftover(repo: &git2::Repository) -> bool {
    if repo.state() != git2::RepositoryState::Merge || index_conflicted(repo) {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(repo.path().join("MERGE_HEAD")) else {
        return false;
    };
    let Ok(heads) = text
        .split_whitespace()
        .map(git2::Oid::from_str)
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    merge_already_committed(repo, head_commit_id(repo), &heads)
}

/// The merge, cherry-pick or revert git shows as paused is a leftover: HEAD already carries its
/// change and only its state files are left, as when the cleanup after the operation's own
/// commit failed (D7-A) or a duplicate pick/revert stopped as empty. git has no such notion: it
/// takes any `MERGE_HEAD`, `CHERRY_PICK_HEAD` or `REVERT_HEAD` for an operation in progress.
/// Browsitory clears a leftover before the next commit or amend (for a duplicate pick, the
/// outcome of `--skip`), never state the index still has conflicts for, and never state HEAD
/// doesn't carry by the checks above (#240). The merge check is a history walk; the pick and
/// revert checks compare cheap fields (author and time, or the message line) before they do an
/// in-memory pick or revert, so `head_info` can call this on every refresh while one is paused.
pub(crate) fn leftover_operation(repo: &git2::Repository) -> bool {
    merge_leftover(repo) || pick_already_committed(repo) || revert_already_committed(repo)
}

/// Clears a leftover (`leftover_operation`) as `git commit` does after the operation's own
/// commit. `Ok(false)`: there was none. A leftover that can't be cleared is the matching
/// `Leftover…State` error.
fn clear_leftover(repo: &git2::Repository) -> Result<bool, CommitError> {
    let error = if merge_leftover(repo) {
        CommitError::LeftoverMergeState
    } else if pick_already_committed(repo) {
        CommitError::LeftoverPickState
    } else if revert_already_committed(repo) {
        CommitError::LeftoverRevertState
    } else {
        return Ok(false);
    };
    clear_commit_state(repo).map_err(|_| error)?;
    Ok(true)
}

/// `MERGE_MODE` says `no-ff` (`git merge --no-ff`): the commit keeps every parent, as with git.
fn merge_mode_no_ff(repo: &git2::Repository) -> bool {
    std::fs::read_to_string(repo.path().join("MERGE_MODE")).is_ok_and(|mode| mode == "no-ff")
}

/// git's `reduce_heads`: `parents` without repeats and without any commit another one of them
/// already has in its history, in their order. An error while checking keeps the commit.
fn reduce_heads<'a, 'r>(
    repo: &git2::Repository,
    parents: Vec<&'a git2::Commit<'r>>,
) -> Vec<&'a git2::Commit<'r>> {
    let mut unique: Vec<&git2::Commit> = Vec::with_capacity(parents.len());
    for parent in parents {
        if !unique.iter().any(|kept| kept.id() == parent.id()) {
            unique.push(parent);
        }
    }
    let contained = |commit: &git2::Commit| {
        unique.iter().any(|other| {
            other.id() != commit.id()
                && repo
                    .graph_descendant_of(other.id(), commit.id())
                    .unwrap_or(false)
        })
    };
    unique
        .iter()
        .copied()
        .filter(|commit| !contained(commit))
        .collect()
}

/// `MERGE_HEAD`'s commits, in order.
fn merge_heads(repo: &mut git2::Repository) -> Result<Vec<git2::Oid>, git2::Error> {
    // A terminal `rebase --rebase-merges` writes MERGE_HEAD without a final newline, which
    // libgit2's `mergehead_foreach` rejects ("no EOL"); git reads it either way (#263 review).
    let path = repo.path().join("MERGE_HEAD");
    if std::fs::symlink_metadata(&path).is_err() {
        let mut heads = Vec::new();
        repo.mergehead_foreach(|oid| {
            heads.push(*oid);
            true
        })?;
        return Ok(heads);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| git2::Error::from_str(&format!("can't read MERGE_HEAD: {error}")))?;
    text.split_whitespace().map(git2::Oid::from_str).collect()
}

fn head_commit_id(repo: &git2::Repository) -> Option<git2::Oid> {
    repo.head()
        .ok()
        .and_then(|head| head.peel_to_commit().ok())
        .map(|commit| commit.id())
}

/// `signing::create_commit_with`, bounded by the commit's cancel check. While a signing program
/// runs, the hook reporter sees a `"signing"` pseudo-hook (started/finished, reported as
/// `NotInstalled` so nothing logs it): the commit box shows "Waiting for the signing program…"
/// with the hooks' Cancel button (#110).
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_commit_reporting(
    repo: &git2::Repository,
    hooks: &mut HookOptions<'_>,
    head_update: crate::signing::HeadUpdate<'_>,
    author: &git2::Signature<'_>,
    committer: &git2::Signature<'_>,
    message: &str,
    tree: &git2::Tree<'_>,
    parents: &[&git2::Commit<'_>],
) -> Result<git2::Oid, CommitError> {
    Ok(create_signed_reporting(
        repo,
        hooks,
        Some(head_update),
        author,
        committer,
        message,
        tree,
        parents,
    )?)
}

/// `create_commit_reporting` with the signing program's own error, for callers with an error
/// type of their own (a rebase step, #151).
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_signed_reporting(
    repo: &git2::Repository,
    hooks: &mut HookOptions<'_>,
    head_update: Option<crate::signing::HeadUpdate<'_>>,
    author: &git2::Signature<'_>,
    committer: &git2::Signature<'_>,
    message: &str,
    tree: &git2::Tree<'_>,
    parents: &[&git2::Commit<'_>],
) -> Result<git2::Oid, crate::signing::SignError> {
    const SIGNING: &str = "signing";
    let signing = matches!(crate::signing::signing_config(repo), Ok(Some(_)));
    if signing {
        if let Some(reporter) = hooks.reporter.as_mut() {
            reporter.started(SIGNING);
        }
    }
    let never = || false;
    let result = crate::signing::create_commit_with(
        repo,
        head_update,
        author,
        committer,
        message,
        tree,
        parents,
        &crate::signing::SignOptions {
            cancel: hooks.cancel.unwrap_or(&never),
            timeout: crate::signing::SIGN_TIMEOUT,
        },
    );
    if signing {
        if let Some(reporter) = hooks.reporter.as_mut() {
            reporter.finished(SIGNING, &Ok(hooks::HookOutcome::NotInstalled));
        }
    }
    result
}

/// Rewrites HEAD's commit with the current index tree and `message`, keeping its parents and
/// author (or, with `author`, replacing the author's name and email but keeping its time);
/// committer becomes the committer identity. An invalid `author` (blank, or `<`, `>`, control
/// characters, or whitespace in the email) is `InvalidAuthor`, checked before anything runs. Works on a branch (the branch ref moves) or a
/// detached HEAD. Refused while any operation (merge, cherry-pick, revert, rebase) is paused,
/// since amending then would silently drop that operation's extra state. Goes through `signing::create_commit`, so it is signed when `commit.gpgSign`
/// asks for it. Runs the commit hooks exactly as `commit` does.
pub fn amend_head(
    repo: &git2::Repository,
    message: &str,
    author: Option<&SignatureInput>,
    hooks: HookOptions<'_>,
) -> Result<String, CommitError> {
    rewrite_head(repo, message, author, hooks, false)
}

/// Reword… on HEAD (#981): rewrites HEAD's commit with `message` only, like
/// `git commit --amend --only`: the tree stays HEAD's, so staged changes stay staged and out of
/// the commit. Otherwise as `amend_head` (author kept, refusals, hooks, signing).
pub fn reword_head(
    repo: &git2::Repository,
    message: &str,
    hooks: HookOptions<'_>,
) -> Result<String, CommitError> {
    rewrite_head(repo, message, None, hooks, true)
}

/// `amend_head` and `reword_head`: `keep_tree` keeps HEAD's tree instead of the index's.
fn rewrite_head(
    repo: &git2::Repository,
    message: &str,
    author: Option<&SignatureInput>,
    mut hooks: HookOptions<'_>,
    keep_tree: bool,
) -> Result<String, CommitError> {
    let author = match author {
        Some(author) => Some(valid_author(author).ok_or(CommitError::InvalidAuthor)?),
        None => None,
    };
    require_identity(repo)?;
    crate::repo::check_no_terminal_rebase(repo)?;
    // `git commit --amend` refuses during a merge or cherry-pick. A leftover of one whose commit
    // already landed (HEAD is that commit) is cleared first instead, as the next commit does
    // (#240); an operation still in progress is refused.
    if !crate::repo::no_operation(repo) && !clear_leftover(repo)? {
        return Err(CommitError::OperationInProgress);
    }
    let head = match repo.head() {
        Ok(head) => head.peel_to_commit()?,
        Err(error) if error.code() == git2::ErrorCode::UnbornBranch => {
            return Err(CommitError::NothingToAmend)
        }
        Err(error) => return Err(error.into()),
    };
    let cleanup = MessageCleanup::for_commit(repo);
    let mut hooked = run_commit_hooks(
        repo,
        &cleanup.before_hooks(message),
        "pre-commit",
        "message",
        MessageFile::CommitEditmsg,
        &mut hooks,
    )?;
    hooked.message = cleanup.finish(&hooked.message)?;
    let tree = if keep_tree {
        head.tree()?
    } else {
        let mut index = repo.index()?;
        if hooked.reload_index {
            index.read(true)?;
        }
        let tree_id = crate::index_marks::committed_tree(repo, &mut index)?;
        repo.find_tree(tree_id)?
    };
    let committer = crate::identity::committer(repo)?;
    // Like `git commit --amend --author`: the new name and email, the original author time.
    let author = match author {
        Some((name, email)) => git2::Signature::new(name, email, &head.author().when())?,
        None => crate::message_text::author(&head)?,
    };
    let parents: Vec<git2::Commit> = head.parents().collect();
    let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
    let oid = create_commit_reporting(
        repo,
        &mut hooks,
        crate::signing::HeadUpdate {
            expected: Some(head.id()),
            reflog_operation: "commit (amend)",
        },
        &author,
        &committer,
        &hooked.message,
        &tree,
        &parent_refs,
    )?;
    run_post_commit(repo, &mut hooks);
    // After post-commit, as `git commit --amend` runs them (#1360).
    hooks::run_post_rewrite(repo, "amend", &[(head.id(), oid)], &mut hooks);
    Ok(oid.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn co(value: &str) -> Trailer {
        Trailer {
            key: "Co-authored-by".into(),
            value: value.into(),
        }
    }

    const ADA: &str = "Ada <ada@x.org>";

    // #1350: `git cherry-pick -x`'s line, placed as git places it.
    #[test]
    fn the_origin_line_follows_a_message_without_a_final_line_break_after_a_blank_line() {
        let id = git2::Oid::from_str("1111111111111111111111111111111111111111").unwrap();
        assert_eq!(
            append_origin("subject", id),
            format!("subject\n\n(cherry picked from commit {id})\n")
        );
    }

    #[test]
    fn the_origin_line_joins_a_trailer_block_right_after_the_subject() {
        let id = git2::Oid::from_str("1111111111111111111111111111111111111111").unwrap();
        assert_eq!(
            append_origin("subject\n\nReviewed-by: A <a@x>\n", id),
            format!("subject\n\nReviewed-by: A <a@x>\n(cherry picked from commit {id})\n")
        );
        // The subject paragraph alone is never a trailer block.
        assert_eq!(
            append_origin("Reviewed-by: A <a@x>\n", id),
            format!("Reviewed-by: A <a@x>\n\n(cherry picked from commit {id})\n")
        );
    }

    #[test]
    fn no_trailers_leaves_the_message_unchanged() {
        assert_eq!(
            append_trailers("Fix bug  \n\n", &[]).unwrap(),
            "Fix bug  \n\n"
        );
        assert_eq!(append_trailers("", &[]).unwrap(), "");
    }

    #[test]
    fn trailers_go_after_a_blank_line() {
        assert_eq!(
            append_trailers("Fix bug\n", &[co(ADA)]).unwrap(),
            "Fix bug\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
        assert_eq!(
            append_trailers("Fix bug", &[co(ADA)]).unwrap(),
            "Fix bug\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
        assert_eq!(
            append_trailers(
                "Fix bug\n\nBody text.\n\n\n",
                &[co(ADA), co("Bob <bob@x.org>")]
            )
            .unwrap(),
            "Fix bug\n\nBody text.\n\nCo-authored-by: Ada <ada@x.org>\nCo-authored-by: Bob <bob@x.org>\n"
        );
        assert!(matches!(
            append_trailers("  \n", &[co(ADA)]),
            Err(CommitError::EmptyMessage)
        ));
    }

    #[test]
    fn an_existing_trailer_block_is_extended() {
        assert_eq!(
            append_trailers("Fix\n\nBody\n\nSigned-off-by: Me <me@x.org>\n", &[co(ADA)]).unwrap(),
            "Fix\n\nBody\n\nSigned-off-by: Me <me@x.org>\nCo-authored-by: Ada <ada@x.org>\n"
        );
        // A continuation line belongs to the trailer above it.
        assert_eq!(
            append_trailers("Fix\n\nNote: long\n  wrapped\n", &[co(ADA)]).unwrap(),
            "Fix\n\nNote: long\n  wrapped\nCo-authored-by: Ada <ada@x.org>\n"
        );
    }

    #[test]
    fn duplicates_are_skipped() {
        let message = "Fix\n\nCo-authored-by: Ada <ada@x.org>\n";
        assert_eq!(append_trailers(message, &[co(ADA)]).unwrap(), message);
        // Key case and spacing don't make a different trailer, as in `git interpret-trailers`.
        let message = "Fix\n\nco-authored-by:Ada <ada@x.org>\n";
        assert_eq!(append_trailers(message, &[co(ADA)]).unwrap(), message);
        // Value case doesn't either: git compares trailer values with `strcasecmp`.
        let message = "Fix\n\nCo-authored-by: ADA <ADA@x.org>\n";
        assert_eq!(append_trailers(message, &[co(ADA)]).unwrap(), message);
        // Twice in one call: added once.
        assert_eq!(
            append_trailers("Fix\n", &[co(ADA), co(" Ada <ada@x.org> ")]).unwrap(),
            "Fix\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
        // The same text in the body is not a trailer, so it doesn't count.
        assert_eq!(
            append_trailers("Co-authored-by: Ada <ada@x.org>\n", &[co(ADA)]).unwrap(),
            "Co-authored-by: Ada <ada@x.org>\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
    }

    #[test]
    fn a_paragraph_mixing_text_and_trailers_is_not_a_trailer_block() {
        assert_eq!(
            append_trailers("Fix\n\nBody\nKey: v\n", &[co(ADA)]).unwrap(),
            "Fix\n\nBody\nKey: v\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
    }

    #[test]
    fn a_one_paragraph_message_that_looks_like_a_trailer_is_still_the_subject() {
        assert_eq!(
            append_trailers("fix: crash on start\n", &[co(ADA)]).unwrap(),
            "fix: crash on start\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
    }

    #[test]
    fn hash_lines_are_message_text_and_trailers_go_last() {
        // Browsitory never strips `#` lines, so they stay where the user put them.
        assert_eq!(
            append_trailers("Fix crash\n\n#123\n", &[co(ADA)]).unwrap(),
            "Fix crash\n\n#123\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
        assert_eq!(
            append_trailers("Subject\n# not a comment\n", &[co(ADA)]).unwrap(),
            "Subject\n# not a comment\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
        assert_eq!(
            append_trailers("Subject\n\nSigned-off-by: A <a@x>\n# note\n", &[co(ADA)]).unwrap(),
            "Subject\n\nSigned-off-by: A <a@x>\n# note\n\nCo-authored-by: Ada <ada@x.org>\n"
        );
    }

    #[test]
    fn invalid_trailers_are_refused() {
        for (key, value) in [
            ("Bad key", "v"),
            ("", "v"),
            ("-lead", "v"),
            ("Key:", "v"),
            ("Kéy", "v"),
            ("Key", "  "),
            ("Key", "a\nb"),
            ("Key", "a\rb"),
            ("Key", "a\0b"),
        ] {
            let t = Trailer {
                key: key.into(),
                value: value.into(),
            };
            assert!(
                matches!(
                    append_trailers("x", &[t]),
                    Err(CommitError::InvalidTrailer(_))
                ),
                "{key:?} {value:?}"
            );
        }
        assert_eq!(
            CommitError::InvalidTrailer("Bad key: v".into()).to_string(),
            "Invalid trailer \"Bad key: v\"."
        );
    }
}
