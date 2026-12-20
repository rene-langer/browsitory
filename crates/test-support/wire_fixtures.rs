//! Domain values for the wire snapshot tests (#306). Not part of the `test-support` library,
//! which can't depend on `git-core`: both transports' snapshot tests include this file with
//! `#[path]` (`crates/tauri-app/src/commands/wire_snapshots.rs` and
//! `crates/vscode-sidecar/src/dispatch/wire_snapshots.rs`), so the two build their DTOs from the
//! same values and the cross-transport test can compare their bytes.
//!
//! Each function returns `(case, value)` pairs. Together they cover every variant of every enum
//! that reaches the wire and both `None` and `Some` of every optional field. An exhaustive
//! `match` next to each enum list stops compiling when a variant is added, so a new variant
//! can't go unsnapshotted.

use git_core::diff::DiffLineOrigin;
use git_core::merge::FastForward;
use git_core::pick::{SequenceKind, SequenceProgress};
use git_core::rebase::{RebaseDivergence, RebaseHealth};
use git_core::remote::{TransferErrorKind, TransferOperation, TransferPhase};
use git_core::repo::{OperationKind, TerminalRebaseKind};
use git_core::status::StatusKind;
use git_core::tools::ConfigSource;
use repo_service::watch::WatchEvent;
use repo_service::worker::{HookEvent, HookSource, TransferEvent};

pub type Cases<T> = Vec<(String, T)>;

fn case<T>(name: impl Into<String>, value: T) -> (String, T) {
    (name.into(), value)
}

/// `Some(text)` as an owned string.
fn some(text: &str) -> Option<String> {
    Some(text.to_string())
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

/// Every variant of a fieldless enum, plus a `match` that fails to compile when one is added.
macro_rules! every {
    ($ty:ident { $($variant:ident),* $(,)? }) => {{
        #[allow(dead_code)]
        fn exhaustive(value: $ty) {
            match value {
                $($ty::$variant => {})*
            }
        }
        vec![$($ty::$variant),*]
    }};
}

/// Fails unless `values` (references) hold a value matching each pattern. Its `match` stops
/// compiling when the enum gains a variant the patterns miss, so a new data-carrying variant
/// needs a pattern here and then a case, or the snapshot test fails.
macro_rules! assert_every_variant {
    ($values:expr, $($pat:pat),+ $(,)?) => {{
        let names = [$(stringify!($pat)),+];
        let mut hit = vec![false; names.len()];
        for value in $values {
            match value {
                $($pat => {})+
            }
            // A pattern can be `None`, which clippy would rather see as `is_none()`.
            #[allow(clippy::redundant_pattern_matching)]
            let matched = [$(matches!(value, $pat)),+];
            for (slot, matched) in hit.iter_mut().zip(matched) {
                *slot |= matched;
            }
        }
        for (name, hit) in names.iter().zip(&hit) {
            assert!(*hit, "no wire snapshot case for {name}");
        }
    }};
}

pub fn status_kinds() -> Vec<StatusKind> {
    every!(StatusKind {
        New,
        Modified,
        Deleted,
        Renamed,
        TypeChange,
        Conflicted
    })
}

pub fn diff_line_origins() -> Vec<DiffLineOrigin> {
    every!(DiffLineOrigin {
        Add,
        Remove,
        Context
    })
}

pub fn transfer_operations() -> Vec<TransferOperation> {
    every!(TransferOperation {
        Fetch,
        FetchAll,
        Pull,
        PushBranch,
        ForcePushBranch,
        PushTags,
        PushCommit,
        PushNotes,
        DeleteRemoteBranch,
        DeleteRemoteTag,
        Clone,
        BackgroundFetch
    })
}

pub fn transfer_phases() -> Vec<TransferPhase> {
    every!(TransferPhase {
        Receiving,
        Updating,
        RunningHook
    })
}

pub fn transfer_error_kinds() -> Vec<TransferErrorKind> {
    every!(TransferErrorKind {
        NonFastForward,
        RejectedRemoteRef,
        StaleLease,
        MissingCredential,
        CredentialStoreFailure,
        SshAgentFailure,
        TransferFailed,
        Cancelled,
        HookFailed,
        LockHeld,
        ProxyUnsupported,
        SshHostKey,
        SshKeyPassphrase
    })
}

/// #496, #527: one rejected request per `ErrorKind`, made as its producer makes it. Both
/// transports send the `ErrorDto` as it is.
pub fn errors() -> Cases<repo_service::wire::ErrorDto> {
    use git_core::remote::RemoteError;
    use repo_service::credentials::CredentialStoreError;
    use repo_service::wire::{ErrorDto, ErrorKind};
    let cases = vec![
        case("Other", ErrorDto::from("repo not open: /repo")),
        case("WorkerStopped", ErrorDto::worker_stopped()),
        case(
            "WorkerStoppedBeforeReplying",
            ErrorDto::worker_stopped_before_replying(),
        ),
        case(
            "CredentialStoreFailure",
            ErrorDto::from(CredentialStoreError::Keychain("locked".into())),
        ),
        case(
            "DirtyWorktree",
            ErrorDto::from_error(RemoteError::DirtyWorktree {
                paths: vec!["notes.txt".into()],
            }),
        ),
        case("PullFailed", ErrorDto::pull_failed()),
        case("Cancelled", ErrorDto::from_error(RemoteError::Cancelled)),
        case(
            "AddDeleteConflict",
            ErrorDto::from_error(git_core::merge::MergeError::NotATextConflict(
                "a.bin".into(),
            )),
        ),
        case(
            "InvalidSearchQuery",
            ErrorDto::from_error(git_core::search::SearchError::InvalidQuery {
                message: "Missing closing parenthesis.".into(),
            }),
        ),
        case(
            "PermissionDenied",
            ErrorDto::from_error(git_core::merge::MergeError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Permission denied",
            ))),
        ),
        case(
            "LocalChanges",
            ErrorDto::from_error(git_core::branch::BranchError::LocalChanges(
                "feature".into(),
            )),
        ),
        case(
            "MissingIdentity",
            ErrorDto::from_error(git_core::commit::CommitError::MissingIdentity),
        ),
        case(
            "RestLeft",
            ErrorDto::from_error(git_core::rebase::RebaseError::RestLeft {
                paths: vec!["c.txt".into()],
            }),
        ),
        case(
            "DiffTooLarge",
            ErrorDto::from_error(git_core::diff::DiffError::TooLarge {
                size: 25 * 1024 * 1024 + 300 * 1024,
                limit: git_core::diff::DIFF_SIZE_LIMIT,
            }),
        ),
        case(
            "BlameUnavailable",
            ErrorDto::from_error(git_core::blame::BlameError::TooLarge {
                size: 25 * 1024 * 1024 + 300 * 1024,
                limit: git_core::blame::BLAME_SIZE_LIMIT,
            }),
        ),
        case(
            "BlameUnavailableBinary",
            ErrorDto::from_error(git_core::blame::BlameError::Binary),
        ),
        // libgit2's refusal while another Git program holds `index.lock`, as staging gets it.
        case(
            "LockHeld",
            ErrorDto::from_error(git_core::stage::StageError::Index(git2::Error::new(
                git2::ErrorCode::Locked,
                git2::ErrorClass::Index,
                "the index is locked; this might be due to a concurrent or crashed process",
            ))),
        ),
        case(
            "NotFastForward",
            ErrorDto::from_error(git_core::merge::MergeError::NotFastForward(
                "feature".into(),
            )),
        ),
        case(
            "MissingCredential",
            ErrorDto::from_error(git_core::submodule::SubmoduleError::MissingCredential),
        ),
        case(
            "HookFailed",
            ErrorDto::from_rebase_error(git_core::rebase::RebaseError::HookFailed {
                hook: "pre-rebase".into(),
                output: "Rebasing a published branch is not allowed.\n".into(),
            }),
        ),
        // libgit2's answer for an object that isn't there (#1472), as a diff gets it.
        case(
            "MissingObject",
            ErrorDto::from_error(git_core::diff::DiffError::Diff(git2::Error::new(
                git2::ErrorCode::NotFound,
                git2::ErrorClass::Odb,
                "object not found - no match for id (5626abf0f72e58d7a153368ba57db4c673c0e171)",
            ))),
        ),
    ];
    assert_every_variant!(
        cases
            .iter()
            .map(|(_, error)| error.kind)
            .collect::<Vec<_>>()
            .iter(),
        ErrorKind::Other,
        ErrorKind::WorkerStopped,
        ErrorKind::CredentialStoreFailure,
        ErrorKind::DirtyWorktree,
        ErrorKind::PullFailed,
        ErrorKind::Cancelled,
        ErrorKind::AddDeleteConflict,
        ErrorKind::InvalidSearchQuery,
        ErrorKind::PermissionDenied,
        ErrorKind::LocalChanges,
        ErrorKind::MissingIdentity,
        ErrorKind::RestLeft,
        ErrorKind::DiffTooLarge,
        ErrorKind::BlameUnavailable,
        ErrorKind::LockHeld,
        ErrorKind::NotFastForward,
        ErrorKind::MissingCredential,
        ErrorKind::HookFailed,
        ErrorKind::MissingObject,
    );
    cases
}

pub fn hook_sources() -> Vec<HookSource> {
    every!(HookSource {
        Commit,
        Checkout,
        Merge,
        Pick,
        Patch
    })
}

pub fn operation_kinds() -> Vec<OperationKind> {
    every!(OperationKind {
        Merge,
        CherryPick,
        Revert
    })
}

pub fn sequence_kinds() -> Vec<SequenceKind> {
    every!(SequenceKind { CherryPick, Revert })
}

pub fn terminal_rebase_kinds() -> Vec<TerminalRebaseKind> {
    every!(TerminalRebaseKind { Rebase, Am })
}

pub fn rebase_divergences() -> Vec<RebaseDivergence> {
    every!(RebaseDivergence {
        HeadMoved,
        BranchMoved,
        BranchMissing,
        OtherOperation
    })
}

pub fn config_sources() -> Vec<ConfigSource> {
    every!(ConfigSource {
        System,
        Xdg,
        Global,
        Local,
        Worktree,
        Other
    })
}

pub fn status_entries() -> Cases<git_core::status::StatusEntry> {
    let mut cases: Cases<_> = status_kinds()
        .into_iter()
        .map(|kind| {
            case(
                format!("{kind:?}"),
                git_core::status::StatusEntry {
                    path: "src/lib.rs".to_string(),
                    old_path: None,
                    staged: false,
                    kind,
                    untracked_folder: false,
                    external_filter: None,
                    working_tree_encoding: None,
                    intent_to_add: false,
                    merge_driver: None,
                    reused_resolution: false,
                    recording_resolution: false,
                    non_utf8_path: false,
                    index_executable: None,
                },
            )
        })
        .collect();
    cases.push(case(
        "staged-rename",
        git_core::status::StatusEntry {
            path: "src/new.rs".to_string(),
            old_path: some("src/old.rs"),
            staged: true,
            kind: StatusKind::Renamed,
            untracked_folder: false,
            external_filter: None,
            working_tree_encoding: None,
            intent_to_add: false,
            merge_driver: None,
            reused_resolution: false,
            recording_resolution: false,
            non_utf8_path: false,
            index_executable: None,
        },
    ));
    cases.push(case(
        "untracked-folder",
        git_core::status::StatusEntry {
            path: "node_modules/".to_string(),
            old_path: None,
            staged: false,
            kind: StatusKind::New,
            untracked_folder: true,
            external_filter: None,
            working_tree_encoding: None,
            intent_to_add: false,
            merge_driver: None,
            reused_resolution: false,
            recording_resolution: false,
            non_utf8_path: false,
            index_executable: None,
        },
    ));
    // A file under a filter driver Browsitory can't run (#1087).
    cases.push(case(
        "external-filter",
        git_core::status::StatusEntry {
            path: "secret.env".to_string(),
            old_path: None,
            staged: false,
            kind: StatusKind::Modified,
            untracked_folder: false,
            external_filter: some("crypt"),
            working_tree_encoding: None,
            intent_to_add: false,
            merge_driver: None,
            reused_resolution: false,
            recording_resolution: false,
            non_utf8_path: false,
            index_executable: None,
        },
    ));
    // A file with a working-tree-encoding Browsitory can't convert (#1156).
    cases.push(case(
        "working-tree-encoding",
        git_core::status::StatusEntry {
            path: "setup.ps1".to_string(),
            old_path: None,
            staged: false,
            kind: StatusKind::Modified,
            untracked_folder: false,
            external_filter: None,
            working_tree_encoding: some("UTF-16LE-BOM"),
            intent_to_add: false,
            merge_driver: None,
            reused_resolution: false,
            recording_resolution: false,
            non_utf8_path: false,
            index_executable: None,
        },
    ));
    // A file added with `git add -N` (#1173).
    cases.push(case(
        "intent-to-add",
        git_core::status::StatusEntry {
            path: "new.txt".to_string(),
            old_path: None,
            staged: false,
            kind: StatusKind::New,
            untracked_folder: false,
            external_filter: None,
            working_tree_encoding: None,
            intent_to_add: true,
            merge_driver: None,
            reused_resolution: false,
            recording_resolution: false,
            non_utf8_path: false,
            index_executable: None,
        },
    ));
    // A conflicted file under a merge driver Browsitory doesn't run (#1165).
    cases.push(case(
        "merge-driver",
        git_core::status::StatusEntry {
            path: "version.txt".to_string(),
            old_path: None,
            staged: false,
            kind: StatusKind::Conflicted,
            untracked_folder: false,
            external_filter: None,
            working_tree_encoding: None,
            intent_to_add: false,
            merge_driver: some("ours"),
            reused_resolution: false,
            recording_resolution: false,
            non_utf8_path: false,
            index_executable: None,
        },
    ));
    // A conflicted file git's rerere resolved with a recorded resolution (#1404).
    cases.push(case(
        "reused-resolution",
        git_core::status::StatusEntry {
            path: "src/lib.rs".to_string(),
            old_path: None,
            staged: false,
            kind: StatusKind::Conflicted,
            untracked_folder: false,
            external_filter: None,
            working_tree_encoding: None,
            intent_to_add: false,
            merge_driver: None,
            reused_resolution: true,
            recording_resolution: false,
            non_utf8_path: false,
            index_executable: None,
        },
    ));
    // A conflict git's rerere recorded, whose resolution it records at the commit (#1420).
    cases.push(case(
        "recording-resolution",
        git_core::status::StatusEntry {
            path: "src/lib.rs".to_string(),
            old_path: None,
            staged: false,
            kind: StatusKind::Conflicted,
            untracked_folder: false,
            external_filter: None,
            working_tree_encoding: None,
            intent_to_add: false,
            merge_driver: None,
            reused_resolution: false,
            recording_resolution: true,
            non_utf8_path: false,
            index_executable: None,
        },
    ));
    // A file whose name isn't UTF-8, named as git quotes it (#1354).
    cases.push(case(
        "non-utf8-path",
        git_core::status::StatusEntry {
            path: r"caf\351.txt".to_string(),
            old_path: None,
            staged: false,
            kind: StatusKind::New,
            untracked_folder: false,
            external_filter: None,
            working_tree_encoding: None,
            intent_to_add: false,
            merge_driver: None,
            reused_resolution: false,
            recording_resolution: false,
            non_utf8_path: true,
            index_executable: None,
        },
    ));
    // Tracked files name their index mode (#1399): executable, and not.
    for (name, executable) in [("index-executable", true), ("index-not-executable", false)] {
        cases.push(case(
            name,
            git_core::status::StatusEntry {
                path: "run.sh".to_string(),
                old_path: None,
                staged: false,
                kind: StatusKind::Modified,
                untracked_folder: false,
                external_filter: None,
                working_tree_encoding: None,
                intent_to_add: false,
                merge_driver: None,
                reused_resolution: false,
                recording_resolution: false,
                non_utf8_path: false,
                index_executable: Some(executable),
            },
        ));
    }
    cases
}

fn graph_commit(summary: &str) -> git_core::graph::GraphCommit {
    git_core::graph::GraphCommit {
        id: "0123456789abcdef0123456789abcdef01234567".to_string(),
        short_id: "0123456".to_string(),
        summary: summary.to_string(),
        author_name: "Ada Lovelace".to_string(),
        author_email: "ada@example.com".to_string(),
        timestamp: 1_700_000_000,
        author_timestamp: 1_699_999_000,
        parent_ids: strings(&["89abcdef0123456789abcdef0123456789abcdef"]),
        branch_refs: strings(&["main"]),
        remote_branch_refs: strings(&["origin/main"]),
        tags: strings(&["v1.0.0"]),
        merged_count: None,
        shallow: false,
    }
}

pub fn graph_commits() -> Cases<git_core::graph::GraphCommit> {
    vec![
        case("plain", graph_commit("Add the graph")),
        // Escaping: quotes, backslash, a control character, non-ASCII and a non-BMP character.
        case(
            "escapes",
            graph_commit("Say \"hi\" \\ tab\there, caf\u{e9} \u{1f600}\u{1}"),
        ),
        case(
            "root-commit",
            git_core::graph::GraphCommit {
                parent_ids: Vec::new(),
                branch_refs: Vec::new(),
                remote_branch_refs: Vec::new(),
                tags: Vec::new(),
                timestamp: -1,
                ..graph_commit("Initial commit")
            },
        ),
        // A merge row of a first-parent graph (#617).
        case(
            "collapsed-merge",
            git_core::graph::GraphCommit {
                parent_ids: strings(&[
                    "89abcdef0123456789abcdef0123456789abcdef",
                    "fedcba9876543210fedcba9876543210fedcba98",
                ]),
                merged_count: Some(3),
                ..graph_commit("Merge branch 'feature'")
            },
        ),
    ]
}

pub fn diff_hunks() -> Cases<git_core::diff::DiffHunk> {
    vec![
        case(
            "every-origin",
            git_core::diff::DiffHunk {
                old_start: 1,
                old_lines: 2,
                new_start: 1,
                new_lines: 2,
                lines: diff_line_origins()
                    .into_iter()
                    .map(|origin| git_core::diff::DiffLine {
                        origin,
                        content: format!("{origin:?} line\n"),
                    })
                    .collect(),
            },
        ),
        case(
            "empty",
            git_core::diff::DiffHunk {
                old_start: 0,
                old_lines: 0,
                new_start: 0,
                new_lines: 0,
                lines: Vec::new(),
            },
        ),
    ]
}

pub fn file_history_entries() -> Cases<git_core::history::FileHistoryEntry> {
    vec![
        case(
            "no-old-path",
            git_core::history::FileHistoryEntry {
                commit: graph_commit("Edit"),
                path: "a.txt".to_string(),
                old_path: None,
            },
        ),
        case(
            "renamed",
            git_core::history::FileHistoryEntry {
                commit: graph_commit("Rename"),
                path: "b.txt".to_string(),
                old_path: some("a.txt"),
            },
        ),
    ]
}

pub fn file_history_pages() -> Cases<git_core::history::FileHistoryPage> {
    vec![
        case(
            "complete",
            git_core::history::FileHistoryPage {
                entries: vec![git_core::history::FileHistoryEntry {
                    commit: graph_commit("Edit"),
                    path: "a.txt".to_string(),
                    old_path: None,
                }],
                complete: true,
            },
        ),
        case(
            "more",
            git_core::history::FileHistoryPage {
                entries: Vec::new(),
                complete: false,
            },
        ),
    ]
}

pub fn line_histories() -> Cases<git_core::line_history::LineHistory> {
    vec![
        case(
            "complete",
            git_core::line_history::LineHistory {
                entries: vec![
                    git_core::line_history::LineHistoryEntry {
                        commit: graph_commit("Edit"),
                        path: "b.txt".to_string(),
                        old_path: None,
                        lines: git_core::line_history::LineRange { start: 10, end: 12 },
                    },
                    git_core::line_history::LineHistoryEntry {
                        commit: graph_commit("Rename"),
                        path: "b.txt".to_string(),
                        old_path: some("a.txt"),
                        lines: git_core::line_history::LineRange { start: 7, end: 9 },
                    },
                ],
                truncated: false,
                complete: true,
            },
        ),
        case(
            "truncated",
            git_core::line_history::LineHistory {
                entries: Vec::new(),
                truncated: true,
                complete: true,
            },
        ),
        case(
            "more",
            git_core::line_history::LineHistory {
                entries: Vec::new(),
                truncated: false,
                complete: false,
            },
        ),
    ]
}

pub fn search_pages() -> Cases<git_core::search::SearchPage> {
    vec![
        case(
            "more",
            git_core::search::SearchPage {
                commits: vec![graph_commit("Match")],
                next_cursor: some("cursor-1"),
                scanned: 500,
            },
        ),
        case(
            "exhausted",
            git_core::search::SearchPage {
                commits: Vec::new(),
                next_cursor: None,
                scanned: 0,
            },
        ),
    ]
}

/// `countSearchMatches` chunks (#776): more to count, and the last one.
pub fn search_counts() -> Cases<git_core::search::SearchCount> {
    vec![
        case(
            "more",
            git_core::search::SearchCount {
                matches: 42,
                next_cursor: some("20000:fingerprint"),
                scanned: 20000,
            },
        ),
        case(
            "done",
            git_core::search::SearchCount {
                matches: 3,
                next_cursor: None,
                scanned: 20500,
            },
        ),
    ]
}

pub fn graph_pages() -> Cases<git_core::graph::GraphPage> {
    vec![
        case(
            "more",
            git_core::graph::GraphPage {
                commits: vec![graph_commit("Row")],
                next_cursor: some("1:0123456789abcdef"),
                stale: false,
                walk: "0123456789abcdef".to_string(),
                badges: "fedcba9876543210".to_string(),
                refresh: None,
            },
        ),
        case(
            "stale",
            git_core::graph::GraphPage {
                commits: Vec::new(),
                next_cursor: None,
                stale: true,
                walk: "0123456789abcdef".to_string(),
                badges: String::new(),
                refresh: None,
            },
        ),
        case(
            "refresh",
            git_core::graph::GraphPage {
                commits: vec![graph_commit("New row")],
                next_cursor: some("21:0123456789abcdef"),
                stale: false,
                walk: "0123456789abcdef".to_string(),
                badges: "fedcba9876543210".to_string(),
                refresh: Some(git_core::graph::GraphRefresh {
                    layout: vec![
                        git_core::graph::GraphSegment::New { count: 1 },
                        git_core::graph::GraphSegment::Kept { from: 0, count: 20 },
                    ],
                    badges: vec![git_core::graph::RowBadges {
                        id: "a".repeat(40),
                        branch_refs: Vec::new(),
                        remote_branch_refs: vec!["origin/main".to_string()],
                        tags: vec!["v1.0".to_string()],
                    }],
                }),
            },
        ),
    ]
}

pub fn changed_files() -> Cases<git_core::diff::ChangedFile> {
    vec![
        case(
            "plain",
            git_core::diff::ChangedFile {
                path: "a.txt".to_string(),
                old_path: None,
            },
        ),
        case(
            "renamed",
            git_core::diff::ChangedFile {
                path: "b.txt".to_string(),
                old_path: some("a.txt"),
            },
        ),
    ]
}

/// `getCommitFiles` answers (#709): renames paired, and skipped over the rename limit.
pub fn commit_files() -> Cases<git_core::diff::CommitFiles> {
    let file = |path: &str, old_path: Option<&str>| git_core::diff::ChangedFile {
        path: path.to_string(),
        old_path: old_path.map(str::to_string),
    };
    vec![
        case(
            "paired",
            git_core::diff::CommitFiles {
                files: vec![file("b.txt", Some("a.txt")), file("c.txt", None)],
                renames_skipped: false,
            },
        ),
        case(
            "renamesSkipped",
            git_core::diff::CommitFiles {
                files: vec![file("a.txt", None), file("b.txt", None)],
                renames_skipped: true,
            },
        ),
    ]
}

pub fn compare_ranges() -> Cases<git_core::diff::CompareRange> {
    vec![case(
        "plain",
        git_core::diff::CompareRange {
            from_id: "1111111111111111111111111111111111111111".to_string(),
            to_id: "2222222222222222222222222222222222222222".to_string(),
        },
    )]
}

pub fn commit_comparisons() -> Cases<git_core::compare_commits::CommitComparison> {
    use git_core::compare_commits::{CommitComparison, CompareSide, ComparedCommit};
    vec![
        case(
            "marked",
            CommitComparison {
                left: CompareSide {
                    commits: vec![ComparedCommit {
                        commit: graph_commit("On the left"),
                        equivalent: Some("3333333333333333333333333333333333333333".to_string()),
                    }],
                    total: 120,
                },
                right: CompareSide {
                    commits: vec![ComparedCommit {
                        commit: graph_commit("On the right"),
                        equivalent: None,
                    }],
                    total: 1,
                },
            },
        ),
        case(
            "empty",
            CommitComparison {
                left: CompareSide {
                    commits: Vec::new(),
                    total: 0,
                },
                right: CompareSide {
                    commits: Vec::new(),
                    total: 0,
                },
            },
        ),
    ]
}

pub fn commit_locations() -> Cases<git_core::locate::CommitLocation> {
    vec![
        case(
            "in-graph",
            git_core::locate::CommitLocation {
                commit_id: "1111111111111111111111111111111111111111".to_string(),
                position: Some(42),
                branches: Vec::new(),
                remote_branches: Vec::new(),
                merge: None,
            },
        ),
        case(
            "hidden",
            git_core::locate::CommitLocation {
                commit_id: "2222222222222222222222222222222222222222".to_string(),
                position: None,
                branches: vec!["feature".to_string()],
                remote_branches: vec!["origin/feature".to_string()],
                merge: None,
            },
        ),
        // Held by a collapsed merge (#617).
        case(
            "in-merge",
            git_core::locate::CommitLocation {
                commit_id: "3333333333333333333333333333333333333333".to_string(),
                position: None,
                branches: vec!["main".to_string()],
                remote_branches: Vec::new(),
                merge: Some(git_core::locate::CollapsedMerge {
                    merge_id: "4444444444444444444444444444444444444444".to_string(),
                    merge_position: 7,
                    offset: 2,
                }),
            },
        ),
    ]
}

/// `getCommitStats` answers (#620): counted with its files, and over the cap.
pub fn commit_stats_entries() -> Cases<git_core::commit_stats::CommitStatsEntry> {
    use git_core::commit_stats::{CommitStats, CommitStatsEntry, FileStats};
    vec![
        case(
            "counted",
            CommitStatsEntry {
                commit_id: "1111111111111111111111111111111111111111".to_string(),
                stats: Some(CommitStats {
                    files_changed: 2,
                    insertions: 12,
                    deletions: 3,
                    files: vec![
                        FileStats {
                            path: "src/main.rs".to_string(),
                            old_path: some("src/app.rs"),
                            insertions: 12,
                            deletions: 3,
                            binary: false,
                        },
                        FileStats {
                            path: "logo.png".to_string(),
                            old_path: None,
                            insertions: 0,
                            deletions: 0,
                            binary: true,
                        },
                    ],
                }),
            },
        ),
        case(
            "capped",
            CommitStatsEntry {
                commit_id: "2222222222222222222222222222222222222222".to_string(),
                stats: None,
            },
        ),
    ]
}

/// `getCommitDetails` answers (#641): a commit applied by someone else and on refs, and one
/// whose ref scan ran out of time.
pub fn commit_details() -> Cases<git_core::commit_details::CommitDetails> {
    use git_core::commit_details::{CommitDetails, CommitNote, Person};
    let ada = Person {
        name: "Ada Lovelace".to_string(),
        email: "ada@example.com".to_string(),
        timestamp: 1_700_000_000,
    };
    vec![
        case(
            "on-refs",
            CommitDetails {
                author: ada.clone(),
                committer: Person {
                    name: "Bob".to_string(),
                    email: "bob@example.com".to_string(),
                    timestamp: 1_700_000_600,
                },
                branches: vec!["main".to_string()],
                remote_branches: vec!["origin/main".to_string()],
                tags: vec!["v1.0".to_string()],
                complete: true,
                notes: vec![CommitNote {
                    notes_ref: "refs/notes/commits".to_string(),
                    message: "Reviewed by CI: green".to_string(),
                }],
                describe: None,
                describe_complete: true,
            },
        ),
        case(
            "incomplete",
            CommitDetails {
                author: ada.clone(),
                committer: ada,
                branches: Vec::new(),
                remote_branches: Vec::new(),
                tags: Vec::new(),
                complete: false,
                notes: Vec::new(),
                describe: None,
                describe_complete: true,
            },
        ),
    ]
}

/// `getNote` answers (#1352): a note, and none.
pub fn editable_notes() -> Cases<git_core::notes::EditableNote> {
    use git_core::notes::EditableNote;
    vec![
        case(
            "note",
            EditableNote {
                notes_ref: "refs/notes/commits".to_string(),
                message: Some("Deployed to prod".to_string()),
            },
        ),
        case(
            "none",
            EditableNote {
                notes_ref: "refs/notes/review".to_string(),
                message: None,
            },
        ),
    ]
}

/// A patch's bytes (#448): text, and bytes that aren't UTF-8.
pub fn patch_contents() -> Cases<Vec<u8>> {
    vec![
        case("text", b"diff --git a/f b/f\n".to_vec()),
        case("latin-1", vec![b'+', 0xe9, b'\n']),
    ]
}

pub fn open_repo_entries() -> Cases<config::OpenRepoEntry> {
    vec![
        case(
            "loose",
            config::OpenRepoEntry {
                path: "/repos/app".into(),
                workspace_id: None,
            },
        ),
        case(
            "in-workspace",
            config::OpenRepoEntry {
                path: "/repos/lib".into(),
                workspace_id: some("ws-1"),
            },
        ),
    ]
}

pub fn workspaces() -> Cases<config::Workspace> {
    vec![
        case(
            "members",
            config::Workspace {
                id: "ws-1".to_string(),
                name: "Work".to_string(),
                root_path: "/repos".into(),
                member_paths: vec!["/repos/app".into(), "/repos/lib".into()],
            },
        ),
        case(
            "empty",
            config::Workspace {
                id: "ws-2".to_string(),
                name: "Empty".to_string(),
                root_path: "/empty".into(),
                member_paths: Vec::new(),
            },
        ),
    ]
}

pub fn repo_aliases() -> Cases<config::RepoAlias> {
    vec![case(
        "plain",
        config::RepoAlias {
            repo_path: "/repos/app".into(),
            alias: "app (review)".to_string(),
        },
    )]
}

pub fn diff_settings() -> Cases<config::DiffSettings> {
    let mut cases = vec![case(
        "plain",
        config::DiffSettings {
            ignore_whitespace: true,
            context_lines: 5,
            syntax_highlight: false,
            word_wrap: config::WordWrap::Auto,
            algorithm: config::DiffAlgorithm::Patience,
            show_whitespace: true,
            expand_untracked: false,
            auto_split_width: 1400,
        },
    )];
    use config::{DiffAlgorithm, WordWrap};
    // `plain` covers `Auto`.
    for word_wrap in every!(WordWrap { Auto, On, Off }) {
        if word_wrap == WordWrap::Auto {
            continue;
        }
        cases.push(case(
            format!("wrap-{word_wrap:?}"),
            config::DiffSettings {
                word_wrap,
                ..config::DiffSettings::default()
            },
        ));
    }
    // `plain` covers `Patience`.
    for algorithm in every!(DiffAlgorithm {
        Default,
        Patience,
        Minimal
    }) {
        if algorithm == DiffAlgorithm::Patience {
            continue;
        }
        cases.push(case(
            format!("algorithm-{algorithm:?}"),
            config::DiffSettings {
                algorithm,
                ..config::DiffSettings::default()
            },
        ));
    }
    cases
}

pub fn external_tool_settings() -> Cases<config::ExternalToolSettings> {
    vec![
        case("unset", config::ExternalToolSettings::default()),
        case(
            "set",
            config::ExternalToolSettings {
                editor: some("code -w"),
                terminal: some("wt"),
            },
        ),
    ]
}

fn user_command(name: &str, command_line: &str) -> config::UserCommand {
    config::UserCommand {
        id: format!("id-{name}"),
        name: name.to_string(),
        command_line: command_line.to_string(),
        working_directory: None,
        targets: Vec::new(),
        confirm: false,
        show_output: true,
        refresh: true,
    }
}

/// Every target and every variable, a working directory and none, and a hand-written command
/// that doesn't parse (`problem`).
pub fn user_commands() -> Cases<config::UserCommand> {
    use config::UserCommandTarget;
    let targets = every!(UserCommandTarget {
        Commit,
        Branch,
        Tag,
        File,
        Repository,
    });
    vec![
        case("plain", user_command("Status", "git status")),
        case(
            "everything",
            config::UserCommand {
                working_directory: some("${repo}/sub"),
                targets,
                confirm: true,
                show_output: false,
                refresh: false,
                ..user_command(
                    "All",
                    "tool ${commit} ${shortCommit} ${branch} ${ref} ${path} ${paths}",
                )
            },
        ),
        case("problem", user_command("Odd", "echo ${what}")),
    ]
}

pub fn user_command_lists() -> Cases<config::UserCommands> {
    vec![
        case("empty", config::UserCommands::default()),
        case(
            "both",
            config::UserCommands {
                global: vec![user_command("Status", "git status")],
                repository: vec![user_command("Deploy", "deploy ${branch}")],
            },
        ),
    ]
}

/// A command line and whether its program is found (`/usr/bin/<name>` stands in for `PATH`).
pub fn user_command_checks() -> Cases<(String, bool)> {
    vec![
        case("found", ("git log -1 '${commit} x'".to_string(), true)),
        case("not-found", ("nope".to_string(), false)),
        case("program-variable", ("${repo}/run.sh".to_string(), true)),
    ]
}

/// How a user command ended; `None` is a cancelled run.
pub fn user_command_runs() -> Cases<Option<git_core::user_command::RunOutcome>> {
    use git_core::user_command::RunOutcome;
    vec![
        case(
            "succeeded",
            Some(RunOutcome {
                exit_code: Some(0),
                success: true,
                timed_out: false,
                output: "done\n".to_string(),
            }),
        ),
        case(
            "failed",
            Some(RunOutcome {
                exit_code: Some(3),
                success: false,
                timed_out: false,
                output: "nope\n".to_string(),
            }),
        ),
        case(
            "timed-out",
            Some(RunOutcome {
                exit_code: None,
                success: false,
                timed_out: true,
                output: String::new(),
            }),
        ),
        case("cancelled", None),
    ]
}

pub fn commit_message_settings() -> Cases<config::CommitMessageSettings> {
    vec![
        case(
            "plain",
            config::CommitMessageSettings {
                summary_limit: 50,
                body_rulers: vec![72],
                show_ruler: true,
                spell_check: true,
            },
        ),
        case(
            "several-rulers-no-spell-check",
            config::CommitMessageSettings {
                summary_limit: 50,
                body_rulers: vec![50, 72],
                show_ruler: true,
                spell_check: false,
            },
        ),
    ]
}

pub fn fetch_settings() -> Cases<config::FetchSettings> {
    vec![
        case(
            "off",
            config::FetchSettings {
                auto_fetch_minutes: 0,
            },
        ),
        case(
            "every-10",
            config::FetchSettings {
                auto_fetch_minutes: 10,
            },
        ),
    ]
}

/// #1467: one prompt of each kind the built-in SSH leaves.
pub fn ssh_prompts() -> Cases<git_core::ssh_keys::SshPrompt> {
    use git_core::ssh_keys::SshPrompt;
    vec![
        case(
            "unknown-host-key",
            SshPrompt::UnknownHostKey {
                host: "example.org".to_string(),
                port: 22,
                key_type: "ssh-ed25519".to_string(),
                fingerprint: "SHA256:abc".to_string(),
            },
        ),
        case(
            "changed-host-key",
            SshPrompt::ChangedHostKey {
                host: "example.org".to_string(),
                port: 2222,
                key_type: "ssh-ed25519".to_string(),
                fingerprint: "SHA256:def".to_string(),
                known_hosts: std::path::PathBuf::from("/home/u/.ssh/known_hosts"),
                line: 3,
            },
        ),
        case(
            "passphrase",
            SshPrompt::Passphrase {
                key: std::path::PathBuf::from("/home/u/.ssh/id_ed25519"),
                again: true,
            },
        ),
    ]
}

pub fn ssh_settings() -> Cases<config::SshSettings> {
    vec![
        case("built-in", config::SshSettings { program: None }),
        case(
            "program",
            config::SshSettings {
                program: Some("/usr/bin/ssh".to_string()),
            },
        ),
    ]
}

pub fn keybinding_settings() -> Cases<config::KeybindingSettings> {
    vec![
        case("none", config::KeybindingSettings::default()),
        case(
            "rebound",
            config::KeybindingSettings {
                overrides: [
                    ("push".to_string(), vec![]),
                    (
                        "refresh".to_string(),
                        vec!["F5".to_string(), "mod+alt+r".to_string()],
                    ),
                ]
                .into_iter()
                .collect(),
            },
        ),
    ]
}

pub fn appearance_settings() -> Cases<config::AppearanceSettings> {
    vec![
        case("default", config::AppearanceSettings::default()),
        case(
            "set",
            config::AppearanceSettings {
                code_font: some("Example Mono"),
                code_font_size: Some(15),
                ui_size: config::UiSize::Large,
                tab_size: 8,
                date_format: config::DateFormat::System,
                time_format: config::TimeFormat::H12,
            },
        ),
        case(
            "small",
            config::AppearanceSettings {
                ui_size: config::UiSize::Small,
                ..config::AppearanceSettings::default()
            },
        ),
    ]
}

pub fn font_families() -> Cases<repo_service::fonts::FontFamily> {
    vec![
        case(
            "monospace",
            repo_service::fonts::FontFamily {
                name: "Example Mono".to_string(),
                monospace: true,
            },
        ),
        case(
            "proportional",
            repo_service::fonts::FontFamily {
                name: "Example Sans".to_string(),
                monospace: false,
            },
        ),
    ]
}

pub fn update_settings() -> Cases<config::UpdateSettings> {
    vec![
        case(
            "on",
            config::UpdateSettings {
                check_automatically: true,
            },
        ),
        case(
            "off",
            config::UpdateSettings {
                check_automatically: false,
            },
        ),
    ]
}

fn git_tool(source: ConfigSource) -> git_core::tools::GitToolInfo {
    git_core::tools::GitToolInfo {
        name: "meld".to_string(),
        command: some("meld \"$LOCAL\" \"$REMOTE\""),
        source,
        via_merge_tool: true,
        problem: some("not found on PATH"),
    }
}

pub fn git_tools() -> Cases<git_core::tools::GitTools> {
    let mut cases: Cases<_> = config_sources()
        .into_iter()
        .map(|source| {
            case(
                format!("diff-tool-{source:?}"),
                git_core::tools::GitTools {
                    diff_tool: Some(git_tool(source)),
                    merge_tool: None,
                },
            )
        })
        .collect();
    cases.push(case(
        "merge-tool-minimal",
        git_core::tools::GitTools {
            diff_tool: None,
            merge_tool: Some(git_core::tools::GitToolInfo {
                name: "vimdiff".to_string(),
                command: None,
                source: ConfigSource::Global,
                via_merge_tool: false,
                problem: None,
            }),
        },
    ));
    cases.push(case(
        "none",
        git_core::tools::GitTools {
            diff_tool: None,
            merge_tool: None,
        },
    ));
    cases
}

pub fn mark_resolved_outcomes() -> Cases<git_core::merge::MarkResolvedOutcome> {
    use git_core::merge::MarkResolvedOutcome;
    every!(MarkResolvedOutcome {
        Resolved,
        MarkersRemain
    })
    .into_iter()
    .map(|outcome| case(format!("{outcome:?}"), outcome))
    .collect()
}

pub fn batch_resolutions() -> Cases<git_core::resolve_batch::BatchResolution> {
    use git_core::resolve_batch::BatchResolution;
    vec![
        case("all-resolved", BatchResolution { left_out: vec![] }),
        case(
            "links-left-out",
            BatchResolution {
                left_out: vec!["link".to_string(), "vendor/lib".to_string()],
            },
        ),
    ]
}

pub fn file_sides() -> Cases<git_core::diff::FileSides> {
    use git_core::diff::FileSide;
    let side_cases = || {
        let cases = vec![
            ("Missing", FileSide::Missing),
            ("TooLarge", FileSide::TooLarge { size: 99_000_000 }),
            (
                "Loaded-png",
                FileSide::Loaded {
                    bytes: b"\x89PNG\r\n\x1a\n\0\0".to_vec(),
                },
            ),
            (
                "Loaded-not-an-image",
                FileSide::Loaded {
                    bytes: b"hello".to_vec(),
                },
            ),
        ];
        assert_every_variant!(
            cases.iter().map(|(_, side)| side),
            FileSide::Missing,
            FileSide::TooLarge { .. },
            FileSide::Loaded { .. },
        );
        cases
    };
    side_cases()
        .into_iter()
        .map(|(name, side)| {
            case(
                format!("old-{name}"),
                git_core::diff::FileSides {
                    old: side,
                    new: FileSide::Missing,
                },
            )
        })
        .chain(side_cases().into_iter().map(|(name, side)| {
            case(
                format!("new-{name}"),
                git_core::diff::FileSides {
                    old: FileSide::Missing,
                    new: side,
                },
            )
        }))
        .collect()
}

pub fn tree_listings() -> Cases<git_core::tree::TreeListing> {
    use git_core::tree::{TreeEntry, TreeEntryKind};
    let kinds = every!(TreeEntryKind {
        Folder,
        File,
        Executable,
        Symlink,
        Submodule
    });
    let entries = kinds
        .into_iter()
        .map(|kind| {
            let name = format!("{kind:?}").to_lowercase();
            let size = match kind {
                TreeEntryKind::Folder | TreeEntryKind::Submodule => None,
                _ => Some(42),
            };
            TreeEntry {
                path: format!("src/{name}"),
                name,
                kind,
                size,
            }
        })
        .collect();
    vec![
        case(
            "folder",
            git_core::tree::TreeListing {
                entries,
                truncated: false,
            },
        ),
        case(
            "truncated-empty",
            git_core::tree::TreeListing {
                entries: vec![],
                truncated: true,
            },
        ),
    ]
}

pub fn file_contents() -> Cases<git_core::tree::FileContent> {
    use git_core::tree::FileContent;
    let cases = vec![
        case(
            "Text",
            FileContent::Text {
                text: "fn main() {}\n".to_string(),
                size: 13,
            },
        ),
        case(
            "Binary-png",
            FileContent::Binary {
                bytes: b"\x89PNG\r\n\x1a\n\0\0".to_vec(),
            },
        ),
        case(
            "Binary-not-an-image",
            FileContent::Binary {
                bytes: b"\0\x01\x02".to_vec(),
            },
        ),
        case("TooLarge", FileContent::TooLarge { size: 99_000_000 }),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, content)| content),
        FileContent::Text { .. },
        FileContent::Binary { .. },
        FileContent::TooLarge { .. },
    );
    cases
}

pub fn commit_outcomes() -> Cases<git_core::commit::CommitOutcome> {
    use git_core::commit::CommitOutcome;
    let cases = vec![
        case(
            "Committed",
            CommitOutcome::Committed {
                commit_id: "3333333333333333333333333333333333333333".to_string(),
            },
        ),
        case(
            "HookFailed",
            CommitOutcome::HookFailed {
                hook: "pre-commit".to_string(),
                output: "lint failed\n".to_string(),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        CommitOutcome::Committed { .. },
        CommitOutcome::HookFailed { .. },
    );
    cases
}

/// Each source with `Started`, and one `Finished`.
/// A patch file applied, and one a hook rejected (#747).
pub fn patch_apply_outcomes() -> Cases<git_core::patch::PatchApplyOutcome> {
    use git_core::patch::PatchApplyOutcome;
    let cases = vec![
        case("Applied", PatchApplyOutcome::Applied),
        case(
            "HookFailed",
            PatchApplyOutcome::HookFailed {
                hook: "applypatch-msg".to_string(),
                output: "no sign-off\n".to_string(),
                subject: "Fix the parser".to_string(),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        PatchApplyOutcome::Applied,
        PatchApplyOutcome::HookFailed { .. },
    );
    cases
}

pub fn hook_events() -> Cases<HookEvent> {
    let mut cases: Cases<_> = hook_sources()
        .into_iter()
        .map(|source| {
            case(
                format!("Started-{source:?}"),
                HookEvent::Started {
                    operation_id: "op-1".to_string(),
                    hook: "pre-commit".to_string(),
                    source,
                },
            )
        })
        .collect();
    cases.push(case(
        "Finished-Commit",
        HookEvent::Finished {
            operation_id: "op-1".to_string(),
            hook: "pre-commit".to_string(),
            source: HookSource::Commit,
        },
    ));
    assert_every_variant!(
        cases.iter().map(|(_, event)| event),
        HookEvent::Started { .. },
        HookEvent::Finished { .. },
    );
    cases
}

/// The repository path the hook event DTOs carry.
pub const HOOK_REPO_PATH: &str = "/repos/app";

/// Each event a repository watcher reports (#756), for `HOOK_REPO_PATH`.
pub fn watch_events() -> Cases<WatchEvent> {
    let cases = vec![
        case("Changed", WatchEvent::Changed),
        case("Stopped", WatchEvent::Stopped),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, event)| event),
        WatchEvent::Changed,
        WatchEvent::Stopped,
    );
    cases
}

pub fn branches() -> Cases<git_core::branch::BranchInfo> {
    vec![
        case(
            "tracking",
            git_core::branch::BranchInfo {
                name: "main".to_string(),
                is_current: true,
                upstream: some("origin/main"),
                ahead: Some(2),
                behind: Some(0),
                upstream_gone: false,
                tracking_name: some("origin/main"),
            },
        ),
        case(
            "local-only",
            git_core::branch::BranchInfo {
                name: "topic".to_string(),
                is_current: false,
                upstream: None,
                ahead: None,
                behind: None,
                upstream_gone: false,
                tracking_name: None,
            },
        ),
    ]
}

pub fn worktrees() -> Cases<git_core::worktree::WorktreeInfo> {
    vec![
        case(
            "main",
            git_core::worktree::WorktreeInfo {
                name: "app".to_string(),
                path: "/repos/app".into(),
                head: "4444444444444444444444444444444444444444".to_string(),
                is_main: true,
                is_locked: false,
                is_prunable: false,
            },
        ),
        case(
            "unknown-head",
            git_core::worktree::WorktreeInfo {
                name: "gone".to_string(),
                path: "/repos/gone".into(),
                head: String::new(),
                is_main: false,
                is_locked: true,
                is_prunable: true,
            },
        ),
    ]
}

pub fn submodules() -> Cases<git_core::submodule::SubmoduleInfo> {
    vec![
        case(
            "initialized",
            git_core::submodule::SubmoduleInfo {
                path: "vendor/lib".to_string(),
                url: some("https://example.com/lib.git"),
                gitlink_id: some("5555555555555555555555555555555555555555"),
                initialized: true,
                head_id: some("6666666666666666666666666666666666666666"),
                workdir: some("/repos/app/vendor/lib"),
            },
        ),
        case(
            "unknown",
            git_core::submodule::SubmoduleInfo {
                path: "vendor/other".to_string(),
                url: None,
                gitlink_id: None,
                initialized: false,
                head_id: None,
                workdir: None,
            },
        ),
    ]
}

pub fn reflog_entries() -> Cases<git_core::reflog::ReflogEntry> {
    let entry = |summary: Option<String>| git_core::reflog::ReflogEntry {
        reference: "HEAD".to_string(),
        old_id: "7777777777777777777777777777777777777777".to_string(),
        new_id: "8888888888888888888888888888888888888888".to_string(),
        committer_name: "Ada Lovelace".to_string(),
        committer_email: "ada@example.com".to_string(),
        timestamp: 1_700_000_100,
        message: "commit: Add".to_string(),
        summary,
    };
    vec![
        case("with-summary", entry(some("Add"))),
        case("no-summary", entry(None)),
    ]
}

pub fn remotes() -> Cases<(
    git_core::remote::RemoteInfo,
    Option<git_core::remote::RemoteAuthMode>,
)> {
    use git_core::remote::{RemoteAuthMode, RemoteInfo};
    use git_core::web_link::{WebProvider, WebRepository};
    let remote = |push_url: Option<String>, prune: bool| RemoteInfo {
        name: "origin".to_string(),
        fetch_url: "https://example.com/app.git".to_string(),
        push_url,
        prune,
        single_branch: false,
        web: None,
    };
    let mut cases = vec![
        case("no-auth", (remote(None, false), None)),
        case(
            "HttpsToken",
            (
                remote(some("https://push.example.com/app.git"), true),
                Some(RemoteAuthMode::HttpsToken {
                    username: "ada".to_string(),
                }),
            ),
        ),
        case(
            "SshAgent",
            (remote(None, false), Some(RemoteAuthMode::SshAgent)),
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, (_, mode))| mode),
        None,
        Some(RemoteAuthMode::HttpsToken { .. }),
        Some(RemoteAuthMode::SshAgent),
    );
    // A forge remote's page (#1347), one per provider.
    for provider in every!(WebProvider {
        GitHub,
        GitLab,
        Bitbucket,
        Gitea
    }) {
        let web = RemoteInfo {
            fetch_url: "ssh://forge.example.com/acme/app.git".to_string(),
            web: Some(WebRepository {
                provider,
                url: "https://forge.example.com/acme/app".to_string(),
            }),
            ..remote(None, false)
        };
        cases.push((format!("web-{provider:?}"), (web, None)));
    }
    cases
}

pub fn upstreams() -> Cases<git_core::remote::UpstreamInfo> {
    vec![
        case(
            "known",
            git_core::remote::UpstreamInfo {
                local_branch: "main".to_string(),
                remote_name: "origin".to_string(),
                push_remote: "origin".to_string(),
                remote_branch: "main".to_string(),
                ahead: Some(1),
                behind: Some(3),
                push_branch: some("main"),
                tracking_name: some("origin/main"),
            },
        ),
        case(
            "unknown",
            git_core::remote::UpstreamInfo {
                local_branch: "topic".to_string(),
                remote_name: "origin".to_string(),
                push_remote: "origin".to_string(),
                remote_branch: "topic".to_string(),
                ahead: None,
                behind: None,
                push_branch: None,
                tracking_name: None,
            },
        ),
    ]
}

pub fn tags() -> Cases<git_core::remote::TagInfo> {
    vec![
        case(
            "annotated",
            git_core::remote::TagInfo {
                name: "v1.0.0".to_string(),
                target_id: "9999999999999999999999999999999999999999".to_string(),
                commit_id: some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
                annotated: true,
                message: some("Release 1.0.0\n"),
                tagger_name: some("Ada Lovelace"),
                timestamp: Some(1_700_000_200),
                creator_timestamp: Some(1_700_000_200),
                version_rank: 1,
            },
        ),
        case(
            "lightweight",
            git_core::remote::TagInfo {
                name: "tree-tag".to_string(),
                target_id: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string(),
                commit_id: None,
                annotated: false,
                message: None,
                tagger_name: None,
                timestamp: None,
                creator_timestamp: None,
                version_rank: 0,
            },
        ),
    ]
}

/// Every operation `Started` and as `Progress`, every phase as `Progress` (with remote text
/// that must not reach the wire), `RemoteFailed` and `Completed` with each error kind, and
/// `Completed` without one and with hook output.
pub fn transfer_events() -> Cases<TransferEvent> {
    let mut cases: Cases<_> = transfer_operations()
        .into_iter()
        .map(|operation| {
            case(
                format!("Started-{operation:?}"),
                TransferEvent::Started {
                    operation_id: "op-2".to_string(),
                    operation,
                },
            )
        })
        .collect();
    let progress = |operation: TransferOperation, phase: TransferPhase| {
        case(
            format!("Progress-{operation:?}-{phase:?}"),
            TransferEvent::Progress(git_core::remote::TransferProgress {
                operation_id: "op-2".to_string(),
                operation,
                phase,
                current: 3,
                total: 10,
                received_bytes: 4096,
                message: some("remote: secret sideband text"),
            }),
        )
    };
    cases.extend(
        transfer_phases()
            .into_iter()
            .map(|phase| progress(TransferOperation::Fetch, phase)),
    );
    cases.extend(
        transfer_operations()
            .into_iter()
            .filter(|operation| *operation != TransferOperation::Fetch)
            .map(|operation| progress(operation, TransferPhase::Receiving)),
    );
    cases.extend(transfer_error_kinds().into_iter().map(|error| {
        case(
            format!("RemoteFailed-{error:?}"),
            TransferEvent::RemoteFailed {
                operation_id: "op-2".to_string(),
                operation: TransferOperation::FetchAll,
                remote_name: "backup".to_string(),
                error,
            },
        )
    }));
    cases.push(case(
        "Completed-ok",
        TransferEvent::Completed {
            operation_id: "op-2".to_string(),
            operation: TransferOperation::Pull,
            error: None,
            hook_output: None,
        },
    ));
    cases.extend(transfer_error_kinds().into_iter().map(|kind| {
        case(
            format!("Completed-{kind:?}"),
            TransferEvent::Completed {
                operation_id: "op-2".to_string(),
                operation: TransferOperation::PushBranch,
                error: Some(kind),
                hook_output: (kind == TransferErrorKind::HookFailed).then(|| "rejected\n".into()),
            },
        )
    }));
    assert_every_variant!(
        cases.iter().map(|(_, event)| event),
        TransferEvent::Started { .. },
        TransferEvent::Progress(_),
        TransferEvent::RemoteFailed { .. },
        TransferEvent::Completed { .. },
    );
    cases
}

fn sequence_progress(kind: SequenceKind) -> SequenceProgress {
    SequenceProgress {
        kind,
        current_step: 2,
        total_steps: 3,
        current_commit: "cccccccccccccccccccccccccccccccccccccccc".to_string(),
    }
}

pub fn sequence_progresses() -> Cases<SequenceProgress> {
    sequence_kinds()
        .into_iter()
        .map(|kind| case(format!("{kind:?}"), sequence_progress(kind)))
        .collect()
}

fn rebase_info(health: RebaseHealth) -> git_core::repo::RebaseInfo {
    git_core::repo::RebaseInfo {
        branch: "topic".to_string(),
        onto: "dddddddddddddddddddddddddddddddddddddddd".to_string(),
        current_step: 1,
        total_steps: 4,
        health,
        editing: None,
        split_parts: 0,
    }
}

pub fn rebase_infos() -> Cases<git_core::repo::RebaseInfo> {
    let mut cases = vec![
        case("Paused", rebase_info(RebaseHealth::Paused)),
        // An Edit step's stop names the commit being edited (#882).
        case(
            "Editing",
            git_core::repo::RebaseInfo {
                editing: Some("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".to_string()),
                ..rebase_info(RebaseHealth::Paused)
            },
        ),
        // A split with parts committed (#884).
        case(
            "Splitting",
            git_core::repo::RebaseInfo {
                editing: Some("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".to_string()),
                split_parts: 2,
                ..rebase_info(RebaseHealth::Paused)
            },
        ),
    ];
    cases.extend(rebase_divergences().into_iter().map(|reason| {
        case(
            format!("Diverged-{reason:?}"),
            rebase_info(RebaseHealth::Diverged(reason)),
        )
    }));
    assert_every_variant!(
        cases.iter().map(|(_, info)| &info.health),
        RebaseHealth::Paused,
        RebaseHealth::Diverged(_),
    );
    cases
}

fn terminal_sequence(kind: SequenceKind) -> git_core::pick::TerminalSequence {
    git_core::pick::TerminalSequence {
        kind,
        paused_on_conflict: true,
        started_at: "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".to_string(),
        started_at_summary: "Start here".to_string(),
        rewinds: true,
        commits_to_remove: 2,
        // Not on the wire.
        damage: Some(git_core::pick::SequencerDamage::MissingStart),
    }
}

pub fn terminal_sequences() -> Cases<git_core::pick::TerminalSequence> {
    let mut cases: Cases<_> = sequence_kinds()
        .into_iter()
        .map(|kind| case(format!("{kind:?}"), terminal_sequence(kind)))
        .collect();
    cases.push(case(
        "undamaged",
        git_core::pick::TerminalSequence {
            paused_on_conflict: false,
            rewinds: false,
            commits_to_remove: 0,
            damage: None,
            ..terminal_sequence(SequenceKind::CherryPick)
        },
    ));
    cases
}

fn terminal_rebase(kind: TerminalRebaseKind) -> git_core::repo::TerminalRebase {
    git_core::repo::TerminalRebase {
        kind,
        branch: "topic".to_string(),
        onto: "ffffffffffffffffffffffffffffffffffffffff".to_string(),
        current_step: 1,
        total_steps: 2,
    }
}

pub fn terminal_rebases() -> Cases<git_core::repo::TerminalRebase> {
    let mut cases: Cases<_> = terminal_rebase_kinds()
        .into_iter()
        .map(|kind| case(format!("{kind:?}"), terminal_rebase(kind)))
        .collect();
    cases.push(case(
        "unknown",
        git_core::repo::TerminalRebase {
            branch: String::new(),
            onto: String::new(),
            current_step: 0,
            total_steps: 0,
            ..terminal_rebase(TerminalRebaseKind::Am)
        },
    ));
    cases
}

fn empty_head() -> git_core::repo::HeadInfo {
    git_core::repo::HeadInfo {
        head_id: None,
        detached_at: None,
        head_pushed: false,
        auto_push_remote: None,
        operation: None,
        operation_leftover: false,
        squash_message: None,
        commit_hooks: Vec::new(),
        sequence: None,
        rebase: None,
        bisect: None,
        terminal_sequence: None,
        terminal_rebase: None,
        unborn_branch: None,
        external_filters: Vec::new(),
        working_tree_encodings: Vec::new(),
        shallow: false,
        untracked_files_hidden: false,
        partial_clone: false,
    }
}

/// Every field empty, every field set, and each operation kind. The nested DTOs' own variants
/// are covered by their own cases.
pub fn head_infos() -> Cases<git_core::repo::HeadInfo> {
    let mut cases = vec![
        case("empty", empty_head()),
        case(
            "everything",
            git_core::repo::HeadInfo {
                head_id: some("1212121212121212121212121212121212121212"),
                detached_at: some("v1.0.0"),
                head_pushed: true,
                auto_push_remote: None,
                operation: Some(OperationKind::Merge),
                operation_leftover: true,
                squash_message: some("Squashed commit of the following:\n"),
                commit_hooks: strings(&["pre-commit", "commit-msg"]),
                sequence: Some(sequence_progress(SequenceKind::Revert)),
                rebase: Some(rebase_info(RebaseHealth::Paused)),
                bisect: Some(git_core::repo::BisectInfo {
                    started_from: "main".to_string(),
                    term_bad: "bad".to_string(),
                    term_good: "good".to_string(),
                    bad: some("1313131313131313131313131313131313131313"),
                    good: strings(&["1414141414141414141414141414141414141414"]),
                    skipped: strings(&["1515151515151515151515151515151515151515"]),
                    first_bad: some("1616161616161616161616161616161616161616"),
                    possible_first_bad: strings(&["1717171717171717171717171717171717171717"]),
                    progress: Some(git_core::repo::BisectProgress {
                        revisions_left: 3,
                        steps: 2,
                    }),
                    terminal_only: true,
                }),
                terminal_sequence: Some(terminal_sequence(SequenceKind::CherryPick)),
                terminal_rebase: Some(terminal_rebase(TerminalRebaseKind::Rebase)),
                unborn_branch: None,
                external_filters: Vec::new(),
                working_tree_encodings: Vec::new(),
                shallow: false,
                untracked_files_hidden: false,
                partial_clone: false,
            },
        ),
        // A new repository (#983): HEAD names a branch with no commit yet.
        case(
            "unborn",
            git_core::repo::HeadInfo {
                unborn_branch: some("main"),
                ..empty_head()
            },
        ),
        // Filter drivers Browsitory can't run (#1087).
        case(
            "external-filters",
            git_core::repo::HeadInfo {
                external_filters: strings(&["crypt", "lfs"]),
                ..empty_head()
            },
        ),
        // Working-tree-encodings Browsitory can't convert (#1156).
        case(
            "working-tree-encodings",
            git_core::repo::HeadInfo {
                working_tree_encodings: strings(&["UTF-16LE-BOM", "UTF-32"]),
                ..empty_head()
            },
        ),
        // `status.showUntrackedFiles=no` (#1357).
        case(
            "untracked-files-hidden",
            git_core::repo::HeadInfo {
                untracked_files_hidden: true,
                ..empty_head()
            },
        ),
        // A partial clone (#1472).
        case(
            "partial-clone",
            git_core::repo::HeadInfo {
                partial_clone: true,
                ..empty_head()
            },
        ),
    ];
    cases.extend(operation_kinds().into_iter().map(|kind| {
        case(
            format!("operation-{kind:?}"),
            git_core::repo::HeadInfo {
                operation: Some(kind),
                ..empty_head()
            },
        )
    }));
    cases
}

pub fn rebase_aborts() -> Cases<git_core::rebase::RebaseAbort> {
    vec![
        case("restored", git_core::rebase::RebaseAbort { restored: true }),
        case(
            "not-restored",
            git_core::rebase::RebaseAbort { restored: false },
        ),
    ]
}

pub fn sequence_outcomes() -> Cases<git_core::pick::SequenceOutcome> {
    use git_core::pick::SequenceOutcome;
    let progress = || sequence_progress(SequenceKind::CherryPick);
    let cases = vec![
        case(
            "Completed",
            SequenceOutcome::Completed {
                applied: 2,
                skipped: strings(&["1313131313131313131313131313131313131313"]),
            },
        ),
        case(
            "Conflicted",
            SequenceOutcome::Conflicted {
                files: strings(&["a.txt"]),
                progress: progress(),
            },
        ),
        case(
            "HookFailed",
            SequenceOutcome::HookFailed {
                hook: "prepare-commit-msg".to_string(),
                output: "no ticket\n".to_string(),
                progress: progress(),
            },
        ),
        case(
            "Stopped",
            SequenceOutcome::Stopped {
                kept: "Kept commit".to_string(),
                progress: progress(),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        SequenceOutcome::Completed { .. },
        SequenceOutcome::Conflicted { .. },
        SequenceOutcome::HookFailed { .. },
        SequenceOutcome::Stopped { .. },
    );
    cases
}

pub fn sequence_aborts() -> Cases<git_core::pick::SequenceAbort> {
    vec![
        case("rewound", git_core::pick::SequenceAbort { rewound: true }),
        case(
            "not-rewound",
            git_core::pick::SequenceAbort { rewound: false },
        ),
    ]
}

pub fn pick_outcomes() -> Cases<git_core::pick::PickOutcome> {
    use git_core::pick::PickOutcome;
    let cases = vec![
        case(
            "Committed",
            PickOutcome::Committed {
                commit_id: "1414141414141414141414141414141414141414".to_string(),
            },
        ),
        case(
            "Conflicted",
            PickOutcome::Conflicted {
                files: strings(&["a.txt", "b.txt"]),
            },
        ),
        case(
            "HookFailed",
            PickOutcome::HookFailed {
                hook: "prepare-commit-msg".to_string(),
                output: "no ticket\n".to_string(),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        PickOutcome::Committed { .. },
        PickOutcome::Conflicted { .. },
        PickOutcome::HookFailed { .. },
    );
    cases
}

/// A cherry-pick or revert without committing (#1350).
pub fn staged_outcomes() -> Cases<git_core::pick::StagedOutcome> {
    use git_core::pick::StagedOutcome;
    let cases = vec![
        case("Staged", StagedOutcome::Staged),
        case(
            "Conflicted",
            StagedOutcome::Conflicted {
                files: strings(&["a.txt"]),
                conflicted_commit: "1515151515151515151515151515151515151515".to_string(),
                not_applied: strings(&["1616161616161616161616161616161616161616"]),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        StagedOutcome::Staged,
        StagedOutcome::Conflicted { .. },
    );
    cases
}

pub fn change_stamps() -> Cases<git_core::change_stamp::ChangeStamp> {
    vec![case(
        "parts",
        git_core::change_stamp::ChangeStamp {
            refs: "0123456789abcdef".to_string(),
            work_tree: "fedcba9876543210".to_string(),
        },
    )]
}

pub fn statuses_with_stamps() -> Cases<git_core::change_stamp::StatusWithStamp> {
    vec![case(
        "one-entry",
        git_core::change_stamp::StatusWithStamp {
            status: vec![git_core::status::StatusEntry {
                path: "src/lib.rs".to_string(),
                old_path: None,
                staged: false,
                kind: git_core::status::StatusKind::Modified,
                untracked_folder: false,
                external_filter: None,
                working_tree_encoding: None,
                intent_to_add: false,
                merge_driver: None,
                reused_resolution: false,
                recording_resolution: false,
                non_utf8_path: false,
                index_executable: None,
            }],
            stamp: git_core::change_stamp::ChangeStamp {
                refs: "0123456789abcdef".to_string(),
                work_tree: "fedcba9876543210".to_string(),
            },
        },
    )]
}

pub fn undo_states() -> Cases<repo_service::worker::UndoStatus> {
    use repo_service::worker::{NotRecorded, UndoState, UndoStatus};
    vec![
        case(
            "both",
            UndoStatus {
                state: UndoState {
                    undo: some("Commit"),
                    redo: some("Discard"),
                },
                undo_id: None,
                not_recorded: None,
            },
        ),
        case(
            "undoId",
            UndoStatus {
                state: UndoState {
                    undo: some("Commit"),
                    redo: None,
                },
                undo_id: some("18c2f0a1b2c3d4e5"),
                not_recorded: None,
            },
        ),
        case(
            "none",
            UndoStatus {
                state: UndoState {
                    undo: None,
                    redo: None,
                },
                undo_id: None,
                not_recorded: None,
            },
        ),
        case(
            "notRecorded",
            UndoStatus {
                state: UndoState {
                    undo: some("Stage a.txt"),
                    redo: None,
                },
                undo_id: None,
                not_recorded: Some(NotRecorded {
                    id: "18c2f0a1b2c3d4e6".to_string(),
                    label: "Commit “feat: x”".to_string(),
                    message: "failed to write the snapshot: disk full".to_string(),
                }),
            },
        ),
    ]
}

pub fn commit_signatures() -> Cases<git_core::signing::CommitSignature> {
    use git_core::signing::{CommitSignature, SignatureFormat, SignatureStatus};
    let statuses = every!(SignatureStatus {
        Unsigned,
        Good,
        GoodUntrusted,
        Bad,
        UnknownKey,
        Expired,
        ExpiredKey,
        RevokedKey,
        Error
    });
    let formats = every!(SignatureFormat { OpenPgp, Ssh });
    let mut cases: Cases<_> = statuses
        .into_iter()
        .map(|status| {
            case(
                format!("status-{status:?}"),
                CommitSignature {
                    status,
                    format: None,
                    signer: None,
                    key: None,
                    detail: None,
                },
            )
        })
        .collect();
    cases.extend(formats.into_iter().map(|format| {
        case(
            format!("format-{format:?}"),
            CommitSignature {
                status: SignatureStatus::Good,
                format: Some(format),
                signer: some("Ada Lovelace <ada@example.com>"),
                key: some("ABCDEF0123456789"),
                detail: some("gpg: Good signature\n"),
            },
        )
    }));
    cases
}

pub fn undo_outcomes() -> Cases<repo_service::worker::UndoOutcome> {
    use repo_service::worker::UndoOutcome;
    let cases = vec![
        case(
            "Done",
            UndoOutcome::Done {
                label: "Commit".to_string(),
            },
        ),
        case("Nothing", UndoOutcome::Nothing),
        case(
            "RepositoryChanged",
            UndoOutcome::RepositoryChanged {
                label: "Commit".to_string(),
            },
        ),
        case(
            "BranchHeld",
            UndoOutcome::BranchHeld {
                label: "Switch".to_string(),
                message: "main is checked out in another worktree".to_string(),
            },
        ),
        case(
            "FileNotSaved",
            UndoOutcome::FileNotSaved {
                label: "Switch to main".to_string(),
                message: "dump.sql is larger than 50 MB, so its contents weren't saved for \
                          undo, and it has changed since."
                    .to_string(),
            },
        ),
        case("OperationInProgress", UndoOutcome::OperationInProgress),
        case(
            "Superseded",
            UndoOutcome::Superseded {
                label: "Stage b.txt".to_string(),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        UndoOutcome::Done { .. },
        UndoOutcome::Nothing,
        UndoOutcome::RepositoryChanged { .. },
        UndoOutcome::BranchHeld { .. },
        UndoOutcome::FileNotSaved { .. },
        UndoOutcome::OperationInProgress,
        UndoOutcome::Superseded { .. },
    );
    cases
}

pub fn pull_outcomes() -> Cases<git_core::remote::PullOutcome> {
    use git_core::remote::PullOutcome;
    let cases = vec![
        case("UpToDate", PullOutcome::UpToDate),
        case(
            "FastForwarded",
            PullOutcome::FastForwarded {
                upstream_ref: "refs/remotes/origin/main".to_string(),
            },
        ),
        case(
            "Diverged",
            PullOutcome::Diverged {
                upstream_ref: "refs/remotes/origin/main".to_string(),
            },
        ),
        case(
            "NoFastForward",
            PullOutcome::NoFastForward {
                upstream_ref: "refs/remotes/origin/main".to_string(),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        PullOutcome::UpToDate,
        PullOutcome::FastForwarded { .. },
        PullOutcome::Diverged { .. },
        PullOutcome::NoFastForward { .. },
    );
    cases
}

pub fn stash_entries() -> Cases<git_core::stash::StashEntry> {
    vec![
        case(
            "plain",
            git_core::stash::StashEntry {
                index: 0,
                message: "WIP on main: Add".to_string(),
                commit_id: "1515151515151515151515151515151515151515".to_string(),
                base_id: Some("1414141414141414141414141414141414141414".to_string()),
                branch: Some("main".to_string()),
                timestamp: 1_700_000_000,
                file_count: 3,
                has_staged_changes: true,
            },
        ),
        case(
            "no-branch",
            git_core::stash::StashEntry {
                index: 1,
                message: "autostash".to_string(),
                commit_id: "1616161616161616161616161616161616161616".to_string(),
                base_id: None,
                branch: None,
                timestamp: 1_700_000_000,
                file_count: 1,
                has_staged_changes: false,
            },
        ),
    ]
}

pub fn stash_apply_outcomes() -> Cases<git_core::stash::StashApplyOutcome> {
    use git_core::stash::StashApplyOutcome;
    let cases = vec![
        case("Applied", StashApplyOutcome::Applied),
        case(
            "Conflicted",
            StashApplyOutcome::Conflicted {
                files: strings(&["a.txt"]),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        StashApplyOutcome::Applied,
        StashApplyOutcome::Conflicted { .. },
    );
    cases
}

pub fn stash_switch_outcomes() -> Cases<git_core::branch::StashSwitchOutcome> {
    use git_core::branch::StashSwitchOutcome;
    let cases = vec![
        case("Stashed", StashSwitchOutcome::Stashed),
        case("Reapplied", StashSwitchOutcome::Reapplied),
        case(
            "Conflicted",
            StashSwitchOutcome::Conflicted {
                files: strings(&["a.txt"]),
            },
        ),
        case(
            "NotReapplied",
            StashSwitchOutcome::NotReapplied {
                reason: "The stash list changed; refresh and try again.".to_string(),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        StashSwitchOutcome::Stashed,
        StashSwitchOutcome::Reapplied,
        StashSwitchOutcome::Conflicted { .. },
        StashSwitchOutcome::NotReapplied { .. },
    );
    cases
}

pub fn pull_strategies() -> Cases<git_core::remote::PullStrategy> {
    use git_core::remote::PullStrategy;
    let cases = vec![
        case("Merge", PullStrategy::Merge),
        case("Rebase", PullStrategy::Rebase),
        case("RebaseMerges", PullStrategy::RebaseMerges),
        case("FastForwardOnly", PullStrategy::FastForwardOnly),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, strategy)| strategy),
        PullStrategy::Merge,
        PullStrategy::Rebase,
        PullStrategy::RebaseMerges,
        PullStrategy::FastForwardOnly,
    );
    cases
}

pub fn stash_files() -> Cases<git_core::stash::StashFiles> {
    vec![
        case(
            "with-untracked",
            git_core::stash::StashFiles {
                tracked: strings(&["a.txt"]),
                untracked: strings(&["new.txt"]),
                untracked_commit_id: some("1616161616161616161616161616161616161616"),
            },
        ),
        case(
            "tracked-only",
            git_core::stash::StashFiles {
                tracked: strings(&["a.txt"]),
                untracked: Vec::new(),
                untracked_commit_id: None,
            },
        ),
    ]
}

/// #1158: a file's blame, each commit once; the second commit's line sits between the first's.
/// #1302: each line's number in its commit, and the file before the commit where it had one.
pub fn blames() -> Cases<Vec<git_core::blame::BlameLine>> {
    let line = |line_number: usize, content: &str, commit: &str, author: &str, timestamp: i64| {
        git_core::blame::BlameLine {
            line_number,
            content: content.to_string(),
            commit_id: commit.repeat(40),
            short_id: commit.repeat(7),
            author_name: author.to_string(),
            timestamp,
            orig_line_number: line_number,
            previous: None,
            boundary: false,
        }
    };
    let before = |mut line: git_core::blame::BlameLine, orig: usize, commit: &str, path: &str| {
        line.orig_line_number = orig;
        line.previous = Some(git_core::blame::BlamePrevious {
            commit_id: commit.repeat(40),
            path: path.to_string(),
        });
        line
    };
    vec![
        case("empty", Vec::new()),
        case(
            "twoCommits",
            vec![
                line(1, "fn main() {", "1", "Ada Lovelace", 1_700_000_300),
                before(
                    line(2, "    run();", "2", "Grace Hopper", 1_700_000_400),
                    5,
                    "1",
                    "src/old.rs",
                ),
                line(3, "}", "1", "Ada Lovelace", 1_700_000_300),
            ],
        ),
    ]
}

pub fn merge_outcomes() -> Cases<git_core::merge::MergeOutcome> {
    use git_core::merge::MergeOutcome;
    let cases = vec![
        case("UpToDate", MergeOutcome::UpToDate),
        case("FastForwarded", MergeOutcome::FastForwarded),
        case("Merged", MergeOutcome::Merged),
        case("Squashed", MergeOutcome::Squashed),
        case(
            "Conflicted",
            MergeOutcome::Conflicted {
                files: strings(&["a.txt"]),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, outcome)| outcome),
        MergeOutcome::UpToDate,
        MergeOutcome::FastForwarded,
        MergeOutcome::Merged,
        MergeOutcome::Squashed,
        MergeOutcome::Conflicted { .. },
    );
    cases
}

/// `getMergePreview` answers (#1346): a merge that conflicts (one file under a merge driver),
/// and one whose costly parts ran out of time and that the app refuses.
pub fn merge_previews() -> Cases<git_core::merge::MergePreview> {
    use git_core::merge::{MergePreview, PreviewConflict, PreviewFile};
    vec![
        case(
            "conflicting",
            MergePreview {
                up_to_date: false,
                fast_forward: false,
                incoming: Some(3),
                files: Some(vec![
                    PreviewFile {
                        path: "src/a.rs".into(),
                        insertions: 12,
                        deletions: 4,
                        binary: false,
                    },
                    PreviewFile {
                        path: "logo.png".into(),
                        insertions: 0,
                        deletions: 0,
                        binary: true,
                    },
                ]),
                conflicts: Some(vec![
                    PreviewConflict {
                        path: "src/a.rs".into(),
                        merge_driver: None,
                    },
                    PreviewConflict {
                        path: "Cargo.lock".into(),
                        merge_driver: Some("lockmerge".into()),
                    },
                ]),
                refusal: None,
            },
        ),
        case(
            "unchecked-refused",
            MergePreview {
                up_to_date: false,
                fast_forward: true,
                incoming: None,
                files: None,
                conflicts: None,
                refusal: Some("'secret' uses the filter driver 'crypt'".into()),
            },
        ),
    ]
}

pub fn merge_options() -> Cases<git_core::merge::MergeOptions> {
    every!(FastForward { Allow, Never, Only })
        .into_iter()
        .enumerate()
        .map(|(index, fast_forward)| {
            let squash = index % 2 == 1;
            case(
                format!("{fast_forward:?}-squash-{squash}"),
                git_core::merge::MergeOptions {
                    fast_forward,
                    squash,
                    pull: false,
                },
            )
        })
        .collect()
}

pub fn conflict_segments() -> Cases<git_core::merge::ConflictSegment> {
    use git_core::merge::ConflictSegment;
    let cases = vec![
        case(
            "Clean",
            ConflictSegment::Clean {
                content: "same\n".to_string(),
            },
        ),
        case(
            "Conflict",
            ConflictSegment::Conflict {
                ours: "ours\n".to_string(),
                base: "base\n".to_string(),
                theirs: "theirs\n".to_string(),
            },
        ),
        case(
            "Conflict-no-base",
            ConflictSegment::Conflict {
                ours: "ours\n".to_string(),
                base: String::new(),
                theirs: "theirs\n".to_string(),
            },
        ),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, segment)| segment),
        ConflictSegment::Clean { .. },
        ConflictSegment::Conflict { .. },
    );
    cases
}

pub fn rebase_plan_commits() -> Cases<git_core::rebase::RebasePlanCommit> {
    vec![case(
        "plain",
        git_core::rebase::RebasePlanCommit {
            id: "1818181818181818181818181818181818181818".to_string(),
            short_id: "1818181".to_string(),
            summary: "Add".to_string(),
            author_name: "Ada Lovelace".to_string(),
            timestamp: 1_700_000_400,
            merge: false,
        },
    )]
}

pub fn rebase_step_results() -> Cases<git_core::rebase::RebaseStepResult> {
    use git_core::rebase::RebaseStepResult;
    let cases = vec![
        case(
            "Conflicted",
            RebaseStepResult::Conflicted {
                files: strings(&["a.txt"]),
            },
        ),
        case("PausedForEdit", RebaseStepResult::PausedForEdit),
        case("Advanced", RebaseStepResult::Advanced),
        case("Done", RebaseStepResult::Done),
    ];
    assert_every_variant!(
        cases.iter().map(|(_, result)| result),
        RebaseStepResult::Conflicted { .. },
        RebaseStepResult::PausedForEdit,
        RebaseStepResult::Advanced,
        RebaseStepResult::Done,
    );
    cases
}

pub fn forge_repositories() -> Cases<git_core::forge::ForgeRepository> {
    use git_core::forge::ForgeProvider;
    every!(ForgeProvider { GitHub, Bitbucket })
        .into_iter()
        .map(|provider| {
            case(
                format!("{provider:?}"),
                git_core::forge::ForgeRepository {
                    provider,
                    host: "example.com".to_string(),
                    owner: "ada".to_string(),
                    name: "app".to_string(),
                    remote_name: "origin".to_string(),
                },
            )
        })
        .collect()
}

fn pull_request() -> repo_service::pull_requests::PullRequest {
    repo_service::pull_requests::PullRequest {
        id: "PR_1".to_string(),
        number: 42,
        title: "Add the graph".to_string(),
        url: "https://example.com/ada/app/pull/42".to_string(),
        author: "ada".to_string(),
        source_branch: "topic".to_string(),
        target_branch: "main".to_string(),
        state: "open".to_string(),
        head_repository: None,
        same_repository: false,
    }
}

pub fn pull_requests() -> Cases<repo_service::pull_requests::PullRequest> {
    vec![
        case("plain", pull_request()),
        case(
            "same-repository",
            repo_service::pull_requests::PullRequest {
                head_repository: Some("ada/app".to_string()),
                same_repository: true,
                ..pull_request()
            },
        ),
    ]
}

/// `fetchPullRequest` answers (#1348): a fork's pull ref, and a branch with its upstream.
pub fn pull_request_heads() -> Cases<git_core::remote::PullRequestHead> {
    use git_core::remote::PullRequestHead;
    vec![
        case(
            "fork",
            PullRequestHead {
                commit_id: "1111111111111111111111111111111111111111".to_string(),
                ref_name: "refs/remotes/origin/pr/42".to_string(),
                upstream: None,
            },
        ),
        case(
            "same-repository",
            PullRequestHead {
                commit_id: "2222222222222222222222222222222222222222".to_string(),
                ref_name: "refs/remotes/origin/pr/42".to_string(),
                upstream: Some(("origin".to_string(), "topic".to_string())),
            },
        ),
    ]
}

/// `setPullRequestBranch` answers (#1348): every outcome.
pub fn pull_request_branches() -> Cases<repo_service::pull_requests::PullRequestBranchOutcome> {
    use git_core::branch::PullRequestBranch;
    let cases: Vec<_> = [
        PullRequestBranch::Created,
        PullRequestBranch::UpToDate,
        PullRequestBranch::FastForwarded,
        PullRequestBranch::Reset,
        PullRequestBranch::Diverged,
        PullRequestBranch::CheckedOut,
    ]
    .into_iter()
    .map(|outcome| {
        case(
            format!("{outcome:?}"),
            repo_service::pull_requests::PullRequestBranchOutcome {
                name: "pr/42-topic".to_string(),
                outcome,
            },
        )
    })
    .collect();
    assert_every_variant!(
        cases.iter().map(|(_, branch)| &branch.outcome),
        PullRequestBranch::Created,
        PullRequestBranch::UpToDate,
        PullRequestBranch::FastForwarded,
        PullRequestBranch::Reset,
        PullRequestBranch::Diverged,
        PullRequestBranch::CheckedOut,
    );
    cases
}

pub fn pull_request_lists() -> Cases<repo_service::pull_requests::PullRequestList> {
    vec![
        case(
            "truncated",
            repo_service::pull_requests::PullRequestList {
                pull_requests: vec![pull_request()],
                truncated: true,
            },
        ),
        case(
            "empty",
            repo_service::pull_requests::PullRequestList {
                pull_requests: Vec::new(),
                truncated: false,
            },
        ),
    ]
}

pub fn recent_authors() -> Cases<git_core::commit::SignatureInput> {
    vec![case(
        "plain",
        git_core::commit::SignatureInput {
            name: "Ada Lovelace".to_string(),
            email: "ada@example.com".to_string(),
        },
    )]
}

/// A finished log entry with nothing in it but its name, id and outcome.
fn operation_entry(
    id: u64,
    name: &str,
    outcome: repo_service::oplog::OperationOutcome,
) -> repo_service::oplog::OperationEntry {
    repo_service::oplog::OperationEntry {
        id,
        name: name.to_string(),
        target: None,
        params: Vec::new(),
        started_at: 1_700_000_000_000,
        duration_ms: Some(12),
        outcome,
        message: None,
        error_kind: None,
        transfer_error: None,
        remote_failures: Vec::new(),
        runs: Vec::new(),
        rerun: None,
    }
}

/// Operation log pages (#888): every outcome, every `Rerun` and program run status, a running
/// entry, a Fetch all's remote failures, and an empty last page.
pub fn operation_log_pages() -> Cases<repo_service::oplog::OperationPage> {
    use git_core::process::ProgramRunStatus;
    use git_core::remote::TransferErrorKind;
    use repo_service::oplog::{
        OperationOutcome, OperationPage, OperationParam, OperationRun, RemoteFailure, Rerun,
    };
    let reruns = vec![
        Rerun::Fetch {
            remote_name: "origin".into(),
            prune: Some(true),
        },
        Rerun::FetchAll { prune: None },
        Rerun::Pull,
        Rerun::PushCurrentBranch {
            remote_name: "origin".into(),
            no_verify: false,
        },
        Rerun::PushBranch {
            remote_name: "origin".into(),
            local_branch: "main".into(),
            remote_branch: "topic".into(),
            set_upstream: true,
            no_verify: true,
        },
        Rerun::PushTags {
            remote_name: "origin".into(),
            names: strings(&["v1", "v2"]),
            no_verify: false,
        },
        Rerun::PushCommit {
            remote_name: "origin".into(),
            commit_id: "0123456789abcdef0123456789abcdef01234567".into(),
            remote_branch: some("review"),
            no_verify: false,
        },
        Rerun::PushCommit {
            remote_name: "origin".into(),
            commit_id: "0123456789abcdef0123456789abcdef01234567".into(),
            remote_branch: None,
            no_verify: true,
        },
        Rerun::PushNotes {
            remote_name: "origin".into(),
            no_verify: false,
        },
        Rerun::UserCommand {
            command_id: "cmd-1".into(),
            context: git_core::user_command::Context {
                commit: some("0123abc"),
                branch: some("main"),
                git_ref: None,
                paths: strings(&["a b.txt"]),
            },
        },
    ];
    assert_every_variant!(
        &reruns,
        Rerun::Fetch { .. },
        Rerun::FetchAll { .. },
        Rerun::Pull,
        Rerun::PushCurrentBranch { .. },
        Rerun::PushBranch { .. },
        Rerun::PushTags { .. },
        Rerun::PushCommit { .. },
        Rerun::PushNotes { .. },
        Rerun::UserCommand { .. },
    );
    let statuses = every!(ProgramRunStatus {
        Succeeded,
        Failed,
        TimedOut,
        Cancelled,
        NotStarted,
    });
    let outcomes = every!(OperationOutcome {
        Running,
        Succeeded,
        Stopped,
        Failed,
        Cancelled,
    });

    let mut push = operation_entry(41, "Push", OperationOutcome::Failed);
    push.target = some("origin");
    push.params = vec![OperationParam {
        name: "Skip hooks".into(),
        value: "no".into(),
    }];
    push.message = some("The pre-push hook failed.");
    push.error_kind = Some(repo_service::wire::ErrorKind::Other);
    push.transfer_error = Some(TransferErrorKind::HookFailed);
    push.runs = statuses
        .into_iter()
        .map(|status| OperationRun {
            program: "/repo/.git/hooks/pre-push".into(),
            args: strings(&["origin", "https://***@example.test/r.git"]),
            output: format!("{status:?}\n"),
            status,
        })
        .collect();
    push.rerun = Some(reruns[3].clone());

    let mut fetch_all = operation_entry(40, "Fetch all", OperationOutcome::Succeeded);
    fetch_all.remote_failures = vec![RemoteFailure {
        remote_name: "backup".into(),
        error: TransferErrorKind::TransferFailed,
        message: "failed to resolve address".into(),
    }];
    fetch_all.rerun = Some(reruns[1].clone());

    let mut running = operation_entry(42, "Commit", OperationOutcome::Running);
    running.target = some("Add a file");
    running.duration_ms = None;

    let mut by_outcome: Vec<_> = outcomes
        .into_iter()
        .enumerate()
        .map(|(n, outcome)| operation_entry(30 + n as u64, "Merge", outcome))
        .collect();
    by_outcome.reverse();
    let by_rerun = reruns
        .into_iter()
        .enumerate()
        .map(|(n, rerun)| {
            let mut entry = operation_entry(20 + n as u64, "Fetch", OperationOutcome::Failed);
            entry.rerun = Some(rerun);
            entry
        })
        .rev()
        .collect();

    vec![
        case(
            "first-page",
            OperationPage {
                repo: "/repo".into(),
                entries: vec![running, push, fetch_all],
                has_more: true,
            },
        ),
        case(
            "every-outcome",
            OperationPage {
                repo: "/repo".into(),
                entries: by_outcome,
                has_more: true,
            },
        ),
        case(
            "every-rerun",
            OperationPage {
                repo: "/repo".into(),
                entries: by_rerun,
                has_more: false,
            },
        ),
        case(
            "empty",
            OperationPage {
                repo: "/repo".into(),
                entries: Vec::new(),
                has_more: false,
            },
        ),
    ]
}

/// What an operation log listener is told (#888).
pub fn operation_log_changes() -> Cases<repo_service::oplog::Change> {
    vec![case(
        "entry",
        repo_service::oplog::Change {
            repo: "/repo".into(),
            entry_id: 42,
        },
    )]
}
