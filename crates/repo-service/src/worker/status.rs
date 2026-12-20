use super::{Command, ReadHandle, WorkerHandle};
use crate::wire::ErrorDto;
use git_core::blame::BlameLine;
use git_core::commit_stats::{commit_stats_batch, CommitStatsEntry, StatsBudget};
use git_core::diff::DiffHunk;
use git_core::graph::{GraphCommit, GraphSelection, WalkCache};
use git_core::status::StatusEntry;
use std::sync::mpsc::Sender;

pub(super) fn get_status(
    repo: &git2::Repository,
    reply: Sender<Result<Vec<StatusEntry>, ErrorDto>>,
) {
    let _ =
        reply.send(git_core::status::status_refreshing_index(repo).map_err(ErrorDto::from_error));
}

pub(super) fn list_untracked_folder(
    repo: &git2::Repository,
    folder: &str,
    reply: Sender<Result<Vec<StatusEntry>, ErrorDto>>,
) {
    let _ = reply
        .send(git_core::status::untracked_folder_files(repo, folder).map_err(ErrorDto::from_error));
}

pub(super) fn get_status_with_stamp(
    repo: &git2::Repository,
    reply: Sender<Result<git_core::change_stamp::StatusWithStamp, ErrorDto>>,
) {
    let _ =
        reply.send(git_core::change_stamp::status_with_stamp(repo).map_err(ErrorDto::from_error));
}

pub(super) fn get_change_stamp(
    repo: &git2::Repository,
    reply: Sender<Result<git_core::change_stamp::ChangeStamp, ErrorDto>>,
) {
    let _ = reply.send(git_core::change_stamp::change_stamp(repo).map_err(ErrorDto::from_error));
}

/// A page of the graph; without a cursor but with `loaded` rows, a refresh that continues
/// them when the walk cache can (#835).
#[allow(clippy::too_many_arguments)]
pub(super) fn get_commit_graph(
    repo: &git2::Repository,
    cache: &mut WalkCache,
    limit: usize,
    selection: GraphSelection,
    cursor: Option<String>,
    loaded: Option<git_core::graph::LoadedGraph>,
    reply: Sender<Result<git_core::graph::GraphPage, ErrorDto>>,
) {
    let page = match (&cursor, &loaded) {
        (None, Some(loaded)) => {
            git_core::graph::graph_refresh_cached(repo, cache, &selection, loaded, limit)
        }
        _ => git_core::graph::graph_page_cached(repo, cache, &selection, cursor.as_deref(), limit),
    };
    let _ = reply.send(page.map_err(ErrorDto::from_error));
}

pub(super) fn locate_commit(
    repo: &git2::Repository,
    cache: &mut WalkCache,
    revision: String,
    selection: GraphSelection,
    reply: Sender<Result<Option<git_core::locate::CommitLocation>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::locate::locate_commit_cached(repo, cache, &revision, &selection)
            .map_err(ErrorDto::from_error),
    );
}

/// The commits merge `merge_id` brought in, at most `limit` (#617): a collapsed merge expanded.
pub(super) fn get_merged_commits(
    repo: &git2::Repository,
    cache: &mut WalkCache,
    merge_id: String,
    limit: usize,
    reply: Sender<Result<Vec<GraphCommit>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::graph::merged_commits_cached(repo, cache, &merge_id, limit)
            .map_err(ErrorDto::from_error),
    );
}

/// With `staged` and `old_path` (a staged rename), the HEAD → index diff of both paths with
/// rename detection, so only the edits show (#137).
pub(super) fn get_working_diff(
    repo: &git2::Repository,
    path: String,
    staged: bool,
    opts: git_core::diff::DiffOptions,
    old_path: Option<String>,
    reply: Sender<Result<Vec<DiffHunk>, ErrorDto>>,
) {
    let result = match old_path.filter(|_| staged) {
        Some(old_path) => git_core::diff::staged_rename_diff(repo, &old_path, &path, &opts),
        None => git_core::diff::working_diff(repo, &path, staged, &opts),
    };
    let _ = reply.send(result.map_err(ErrorDto::from_error));
}

pub(super) fn get_commit_diff(
    repo: &git2::Repository,
    commit_id: String,
    path: String,
    opts: git_core::diff::DiffOptions,
    reply: Sender<Result<Vec<DiffHunk>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::diff::commit_diff(repo, &commit_id, &path, &opts).map_err(ErrorDto::from_error),
    );
}

pub(super) fn get_commit_files(
    repo: &git2::Repository,
    commit_id: String,
    reply: Sender<Result<git_core::diff::CommitFiles, ErrorDto>>,
) {
    let _ = reply
        .send(git_core::diff::commit_changed_files(repo, &commit_id).map_err(ErrorDto::from_error));
}

/// The line counts of `commit_ids` (#620), within the default budget so a batch can't hold the
/// worker long: the commits it didn't reach are left out, and the caller asks again.
pub(super) fn get_commit_stats(
    repo: &git2::Repository,
    commit_ids: Vec<String>,
    with_files: bool,
    reply: Sender<Result<Vec<CommitStatsEntry>, ErrorDto>>,
) {
    let entries = commit_stats_batch(repo, &commit_ids, with_files, StatsBudget::default());
    let _ = reply.send(Ok(entries));
}

pub(super) fn get_commit_signature(
    repo: &git2::Repository,
    commit_id: String,
    reply: Sender<Result<git_core::signing::CommitSignature, ErrorDto>>,
) {
    let _ = reply
        .send(git_core::signing::verify_commit(repo, &commit_id).map_err(ErrorDto::from_error));
}

pub(super) fn get_tag_signature(
    repo: &git2::Repository,
    tag_name: String,
    reply: Sender<Result<git_core::signing::CommitSignature, ErrorDto>>,
) {
    let _ =
        reply.send(git_core::signing::verify_tag(repo, &tag_name).map_err(ErrorDto::from_error));
}

/// How long `get_commit_details` may spend checking which branches and tags contain a commit
/// (#641); the rest are left unchecked and the answer says it is incomplete.
const CONTAINMENT_BUDGET: std::time::Duration = std::time::Duration::from_millis(300);

/// Author, committer and the refs that contain `commit_id` (#641).
pub(super) fn get_commit_details(
    repo: &git2::Repository,
    commit_id: String,
    reply: Sender<Result<git_core::commit_details::CommitDetails, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::commit_details::commit_details(repo, &commit_id, CONTAINMENT_BUDGET)
            .map_err(ErrorDto::from_error),
    );
}

pub(super) fn get_commit_message(
    repo: &git2::Repository,
    commit_id: String,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ =
        reply.send(git_core::graph::commit_message(repo, &commit_id).map_err(ErrorDto::from_error));
}

pub(super) fn get_blame(
    repo: &git2::Repository,
    commit_id: String,
    path: String,
    reply: Sender<Result<Vec<BlameLine>, ErrorDto>>,
) {
    let _ = reply
        .send(git_core::blame::blame_file(repo, &commit_id, &path).map_err(ErrorDto::from_error));
}

/// How long one file or line history call walks before it answers what it found (#860), like a
/// search page's budget: a long walk shares the worker, and the next call continues it.
pub(super) const HISTORY_BUDGET: std::time::Duration = std::time::Duration::from_millis(250);

pub(super) fn get_file_history(
    repo: &git2::Repository,
    cache: &mut git_core::graph::WalkCache,
    path: String,
    limit: usize,
    reply: Sender<Result<git_core::history::FileHistoryPage, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::history::file_history_cached(repo, cache, &path, limit, HISTORY_BUDGET)
            .map_err(ErrorDto::from_error),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn get_line_history(
    repo: &git2::Repository,
    cache: &mut git_core::graph::WalkCache,
    revision: String,
    path: String,
    start_line: usize,
    end_line: usize,
    limit: usize,
    reply: Sender<Result<git_core::line_history::LineHistory, ErrorDto>>,
) {
    let lines = git_core::line_history::LineRange {
        start: start_line,
        end: end_line,
    };
    let _ = reply.send(
        git_core::line_history::line_history_cached(
            repo,
            cache,
            &revision,
            &path,
            lines,
            limit,
            HISTORY_BUDGET,
        )
        .map_err(ErrorDto::from_error),
    );
}

pub(super) fn get_commit_rename_diff(
    repo: &git2::Repository,
    commit_id: String,
    old_path: String,
    new_path: String,
    opts: git_core::diff::DiffOptions,
    reply: Sender<Result<Vec<DiffHunk>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::diff::commit_rename_diff(repo, &commit_id, &old_path, &new_path, &opts)
            .map_err(ErrorDto::from_error),
    );
}

pub(super) fn stage_file(
    repo: &git2::Repository,
    path: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(git_core::stage::stage_file(repo, &path).map_err(ErrorDto::from_error));
}

pub(super) fn unstage_file(
    repo: &git2::Repository,
    path: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(git_core::stage::unstage_file(repo, &path).map_err(ErrorDto::from_error));
}

pub(super) fn stage_paths(
    repo: &git2::Repository,
    paths: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(git_core::stage::stage_paths(repo, &paths).map_err(ErrorDto::from_error));
}

pub(super) fn unstage_paths(
    repo: &git2::Repository,
    paths: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(git_core::stage::unstage_paths(repo, &paths).map_err(ErrorDto::from_error));
}

pub(super) fn stage_hunk(
    repo: &git2::Repository,
    path: String,
    (old_start, new_start): (u32, u32),
    hunk: git_core::diff::HunkOptions,
    expected_lines: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::stage::stage_shown_hunk(repo, &path, old_start, new_start, hunk, &expected_lines)
            .map_err(ErrorDto::from_error),
    );
}

pub(super) fn unstage_hunk(
    repo: &git2::Repository,
    path: String,
    (old_start, new_start): (u32, u32),
    hunk: git_core::diff::HunkOptions,
    expected_lines: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::stage::unstage_shown_hunk(
            repo,
            &path,
            old_start,
            new_start,
            hunk,
            &expected_lines,
        )
        .map_err(ErrorDto::from_error),
    );
}

pub(super) fn read_staged_text(
    repo: &git2::Repository,
    path: String,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ =
        reply.send(git_core::stage::read_staged_text(repo, &path).map_err(ErrorDto::from_error));
}

pub(super) fn write_staged_text(
    repo: &git2::Repository,
    path: String,
    expected: String,
    text: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::stage::write_staged_text(repo, &path, &expected, &text)
            .map_err(ErrorDto::from_error),
    );
}

pub(super) fn discard_hunk(
    repo: &git2::Repository,
    path: String,
    (old_start, new_start): (u32, u32),
    hunk: git_core::diff::HunkOptions,
    expected_lines: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::stage::discard_shown_hunk(
            repo,
            &path,
            old_start,
            new_start,
            hunk,
            &expected_lines,
        )
        .map_err(ErrorDto::from_error),
    );
}

// Mirrors its `Command` variant field for field.
#[allow(clippy::too_many_arguments)]
pub(super) fn stage_lines(
    repo: &git2::Repository,
    path: String,
    old_start: u32,
    new_start: u32,
    hunk: git_core::diff::HunkOptions,
    line_indices: Vec<u32>,
    expected_lines: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::stage::stage_lines(
            repo,
            &path,
            old_start,
            new_start,
            hunk,
            &line_indices,
            &expected_lines,
        )
        .map_err(ErrorDto::from_error),
    );
}

// Mirrors its `Command` variant field for field.
#[allow(clippy::too_many_arguments)]
pub(super) fn unstage_lines(
    repo: &git2::Repository,
    path: String,
    old_start: u32,
    new_start: u32,
    hunk: git_core::diff::HunkOptions,
    line_indices: Vec<u32>,
    expected_lines: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::stage::unstage_lines(
            repo,
            &path,
            old_start,
            new_start,
            hunk,
            &line_indices,
            &expected_lines,
        )
        .map_err(ErrorDto::from_error),
    );
}

// Mirrors its `Command` variant field for field.
#[allow(clippy::too_many_arguments)]
pub(super) fn discard_lines(
    repo: &git2::Repository,
    path: String,
    old_start: u32,
    new_start: u32,
    hunk: git_core::diff::HunkOptions,
    line_indices: Vec<u32>,
    expected_lines: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::stage::discard_lines(
            repo,
            &path,
            old_start,
            new_start,
            hunk,
            &line_indices,
            &expected_lines,
        )
        .map_err(ErrorDto::from_error),
    );
}

pub(super) fn discard_file(
    repo: &git2::Repository,
    path: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(git_core::stage::discard_file(repo, &path).map_err(ErrorDto::from_error));
}

pub(super) fn discard_all_unstaged(
    repo: &git2::Repository,
    paths: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply
        .send(git_core::stage::discard_all_unstaged(repo, &paths).map_err(ErrorDto::from_error));
}

pub(super) fn ignore_path(
    repo: &git2::Repository,
    pattern: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(git_core::stage::ignore_path(repo, &pattern).map_err(ErrorDto::from_error));
}

pub(super) fn ignore_paths(
    repo: &git2::Repository,
    patterns: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ =
        reply.send(git_core::stage::ignore_paths(repo, &patterns).map_err(ErrorDto::from_error));
}

pub(super) fn exclude_paths(
    repo: &git2::Repository,
    patterns: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ =
        reply.send(git_core::stage::exclude_paths(repo, &patterns).map_err(ErrorDto::from_error));
}

pub(super) fn stop_tracking(
    repo: &git2::Repository,
    paths: Vec<String>,
    ignore: Option<(git_core::index_actions::IgnoreFile, Vec<String>)>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let ignore = ignore
        .as_ref()
        .map(|(file, patterns)| (*file, patterns.as_slice()));
    let _ = reply.send(
        git_core::index_actions::stop_tracking(repo, &paths, ignore).map_err(ErrorDto::from_error),
    );
}

pub(super) fn set_executable(
    repo: &git2::Repository,
    paths: Vec<String>,
    executable: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::index_actions::set_executable(repo, &paths, executable)
            .map_err(ErrorDto::from_error),
    );
}

/// The reply both commit and amend send: a hook failure is an outcome the UI renders, every
/// other failure stays an error message.
pub(super) fn commit_reply(
    result: Result<String, git_core::commit::CommitError>,
) -> Result<git_core::commit::CommitOutcome, ErrorDto> {
    use git_core::commit::{CommitError, CommitOutcome};
    match result {
        Ok(commit_id) => Ok(CommitOutcome::Committed { commit_id }),
        Err(CommitError::HookFailed { hook, output }) => {
            Ok(CommitOutcome::HookFailed { hook, output })
        }
        Err(error) => Err(ErrorDto::from_error(error)),
    }
}

/// `message` with the committer's sign-off when `sign_off` (#1299).
pub(super) fn signed_off(
    repo: &git2::Repository,
    message: String,
    sign_off: bool,
) -> Result<String, git_core::commit::CommitError> {
    if sign_off {
        git_core::commit::append_signoff(repo, &message)
    } else {
        Ok(message)
    }
}

/// [`commit_with_options`] with the default options; for the hook tests, which run on Unix.
#[cfg(all(test, unix))]
#[allow(clippy::too_many_arguments)]
pub(super) fn commit(
    repo: &mut git2::Repository,
    message: String,
    no_verify: bool,
    trailers: Vec<git_core::commit::Trailer>,
    sign_off: bool,
    set: git_core::commit::CommitHookSet,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
    reply: Sender<Result<git_core::commit::CommitOutcome, ErrorDto>>,
) -> bool {
    commit_with_options(
        repo,
        message,
        no_verify,
        trailers,
        sign_off,
        git_core::commit::CommitOptions::default(),
        set,
        false,
        op,
        events,
        reply,
    )
}

/// Commits and replies; returns whether a commit landed. With `CommitHookSet::CleanMerge` (the
/// loop remembers this exact merge as clean, see `merge::CleanMerge`) it runs `git merge`'s
/// hooks and, once the commit landed, `post-merge 0`; both only if the merge is still in
/// progress when the commit starts. `post-merge` runs on the commit's operation, before the
/// reply: reported (the commit box shows it running) and cancellable like `post-commit` (#178).
/// Its result, a cancel included, never changes the outcome, and "Skip hooks" doesn't skip it
/// (as `git merge --no-verify`).
/// `options`: Commit all or a commit with no changes (#1349). `pull_merge`: the clean merge is
/// a pull's; once its commit landed (and after `post-merge`) the submodules move as after
/// `git pull`'s merge commit (#1411). A submodule that can't is the reply's error: the commit
/// stands.
#[allow(clippy::too_many_arguments)]
pub(super) fn commit_with_options(
    repo: &mut git2::Repository,
    message: String,
    no_verify: bool,
    trailers: Vec<git_core::commit::Trailer>,
    sign_off: bool,
    options: git_core::commit::CommitOptions,
    set: git_core::commit::CommitHookSet,
    pull_merge: bool,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
    reply: Sender<Result<git_core::commit::CommitOutcome, ErrorDto>>,
) -> bool {
    let cancel = op.cancel_check();
    let mut reporter = super::hooks::ChannelHookReporter {
        events,
        operation_id: op.id.clone(),
        source: super::hooks::HookSource::Commit,
    };
    // Before the hooks, so `prepare-commit-msg`/`commit-msg` see them (`git commit --trailer`,
    // `-s`). The sign-off goes after the co-authors (#1299).
    let result = git_core::commit::append_trailers_for(repo, &message, &trailers)
        .and_then(|message| signed_off(repo, message, sign_off))
        .and_then(|message| {
            git_core::commit::commit_configured(
                repo,
                &message,
                set,
                options,
                git_core::hooks::HookOptions {
                    no_verify,
                    cancel: Some(&cancel),
                    reporter: Some(&mut reporter),
                    ..Default::default()
                },
            )
        });
    let committed = result.is_ok();
    // Only when `git merge`'s hooks really ran: the merge may have been aborted (another
    // window, a terminal) between the loop choosing `set` and the commit. The cancel flag is the
    // commit's: a Cancel that landed after the last pre hook but before the commit stops
    // post-merge at once (still reported); the commit stands either way.
    if result.as_ref().is_ok_and(|committed| committed.merge_hooks) {
        super::hooks::run_post_hook_reported(
            repo,
            "post-merge",
            &["0"],
            &mut git_core::hooks::HookOptions {
                cancel: Some(&cancel),
                reporter: Some(&mut reporter),
                ..Default::default()
            },
        );
    }
    let concluded_pull = pull_merge && result.as_ref().is_ok_and(|committed| committed.merge_hooks);
    let mut answer = commit_reply(result.map(|committed| committed.commit_id));
    if concluded_pull {
        if let Err(error) = git_core::merge::update_submodules_after_pull(repo) {
            answer = Err(ErrorDto::from_error(error));
        }
    }
    op.clear();
    let _ = reply.send(answer);
    committed
}

impl WorkerHandle {
    pub fn stage_file(&self, path: String) -> Result<(), ErrorDto> {
        self.request(|tx| Command::StageFile { path, reply: tx })
    }

    pub fn unstage_file(&self, path: String) -> Result<(), ErrorDto> {
        self.request(|tx| Command::UnstageFile { path, reply: tx })
    }

    /// Stages `paths` as one undo step; on a failure none of them is staged (#528).
    pub fn stage_paths(&self, paths: Vec<String>) -> Result<(), ErrorDto> {
        self.request(|tx| Command::StagePaths { paths, reply: tx })
    }

    /// Unstages `paths` as one undo step; on a failure none of them is unstaged (#528).
    pub fn unstage_paths(&self, paths: Vec<String>) -> Result<(), ErrorDto> {
        self.request(|tx| Command::UnstagePaths { paths, reply: tx })
    }

    /// `expected_lines`: the hunk's lines as displayed; refused, changing nothing, when the
    /// hunk no longer reads like that (#1494).
    pub fn stage_hunk(
        &self,
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        expected_lines: Vec<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::StageHunk {
            path,
            old_start,
            new_start,
            hunk,
            expected_lines,
            reply: tx,
        })
    }

    /// `expected_lines`: the hunk's lines as displayed; refused, changing nothing, when the
    /// hunk no longer reads like that (#1494).
    pub fn unstage_hunk(
        &self,
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        expected_lines: Vec<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::UnstageHunk {
            path,
            old_start,
            new_start,
            hunk,
            expected_lines,
            reply: tx,
        })
    }

    /// #1261: `path`'s staged (index) text, line endings as `\n`.
    pub fn read_staged_text(&self, path: String) -> Result<String, ErrorDto> {
        self.read(|tx| Command::ReadStagedText { path, reply: tx })
    }

    /// #1261: saves `text` as `path`'s staged version, one undo step, when the staged text is
    /// still `expected`.
    pub fn write_staged_text(
        &self,
        path: String,
        expected: String,
        text: String,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::WriteStagedText {
            path,
            expected,
            text,
            reply: tx,
        })
    }

    /// `expected_lines`: the hunk's lines as displayed; refused, changing nothing, when the
    /// hunk no longer reads like that (#1494).
    pub fn discard_hunk(
        &self,
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        expected_lines: Vec<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::DiscardHunk {
            path,
            old_start,
            new_start,
            hunk,
            expected_lines,
            reply: tx,
        })
    }

    pub fn stage_lines(
        &self,
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        line_indices: Vec<u32>,
        expected_lines: Vec<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::StageLines {
            path,
            old_start,
            new_start,
            hunk,
            line_indices,
            expected_lines,
            reply: tx,
        })
    }

    pub fn unstage_lines(
        &self,
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        line_indices: Vec<u32>,
        expected_lines: Vec<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::UnstageLines {
            path,
            old_start,
            new_start,
            hunk,
            line_indices,
            expected_lines,
            reply: tx,
        })
    }

    pub fn discard_lines(
        &self,
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        line_indices: Vec<u32>,
        expected_lines: Vec<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::DiscardLines {
            path,
            old_start,
            new_start,
            hunk,
            line_indices,
            expected_lines,
            reply: tx,
        })
    }

    pub fn discard_file(&self, path: String) -> Result<(), ErrorDto> {
        self.request(|tx| Command::DiscardFile { path, reply: tx })
    }

    /// Discards exactly `paths` (the list the user confirmed), never a fresh status read.
    pub fn discard_all_unstaged(&self, paths: Vec<String>) -> Result<(), ErrorDto> {
        self.request(|tx| Command::DiscardAllUnstaged { paths, reply: tx })
    }

    pub fn ignore_path(&self, pattern: String) -> Result<(), ErrorDto> {
        self.request(|tx| Command::IgnorePath { pattern, reply: tx })
    }

    /// Adds `patterns` to `.gitignore` in one write, one undo step (#528).
    pub fn ignore_paths(&self, patterns: Vec<String>) -> Result<(), ErrorDto> {
        self.request(|tx| Command::IgnorePaths {
            patterns,
            reply: tx,
        })
    }

    /// Adds `patterns` to `$GIT_COMMON_DIR/info/exclude` in one write, one undo step (#1394).
    pub fn exclude_paths(&self, patterns: Vec<String>) -> Result<(), ErrorDto> {
        self.request(|tx| Command::ExcludePaths {
            patterns,
            reply: tx,
        })
    }

    /// Removes `paths` from the index, keeping the files, and adds `ignore`'s patterns to its
    /// file: one undo step (#1394).
    pub fn stop_tracking(
        &self,
        paths: Vec<String>,
        ignore: Option<(git_core::index_actions::IgnoreFile, Vec<String>)>,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::StopTracking {
            paths,
            ignore,
            reply: tx,
        })
    }

    /// Marks the index entries of `paths` executable or not: one undo step (#1399).
    pub fn set_executable(&self, paths: Vec<String>, executable: bool) -> Result<(), ErrorDto> {
        self.request(|tx| Command::SetExecutable {
            paths,
            executable,
            reply: tx,
        })
    }

    /// Commits the index, running the commit hooks (`pre-commit` and `commit-msg` skipped with
    /// `no_verify`). Hook progress goes to `events`, tagged with this commit's operation id,
    /// which `cancel_transfer` accepts. A failing gate hook is `Ok(CommitOutcome::HookFailed)`.
    pub fn commit(
        &self,
        message: String,
        no_verify: bool,
        trailers: Vec<git_core::commit::Trailer>,
        events: Sender<super::HookEvent>,
    ) -> Result<git_core::commit::CommitOutcome, ErrorDto> {
        self.commit_with_sign_off(message, no_verify, trailers, false, events)
    }
    /// [`Self::commit`], with `sign_off` the committer's `Signed-off-by` after the trailers
    /// (#1299).
    pub fn commit_with_sign_off(
        &self,
        message: String,
        no_verify: bool,
        trailers: Vec<git_core::commit::Trailer>,
        sign_off: bool,
        events: Sender<super::HookEvent>,
    ) -> Result<git_core::commit::CommitOutcome, ErrorDto> {
        self.commit_with_options(
            message,
            no_verify,
            trailers,
            sign_off,
            Default::default(),
            events,
        )
    }
    /// [`Self::commit_with_sign_off`] with `options` (#1349): Commit all (staging and commit one
    /// undo step; nothing stays staged when the commit fails) or a commit with no changes.
    pub fn commit_with_options(
        &self,
        message: String,
        no_verify: bool,
        trailers: Vec<git_core::commit::Trailer>,
        sign_off: bool,
        options: git_core::commit::CommitOptions,
        events: Sender<super::HookEvent>,
    ) -> Result<git_core::commit::CommitOutcome, ErrorDto> {
        self.request(|tx| Command::Commit {
            message,
            no_verify,
            trailers,
            sign_off,
            options,
            operation_id: self.cancelled.allocate("commit"),
            events,
            reply: tx,
        })
    }
    /// Sets the git identity commits are made with (#689): in the repository's own config, or
    /// with `global` in the user's global git config.
    pub fn set_identity(&self, name: String, email: String, global: bool) -> Result<(), ErrorDto> {
        self.request(|reply| Command::SetIdentity {
            name,
            email,
            global,
            reply,
        })
    }
}

impl ReadHandle {
    pub fn get_status(&self) -> Result<Vec<StatusEntry>, ErrorDto> {
        self.read(|tx| Command::GetStatus { reply: tx })
    }

    /// The repository's change stamp (#650); see `git_core::change_stamp`.
    pub fn get_change_stamp(&self) -> Result<git_core::change_stamp::ChangeStamp, ErrorDto> {
        self.read(|tx| Command::GetChangeStamp { reply: tx })
    }

    /// The files of the untracked folder `folder` (`dir/`), listed as one entry in the status
    /// (#845).
    pub fn list_untracked_folder(&self, folder: String) -> Result<Vec<StatusEntry>, ErrorDto> {
        self.read(|tx| Command::ListUntrackedFolder { folder, reply: tx })
    }

    /// The status and the change stamp from one scan of the work tree (#841), which also
    /// refreshes the index's stat data; see `git_core::change_stamp::status_with_stamp`.
    pub fn get_status_with_stamp(
        &self,
    ) -> Result<git_core::change_stamp::StatusWithStamp, ErrorDto> {
        self.read(|tx| Command::GetStatusWithStamp { reply: tx })
    }

    /// One page of the graph of `selection` (#685), from `cursor` on (`None`: the first commit).
    pub fn get_commit_graph(
        &self,
        limit: usize,
        selection: GraphSelection,
        cursor: Option<String>,
    ) -> Result<git_core::graph::GraphPage, ErrorDto> {
        self.get_commit_graph_after(limit, selection, cursor, None)
    }

    /// [`Self::get_commit_graph`]; without a cursor but with the `loaded` rows a client has, a
    /// refresh that sends only what is new to it (`git_core::graph::graph_refresh_cached`).
    pub fn get_commit_graph_after(
        &self,
        limit: usize,
        selection: GraphSelection,
        cursor: Option<String>,
        loaded: Option<git_core::graph::LoadedGraph>,
    ) -> Result<git_core::graph::GraphPage, ErrorDto> {
        self.read(|tx| Command::GetCommitGraph {
            limit,
            selection,
            cursor,
            loaded,
            reply: tx,
        })
    }

    /// Where `revision`'s commit sits in the graph of `selection` (#441).
    pub fn locate_commit(
        &self,
        revision: String,
        selection: GraphSelection,
    ) -> Result<Option<git_core::locate::CommitLocation>, ErrorDto> {
        self.read(|tx| Command::LocateCommit {
            revision,
            selection,
            reply: tx,
        })
    }

    /// The commits merge `merge_id` brought in, at most `limit` (#617).
    pub fn get_merged_commits(
        &self,
        merge_id: String,
        limit: usize,
    ) -> Result<Vec<GraphCommit>, ErrorDto> {
        self.read(|tx| Command::GetMergedCommits {
            merge_id,
            limit,
            reply: tx,
        })
    }

    /// `old_path`: a staged rename's old path (see `status::get_working_diff`).
    pub fn get_working_diff(
        &self,
        path: String,
        staged: bool,
        opts: git_core::diff::DiffOptions,
        old_path: Option<String>,
    ) -> Result<Vec<DiffHunk>, ErrorDto> {
        self.read(|tx| Command::GetWorkingDiff {
            path,
            staged,
            opts,
            old_path,
            reply: tx,
        })
    }

    pub fn get_commit_diff(
        &self,
        commit_id: String,
        path: String,
        opts: git_core::diff::DiffOptions,
    ) -> Result<Vec<DiffHunk>, ErrorDto> {
        self.read(|tx| Command::GetCommitDiff {
            commit_id,
            path,
            opts,
            reply: tx,
        })
    }

    /// The files `commit_id` changed, renames paired (#709).
    pub fn get_commit_files(
        &self,
        commit_id: String,
    ) -> Result<git_core::diff::CommitFiles, ErrorDto> {
        self.read(|tx| Command::GetCommitFiles {
            commit_id,
            reply: tx,
        })
    }

    /// Line counts of `commit_ids` (#620); see `status::get_commit_stats`.
    pub fn get_commit_stats(
        &self,
        commit_ids: Vec<String>,
        with_files: bool,
    ) -> Result<Vec<CommitStatsEntry>, ErrorDto> {
        self.read(|tx| Command::GetCommitStats {
            commit_ids,
            with_files,
            reply: tx,
        })
    }

    pub fn get_commit_message(&self, commit_id: String) -> Result<String, ErrorDto> {
        self.read(|tx| Command::GetCommitMessage {
            commit_id,
            reply: tx,
        })
    }

    /// Author, committer and containing refs of `commit_id` (#641); see
    /// `status::get_commit_details`.
    pub fn get_commit_details(
        &self,
        commit_id: String,
    ) -> Result<git_core::commit_details::CommitDetails, ErrorDto> {
        self.read(|tx| Command::GetCommitDetails {
            commit_id,
            reply: tx,
        })
    }

    pub fn get_commit_signature(
        &self,
        commit_id: String,
    ) -> Result<git_core::signing::CommitSignature, ErrorDto> {
        self.read(|tx| Command::GetCommitSignature {
            commit_id,
            reply: tx,
        })
    }

    /// The signature status of the tag `tag_name` (#1298), as `git tag -v` checks it.
    pub fn get_tag_signature(
        &self,
        tag_name: String,
    ) -> Result<git_core::signing::CommitSignature, ErrorDto> {
        self.read(|tx| Command::GetTagSignature {
            tag_name,
            reply: tx,
        })
    }

    pub fn get_blame(&self, commit_id: String, path: String) -> Result<Vec<BlameLine>, ErrorDto> {
        self.read(|tx| Command::GetBlame {
            commit_id,
            path,
            reply: tx,
        })
    }

    pub fn get_file_history(
        &self,
        path: String,
        limit: usize,
    ) -> Result<git_core::history::FileHistoryPage, ErrorDto> {
        self.read(|tx| Command::GetFileHistory {
            path,
            limit,
            reply: tx,
        })
    }

    pub fn get_line_history(
        &self,
        revision: String,
        path: String,
        start_line: usize,
        end_line: usize,
        limit: usize,
    ) -> Result<git_core::line_history::LineHistory, ErrorDto> {
        self.read(|tx| Command::GetLineHistory {
            revision,
            path,
            start_line,
            end_line,
            limit,
            reply: tx,
        })
    }

    pub fn get_commit_rename_diff(
        &self,
        commit_id: String,
        old_path: String,
        new_path: String,
        opts: git_core::diff::DiffOptions,
    ) -> Result<Vec<DiffHunk>, ErrorDto> {
        self.read(|tx| Command::GetCommitRenameDiff {
            commit_id,
            old_path,
            new_path,
            opts,
            reply: tx,
        })
    }
}

pub(super) fn set_identity(
    repo: &git2::Repository,
    name: String,
    email: String,
    global: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = git_core::commit::identity_config(repo, global)
        .and_then(|mut config| git_core::commit::set_identity(&mut config, &name, &email))
        .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}
