//! The merge dialog's preview (#1346): what merging a branch into HEAD would bring in, computed
//! without writing anything. The incoming commits are git's `rev-list --count HEAD..theirs`, the
//! files `git diff --numstat HEAD...theirs`, and the conflicts those the merge itself
//! (`start_merge`, run on a twin) stops with; up to date, fast-forward, an unborn HEAD, a merge
//! driver Browsitory doesn't run, a refused merge and a spent time budget each have their
//! answer.

mod common;

use std::path::Path;
use std::time::Duration;

use git2::Repository;
use git_core::merge::{
    merge_preview, start_merge, MergeOptions, MergeOutcome, MergePreview, PreviewConflict,
    PreviewFile,
};

const BUDGET: Duration = Duration::from_secs(30);

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn git_stdout(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn commit_file(dir: &Path, name: &str, contents: &str) {
    common::write_file(dir, name, contents);
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", name]);
}

/// `main`: base (a, b, c with lines); HEAD on `main`, `feature` branched at base.
fn repo() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    common::write_file(path, "a", "1\n2\n3\n");
    common::write_file(path, "b", "b\n");
    common::write_file(path, "c", "c\n");
    git(path, &["add", "."]);
    git(path, &["commit", "-q", "-m", "base"]);
    git(path, &["branch", "feature"]);
    (dir, repo)
}

/// git's view of merging `theirs` into HEAD: the incoming count and `--numstat` of
/// `HEAD...theirs`, as `PreviewFile`s sorted by path.
fn git_view(dir: &Path, theirs: &str) -> (usize, Vec<PreviewFile>) {
    let count = git_stdout(dir, &["rev-list", "--count", &format!("HEAD..{theirs}")]);
    let numstat = git_stdout(dir, &["diff", "--numstat", &format!("HEAD...{theirs}")]);
    let mut files: Vec<PreviewFile> = numstat
        .lines()
        .map(|line| {
            let mut fields = line.split('\t');
            let added = fields.next().unwrap();
            let deleted = fields.next().unwrap();
            let path = fields.next().unwrap().to_string();
            PreviewFile {
                path,
                insertions: added.parse().unwrap_or(0),
                deletions: deleted.parse().unwrap_or(0),
                binary: added == "-",
            }
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    (count.trim().parse().unwrap(), files)
}

/// The files `start_merge` stops with on a twin of `dir`, sorted (empty when it doesn't
/// conflict).
fn merge_conflicts(dir: &Path, theirs: &str) -> Vec<String> {
    let (_twin_dir, twin) = common::twin(dir);
    match start_merge(&twin, theirs, MergeOptions::default()).unwrap() {
        MergeOutcome::Conflicted { mut files } => {
            files.sort();
            files
        }
        _ => Vec::new(),
    }
}

fn preview(repo: &Repository, theirs: &str) -> MergePreview {
    merge_preview(repo, theirs, BUDGET).unwrap()
}

fn sorted_files(preview: &MergePreview) -> Vec<PreviewFile> {
    let mut files = preview.files.clone().expect("files checked in time");
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

fn conflict_paths(preview: &MergePreview) -> Vec<String> {
    let mut paths: Vec<String> = preview
        .conflicts
        .as_ref()
        .expect("conflicts checked in time")
        .iter()
        .map(|conflict| conflict.path.clone())
        .collect();
    paths.sort();
    paths
}

/// The git status and HEAD, to show the preview wrote nothing.
fn state(dir: &Path) -> (String, String, String) {
    (
        git_stdout(dir, &["status", "--porcelain", "--untracked-files=all"]),
        git_stdout(dir, &["rev-parse", "HEAD"]),
        git_stdout(dir, &["ls-files", "--stage"]),
    )
}

#[test]
fn a_clean_merge_previews_its_commits_and_files_as_git_counts_them() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "b", "b\nb2\nb3\n");
    commit_file(path, "d", "d\n");
    git(path, &["rm", "-q", "c"]);
    git(path, &["commit", "-q", "-m", "rm c"]);
    git(path, &["switch", "-q", "main"]);
    commit_file(path, "a", "1\n2\n3\n4\n");
    let before = state(path);

    let preview = preview(&repo, "feature");

    let (incoming, files) = git_view(path, "feature");
    assert_eq!(preview.incoming, Some(incoming));
    assert_eq!(incoming, 3);
    assert_eq!(sorted_files(&preview), files);
    assert!(!preview.up_to_date);
    assert!(!preview.fast_forward);
    assert_eq!(conflict_paths(&preview), Vec::<String>::new());
    assert_eq!(merge_conflicts(path, "feature"), Vec::<String>::new());
    assert_eq!(preview.refusal, None);
    assert_eq!(state(path), before, "the preview wrote nothing");
}

#[test]
fn a_conflicting_merge_previews_the_files_the_merge_stops_with() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "a", "1\ntheirs\n3\n");
    commit_file(path, "b", "theirs\n");
    // Deleted here, changed on main: an add/delete conflict.
    git(path, &["rm", "-q", "c"]);
    git(path, &["commit", "-q", "-m", "rm c"]);
    git(path, &["switch", "-q", "main"]);
    commit_file(path, "a", "1\nours\n3\n");
    commit_file(path, "c", "ours\n");
    let before = state(path);

    let preview = preview(&repo, "feature");

    assert_eq!(conflict_paths(&preview), vec!["a", "c"]);
    assert_eq!(merge_conflicts(path, "feature"), vec!["a", "c"]);
    // git agrees on which files conflict.
    let (twin_dir, _twin) = common::twin(path);
    let _ = test_support::git(twin_dir.path(), &["merge", "-q", "feature"]);
    assert_eq!(
        git_stdout(twin_dir.path(), &["diff", "--name-only", "--diff-filter=U"]),
        "a\nc\n"
    );
    assert!(preview
        .conflicts
        .as_ref()
        .unwrap()
        .iter()
        .all(|conflict| conflict.merge_driver.is_none()));
    let (incoming, files) = git_view(path, "feature");
    assert_eq!(preview.incoming, Some(incoming));
    assert_eq!(sorted_files(&preview), files);
    assert_eq!(state(path), before, "the preview wrote nothing");
}

/// Both sides rename `b`, differently: libgit2's rename/rename conflict, as the merge reports it.
#[test]
fn a_rename_conflict_previews_as_the_merge_reports_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    common::write_file(path, "b", "a long enough line to be found as a rename\n");
    git(path, &["commit", "-q", "-am", "long b"]);
    git(path, &["branch", "-f", "feature"]);
    git(path, &["switch", "-q", "feature"]);
    git(path, &["mv", "b", "theirs-b"]);
    git(path, &["commit", "-q", "-m", "mv theirs"]);
    git(path, &["switch", "-q", "main"]);
    git(path, &["mv", "b", "ours-b"]);
    git(path, &["commit", "-q", "-m", "mv ours"]);

    let preview = preview(&repo, "feature");

    let expected = merge_conflicts(path, "feature");
    assert!(!expected.is_empty(), "the merge conflicts");
    assert_eq!(conflict_paths(&preview), expected);
}

#[test]
fn a_fast_forward_previews_its_commits_and_no_conflicts() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "d", "d\n");
    commit_file(path, "a", "1\n2\n");
    git(path, &["switch", "-q", "main"]);

    let preview = preview(&repo, "feature");

    let (incoming, files) = git_view(path, "feature");
    assert_eq!(preview.incoming, Some(incoming));
    assert_eq!(incoming, 2);
    assert!(preview.fast_forward);
    assert!(!preview.up_to_date);
    assert_eq!(sorted_files(&preview), files);
    assert_eq!(preview.conflicts, Some(Vec::new()));
}

#[test]
fn an_up_to_date_branch_previews_nothing_to_merge() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    commit_file(dir.path(), "d", "d\n");

    let preview = preview(&repo, "feature");

    assert_eq!(
        preview,
        MergePreview {
            up_to_date: true,
            fast_forward: false,
            incoming: Some(0),
            files: Some(Vec::new()),
            conflicts: Some(Vec::new()),
            refusal: None,
        }
    );
}

/// The "Pull has diverged → Merge" path previews a remote-tracking branch by its full ref.
#[test]
fn a_remote_tracking_branch_previews_by_its_full_ref() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "d", "d\n");
    git(path, &["switch", "-q", "main"]);
    git(
        path,
        &["update-ref", "refs/remotes/origin/feature", "feature"],
    );

    let preview = preview(&repo, "refs/remotes/origin/feature");

    assert_eq!(preview.incoming, Some(1));
    assert!(preview.fast_forward);
}

/// A binary file counts no lines, as `--numstat`'s `-`.
#[test]
fn a_binary_file_previews_as_binary() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "feature"]);
    std::fs::write(path.join("bin"), [0u8, 1, 2, 0, 255]).unwrap();
    git(path, &["add", "bin"]);
    git(path, &["commit", "-q", "-m", "bin"]);
    git(path, &["switch", "-q", "main"]);

    let preview = preview(&repo, "feature");

    let (_, files) = git_view(path, "feature");
    assert_eq!(sorted_files(&preview), files);
    assert!(files[0].binary);
}

/// A branch without commits: the merge fast-forwards it to every commit of `theirs` (#1361).
#[test]
fn an_unborn_branch_previews_a_fast_forward_to_every_commit() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "d", "d\n");
    git(path, &["switch", "-q", "--orphan", "fresh"]);

    let preview = preview(&repo, "feature");

    assert_eq!(preview.incoming, Some(2));
    assert!(preview.fast_forward);
    assert!(!preview.up_to_date);
    assert_eq!(conflict_paths(&preview), Vec::<String>::new());
    let mut paths: Vec<String> = sorted_files(&preview)
        .into_iter()
        .map(|file| file.path)
        .collect();
    paths.sort();
    assert_eq!(paths, vec!["a", "b", "c", "d"]);
}

/// A file both sides changed whose `merge` attribute names a configured driver: Browsitory
/// doesn't run it (#1165), so the merge leaves it conflicted, and the preview names the driver.
#[test]
fn a_conflict_left_for_a_merge_driver_names_the_driver() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    commit_file(path, ".gitattributes", "b merge=lockmerge\n");
    git(path, &["config", "merge.lockmerge.driver", "false"]);
    git(path, &["branch", "-f", "feature"]);
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "b", "theirs\n");
    git(path, &["switch", "-q", "main"]);
    commit_file(path, "b", "ours\n");

    let preview = preview(&repo, "feature");

    assert_eq!(
        preview.conflicts,
        Some(vec![PreviewConflict {
            path: "b".into(),
            merge_driver: Some("lockmerge".into()),
        }])
    );
    assert_eq!(merge_conflicts(path, "feature"), vec!["b"]);
}

/// A merge the app refuses (it would write a file under an external filter driver, #1063): the
/// preview says so in the merge's own words.
#[test]
fn a_merge_the_app_refuses_previews_the_refusal() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    commit_file(path, ".gitattributes", "secret filter=crypt\n");
    git(path, &["branch", "-f", "feature"]);
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "secret", "s\n");
    git(path, &["switch", "-q", "main"]);
    commit_file(path, "a", "1\n2\n3\n4\n");
    git(path, &["config", "filter.crypt.clean", "false"]);
    git(path, &["config", "filter.crypt.smudge", "false"]);

    let preview = preview(&repo, "feature");

    let (_twin_dir, twin) = common::twin(path);
    let refused = start_merge(&twin, "feature", MergeOptions::default()).unwrap_err();
    assert_eq!(preview.refusal, Some(refused.to_string()));
}

/// The same for a fast-forward, which refuses at its checkout.
#[test]
fn a_fast_forward_the_app_refuses_previews_the_refusal() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    commit_file(path, ".gitattributes", "secret filter=crypt\n");
    git(path, &["branch", "-f", "feature"]);
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "secret", "s\n");
    git(path, &["switch", "-q", "main"]);
    git(path, &["config", "filter.crypt.clean", "false"]);
    git(path, &["config", "filter.crypt.smudge", "false"]);

    let preview = preview(&repo, "feature");

    let (_twin_dir, twin) = common::twin(path);
    let refused = start_merge(&twin, "feature", MergeOptions::default()).unwrap_err();
    assert!(preview.fast_forward);
    assert_eq!(preview.refusal, Some(refused.to_string()));
}

/// With no time left, the costly parts are left unchecked (`None`); what the merge would be
/// (up to date, fast-forward) is always known.
#[test]
fn a_spent_budget_leaves_the_costly_parts_unchecked() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "feature"]);
    commit_file(path, "d", "d\n");
    git(path, &["switch", "-q", "main"]);
    commit_file(path, "e", "e\n");

    let preview = merge_preview(&repo, "feature", Duration::ZERO).unwrap();

    assert_eq!(
        preview,
        MergePreview {
            up_to_date: false,
            fast_forward: false,
            incoming: None,
            files: None,
            conflicts: None,
            refusal: None,
        }
    );
}

#[test]
fn a_missing_branch_is_an_error() {
    let (_dir, repo) = repo();
    assert!(merge_preview(&repo, "nope", BUDGET).is_err());
}

/// More incoming commits than the walk checks the time after (every 256): all of them count.
#[test]
fn many_incoming_commits_are_all_counted() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    let mut tip = repo.revparse_single("feature").unwrap().id();
    let tree = repo.find_commit(tip).unwrap().tree().unwrap();
    let signature = git2::Signature::now("Test User", "test@example.com").unwrap();
    for index in 0..300 {
        let parent = repo.find_commit(tip).unwrap();
        tip = repo
            .commit(
                None,
                &signature,
                &signature,
                &format!("c{index}"),
                &tree,
                &[&parent],
            )
            .unwrap();
    }
    repo.reference("refs/heads/feature", tip, true, "test")
        .unwrap();
    git(path, &["commit", "-q", "--allow-empty", "-m", "ours"]);

    let preview = preview(&repo, "feature");

    let (incoming, _) = git_view(path, "feature");
    assert_eq!(incoming, 300);
    assert_eq!(preview.incoming, Some(300));
}

/// Unrelated histories have no merge base: the files are every file of theirs, as the merge
/// brings them all in.
#[test]
fn unrelated_histories_preview_every_file_of_theirs() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "--orphan", "other"]);
    commit_file(path, "x", "x\n");
    commit_file(path, "y", "y\ny\n");
    git(path, &["switch", "-q", "main"]);

    let preview = preview(&repo, "other");

    assert_eq!(preview.incoming, Some(2));
    assert_eq!(
        sorted_files(&preview),
        vec![
            PreviewFile {
                path: "x".into(),
                insertions: 1,
                deletions: 0,
                binary: false,
            },
            PreviewFile {
                path: "y".into(),
                insertions: 2,
                deletions: 0,
                binary: false,
            },
        ]
    );
}

/// HEAD that can't be read is an error, not an unborn branch to fast-forward.
#[test]
fn an_unreadable_head_is_an_error() {
    let (dir, repo) = repo();
    std::fs::write(dir.path().join(".git/HEAD"), "not a ref\n").unwrap();
    assert!(merge_preview(&repo, "feature", BUDGET).is_err());
}
