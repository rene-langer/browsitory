use super::*;

fn diverged_feature_repo() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "v1\n");
    commit_all(&repo, "base commit");
    let main_branch = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();
    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "feature.txt", "new\n");
    commit_all(&repo, "feature commit");
    git_core::branch::switch_branch(&repo, &main_branch).unwrap();
    write_file(dir.path(), "main.txt", "new\n");
    commit_all(&repo, "main commit");
    (dir, repo)
}

#[test]
fn squash_merge_round_trips_and_is_undoable_and_labelled() {
    let (dir, _repo) = diverged_feature_repo();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let outcome = handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions {
                fast_forward: git_core::merge::FastForward::Allow,
                squash: true,
                pull: false,
            },
            no_events(),
        )
        .unwrap();

    assert_eq!(outcome, git_core::merge::MergeOutcome::Squashed);
    assert!(handle.get_head_info().unwrap().squash_message.is_some());
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Squash merge feature")
    );
    handle.undo().unwrap();
    assert!(handle.get_status().unwrap().is_empty());
    assert!(!dir.path().join("feature.txt").exists());
    assert!(handle.get_head_info().unwrap().squash_message.is_none());
}

#[test]
fn no_ff_merge_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "v1\n");
    commit_all(&repo, "base commit");
    let main_branch = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();
    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "feature.txt", "new\n");
    commit_all(&repo, "feature commit");
    git_core::branch::switch_branch(&repo, &main_branch).unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let outcome = handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions {
                fast_forward: git_core::merge::FastForward::Never,
                squash: false,
                pull: false,
            },
            no_events(),
        )
        .unwrap();

    assert_eq!(outcome, git_core::merge::MergeOutcome::Merged);
    assert!(handle.get_merge_message().unwrap().is_some());
}

#[test]
fn merge_defaults_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    // Set in the repo's own config so a global `merge.ff` cannot leak in (issue #111).
    repo.config().unwrap().set_str("merge.ff", "only").unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    let defaults = worker.handle().merge_defaults().unwrap();

    assert_eq!(defaults.fast_forward, git_core::merge::FastForward::Only);
    assert!(!defaults.squash);
}

/// #1346: the merge dialog's preview, read through the worker.
#[test]
fn merge_preview_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("feature", &head, false).unwrap();
    repo.set_head("refs/heads/feature").unwrap();
    write_file(dir.path(), "b.txt", "b\nb\n");
    commit_all(&repo, "feature");
    repo.set_head(head_branch_ref(&repo, &head).as_str())
        .unwrap();
    let mut checkout = git2::build::CheckoutBuilder::new();
    repo.checkout_head(Some(checkout.force())).unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    let preview = worker.handle().merge_preview("feature".into()).unwrap();

    assert!(preview.fast_forward);
    assert_eq!(preview.incoming, Some(1));
    assert_eq!(
        preview.files.map(|files| files
            .into_iter()
            .map(|file| (file.path, file.insertions))
            .collect::<Vec<_>>()),
        Some(vec![("b.txt".to_string(), 2)])
    );
}

/// The branch other than `feature` that points at `commit`: the repository's first branch.
fn head_branch_ref(repo: &Repository, commit: &git2::Commit) -> String {
    repo.branches(Some(git2::BranchType::Local))
        .unwrap()
        .map(|branch| branch.unwrap().0)
        .find(|branch| {
            branch.name().unwrap() != Some("feature") && branch.get().target() == Some(commit.id())
        })
        .map(|branch| branch.get().name().unwrap().to_string())
        .unwrap()
}

#[test]
fn start_merge_and_get_merge_message_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "shared.txt", "line one\nline two\n");
    commit_all(&repo, "base commit");
    let main_branch = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();

    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "shared.txt", "line one\nfeature two\n");
    commit_all(&repo, "feature commit");
    git_core::branch::switch_branch(&repo, &main_branch).unwrap();
    write_file(dir.path(), "shared.txt", "line one\nmain two\n");
    commit_all(&repo, "main commit");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let outcome = handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();

    assert!(matches!(
        outcome,
        git_core::merge::MergeOutcome::Conflicted { .. }
    ));
    assert!(handle
        .get_merge_message()
        .unwrap()
        .unwrap()
        .contains("feature"));
}

#[test]
fn get_conflict_hunks_then_resolve_conflict_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "shared.txt", "line one\nline two\n");
    commit_all(&repo, "base commit");
    let main_branch = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();

    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "shared.txt", "line one\nfeature two\n");
    commit_all(&repo, "feature commit");
    git_core::branch::switch_branch(&repo, &main_branch).unwrap();
    write_file(dir.path(), "shared.txt", "line one\nmain two\n");
    commit_all(&repo, "main commit");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();

    let segments = handle.get_conflict_hunks("shared.txt".into()).unwrap();
    assert!(!segments.is_empty());

    handle
        .resolve_conflict("shared.txt".into(), "line one\nresolved\n".into())
        .unwrap();

    // Resolving and staging a conflict does not empty the status list — the file now
    // differs from HEAD, so it shows as one staged entry, exactly like any other staged
    // change. It only leaves `status()` once actually committed.
    let status = handle.get_status().unwrap();
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].path, "shared.txt");
    assert!(status[0].staged);
    assert_eq!(status[0].kind, git_core::status::StatusKind::Modified);
}

#[test]
fn abort_merge_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "shared.txt", "line one\nline two\n");
    commit_all(&repo, "base commit");
    let main_branch = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();

    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "shared.txt", "line one\nfeature two\n");
    commit_all(&repo, "feature commit");
    git_core::branch::switch_branch(&repo, &main_branch).unwrap();
    write_file(dir.path(), "shared.txt", "line one\nmain two\n");
    commit_all(&repo, "main commit");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();

    handle.abort_merge().unwrap();

    assert!(handle.get_merge_message().unwrap().is_none());
    assert!(handle.get_status().unwrap().is_empty());
}

#[test]
fn resolve_add_delete_conflict_round_trips_through_the_worker() {
    let (dir, mut repo) = init_repo();
    write_file(dir.path(), "shared.txt", "v1\n");
    commit_all(&repo, "base commit");
    let main_branch = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();

    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "shared.txt", "v2\n");
    commit_all(&repo, "feature commit modifies");
    git_core::branch::switch_branch(&repo, &main_branch).unwrap();
    std::fs::remove_file(dir.path().join("shared.txt")).unwrap();
    git_core::stage::stage_file(&repo, "shared.txt").unwrap();
    git_core::commit::commit(
        &mut repo,
        "main commit deletes",
        git_core::hooks::HookOptions::default(),
    )
    .unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();

    handle
        .resolve_add_delete_conflict(
            "shared.txt".into(),
            git_core::merge::FileConflictChoice::Theirs,
        )
        .unwrap();

    let status = handle.get_status().unwrap();
    assert_eq!(status.len(), 1);
    assert!(status[0].staged);
}

/// While a merge is paused no undo snapshot re-reads the index before a command; an unstage
/// must still start from the index git wrote, not from the app's last status read (#1167).
#[test]
fn unstaging_during_a_paused_merge_keeps_what_was_staged_outside() {
    let (dir, repo) = conflicting_branches();
    let d = dir.path();
    write_file(d, "c.txt", "c\n");
    write_file(d, "d.txt", "d\n");
    commit_all(&repo, "more files");
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();
    let outcome = handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();
    assert_eq!(
        outcome,
        MergeOutcome::Conflicted {
            files: vec!["a.txt".to_string()]
        }
    );
    write_file(d, "d.txt", "d, edited\n");
    handle.stage_file("d.txt".into()).unwrap();
    handle.get_status().unwrap();

    // A terminal resolves the conflict and stages another file.
    write_file(d, "a.txt", "resolved\n");
    write_file(d, "c.txt", "c, edited\n");
    let added = test_support::git(d, &["add", "a.txt", "c.txt"]);
    assert!(added.status.success(), "{added:?}");
    handle.unstage_file("d.txt".into()).unwrap();

    let status = test_support::git(d, &["status", "--short"]);
    assert_eq!(
        String::from_utf8_lossy(&status.stdout),
        "M  a.txt\nM  c.txt\n M d.txt\n"
    );
}

/// The same for resolving the other conflict in the app: the conflict resolved outside stays
/// resolved, the file staged outside stays staged (#1167).
#[test]
fn resolving_during_a_paused_merge_keeps_what_was_staged_outside() {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "base\n");
    write_file(d, "b.txt", "base\n");
    write_file(d, "c.txt", "c\n");
    commit_all(&repo, "base");
    let main = repo.head().unwrap().shorthand().unwrap().to_string();
    let added = test_support::git(d, &["checkout", "-q", "-b", "feature"]);
    assert!(added.status.success(), "{added:?}");
    write_file(d, "a.txt", "feature\n");
    write_file(d, "b.txt", "feature\n");
    commit_all(&repo, "feature");
    let switched = test_support::git(d, &["checkout", "-q", &main]);
    assert!(switched.status.success(), "{switched:?}");
    write_file(d, "a.txt", "main\n");
    write_file(d, "b.txt", "main\n");
    commit_all(&repo, "main");
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();
    let outcome = handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();
    assert_eq!(
        outcome,
        MergeOutcome::Conflicted {
            files: vec!["a.txt".to_string(), "b.txt".to_string()]
        }
    );
    handle.get_status().unwrap();

    // A terminal resolves one conflict and stages another file.
    write_file(d, "a.txt", "resolved\n");
    write_file(d, "c.txt", "c, edited\n");
    let added = test_support::git(d, &["add", "a.txt", "c.txt"]);
    assert!(added.status.success(), "{added:?}");
    handle
        .resolve_conflict("b.txt".into(), "resolved b\n".into())
        .unwrap();

    let status = test_support::git(d, &["status", "--short"]);
    assert_eq!(
        String::from_utf8_lossy(&status.stdout),
        "M  a.txt\nM  b.txt\nM  c.txt\n"
    );
}

/// #1033: a fast-forward-only merge of a diverged branch answers `NotFastForward` and changes
/// nothing, as `git merge --ff-only` refuses it.
#[test]
fn a_fast_forward_only_merge_of_a_diverged_branch_answers_not_fast_forward() {
    let (dir, repo) = diverged_feature_repo();
    let head = repo.head().unwrap().target();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let error = handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions {
                fast_forward: git_core::merge::FastForward::Only,
                squash: false,
                pull: false,
            },
            no_events(),
        )
        .unwrap_err();

    assert_eq!(
        error.kind,
        crate::wire::ErrorKind::NotFastForward,
        "{}",
        error.message
    );
    assert_eq!(repo.head().unwrap().target(), head);
    let output = test_support::git(dir.path(), &["merge", "--ff-only", "feature"]);
    assert!(!output.status.success(), "{output:?}");
}

/// #1420: a resolution rerere replayed is forgotten through the worker, as `git rerere forget`.
#[test]
fn a_replayed_resolution_is_forgotten_through_the_worker() {
    let (dir, repo) = conflicting_branches();
    repo.config()
        .unwrap()
        .set_bool("rerere.enabled", true)
        .unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let merge = || {
        handle
            .start_merge(
                "feature".into(),
                git_core::merge::MergeOptions::default(),
                no_events(),
            )
            .unwrap()
    };
    let main = repo.head().unwrap().target().unwrap().to_string();
    merge();
    write_file(dir.path(), "a.txt", "wrong\n");
    handle.mark_resolved("a.txt".into(), false).unwrap();
    handle
        .commit("merged".into(), false, Vec::new(), no_events())
        .unwrap();
    handle
        .reset_to_commit(main, git_core::reset::ResetMode::Hard)
        .unwrap();
    merge();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "wrong\n"
    );
    let marks = || -> Vec<(bool, bool)> {
        handle
            .get_status()
            .unwrap()
            .into_iter()
            .map(|entry| (entry.reused_resolution, entry.recording_resolution))
            .collect()
    };
    assert_eq!(marks(), [(true, false)]);

    handle.forget_resolution("a.txt".into()).unwrap();

    assert_eq!(marks(), [(false, true)]);
    assert_eq!(
        handle.forget_resolution("a.txt".into()).unwrap_err(),
        crate::wire::ErrorDto::from("There is no recorded resolution for 'a.txt'.")
    );
}

/// `git -c protocol.file.allow=always <args>` in `dir`, which must succeed; its trimmed output.
fn sub_git(dir: &Path, args: &[&str]) -> String {
    let mut all = vec!["-c", "protocol.file.allow=always"];
    all.extend_from_slice(args);
    let output = test_support::git(dir, &all);
    assert!(
        output.status.success(),
        "git {args:?} in {dir:?}: {output:?}"
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// A superproject `sup` whose `main` records `sub` at `s1`, cloned twice with
/// `submodule.recurse` on (`ours`, `theirs`). Each clone commits `name` (`local\n`); then `sup`'s
/// `main` records `sub` at `s2`, writing `name` as `up\n` too when `conflict`, and both clones
/// fetch it: the pull has diverged (#1411).
struct PullFixture {
    dir: TempDir,
    s1: String,
    s2: String,
}

impl PullFixture {
    fn ours(&self) -> std::path::PathBuf {
        self.dir.path().join("ours")
    }
    fn theirs(&self) -> std::path::PathBuf {
        self.dir.path().join("theirs")
    }
}

fn diverged_pull_with_submodule(name: &str, conflict: bool) -> PullFixture {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let identity = |path: &Path| {
        sub_git(path, &["config", "user.name", "Test User"]);
        sub_git(path, &["config", "user.email", "test@example.com"]);
        sub_git(path, &["config", "maintenance.auto", "false"]);
        sub_git(path, &["config", "commit.gpgSign", "false"]);
    };
    let sub = root.join("sub");
    std::fs::create_dir(&sub).unwrap();
    sub_git(&sub, &["init", "-q", "-b", "main"]);
    identity(&sub);
    write_file(&sub, "t", "1\n");
    sub_git(&sub, &["add", "t"]);
    sub_git(&sub, &["commit", "-q", "-m", "s1"]);
    let s1 = sub_git(&sub, &["rev-parse", "HEAD"]);
    write_file(&sub, "t", "2\n");
    sub_git(&sub, &["commit", "-q", "-am", "s2"]);
    let s2 = sub_git(&sub, &["rev-parse", "HEAD"]);

    let sup = root.join("sup");
    std::fs::create_dir(&sup).unwrap();
    sub_git(&sup, &["init", "-q", "-b", "main"]);
    identity(&sup);
    sub_git(
        &sup,
        &["submodule", "add", "-q", sub.to_str().unwrap(), "sub"],
    );
    sub_git(&sup.join("sub"), &["checkout", "-q", "--detach", &s1]);
    sub_git(&sup, &["add", "-A"]);
    sub_git(&sup, &["commit", "-q", "-m", "add sub"]);

    for clone in ["ours", "theirs"] {
        sub_git(
            root,
            &[
                "clone",
                "-q",
                "--recurse-submodules",
                sup.to_str().unwrap(),
                clone,
            ],
        );
        let path = root.join(clone);
        identity(&path);
        sub_git(&path, &["config", "submodule.recurse", "true"]);
        sub_git(&path, &["config", "core.hooksPath", ".git/hooks"]);
        write_file(&path, name, "local\n");
        sub_git(&path, &["add", name]);
        sub_git(&path, &["commit", "-q", "-m", "local"]);
    }

    sub_git(&sup.join("sub"), &["checkout", "-q", "--detach", &s2]);
    if conflict {
        write_file(&sup, name, "up\n");
        sub_git(&sup, &["add", name]);
    }
    sub_git(&sup, &["commit", "-q", "-am", "bump sub"]);
    for clone in ["ours", "theirs"] {
        sub_git(&root.join(clone), &["fetch", "-q", "origin"]);
    }
    PullFixture { dir, s1, s2 }
}

/// What a clone looks like: the submodule's commit and branch, the superproject's status and
/// the parents of HEAD.
fn pull_state(clone: &Path) -> String {
    let sub = clone.join("sub");
    let branch = test_support::git(&sub, &["symbolic-ref", "-q", "--short", "HEAD"]);
    format!(
        "sub {} {} t={:?}; status [{}]; HEAD parents {}",
        sub_git(&sub, &["rev-parse", "HEAD"]),
        String::from_utf8(branch.stdout).unwrap().trim(),
        std::fs::read_to_string(sub.join("t")).unwrap(),
        sub_git(clone, &["status", "--porcelain"]),
        sub_git(clone, &["log", "-1", "--format=%P"])
            .split(' ')
            .count(),
    )
}

fn merge_pull(
    handle: &crate::worker::WorkerHandle,
    pull: bool,
) -> Result<MergeOutcome, crate::wire::ErrorDto> {
    handle.start_merge(
        "refs/remotes/origin/main".into(),
        git_core::merge::MergeOptions {
            fast_forward: git_core::merge::FastForward::Allow,
            squash: false,
            pull,
        },
        no_events(),
    )
}

fn commit_merge(
    handle: &crate::worker::WorkerHandle,
) -> Result<git_core::commit::CommitOutcome, crate::wire::ErrorDto> {
    handle.commit("Merge".into(), false, Vec::new(), no_events())
}

/// Pull has diverged → Merge, then Commit: the submodules move once the merge commit is made,
/// as `git pull` (merge) runs `git submodule update --recursive --checkout` after its merge.
#[test]
fn the_commit_of_a_pull_s_clean_merge_moves_the_submodules_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = diverged_pull_with_submodule("l", false);
    let worker = Worker::spawn(fixture.ours()).unwrap();
    let handle = worker.handle();

    assert_eq!(merge_pull(&handle, true).unwrap(), MergeOutcome::Merged);
    assert!(
        pull_state(&fixture.ours()).starts_with(&format!("sub {} ", fixture.s1)),
        "staged only: {}",
        pull_state(&fixture.ours())
    );
    let outcome = commit_merge(&handle).unwrap();
    sub_git(
        &fixture.theirs(),
        &["pull", "-q", "--no-rebase", "--no-edit", "origin", "main"],
    );

    assert!(
        matches!(outcome, git_core::commit::CommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    assert_eq!(pull_state(&fixture.ours()), pull_state(&fixture.theirs()));
    assert!(
        pull_state(&fixture.ours())
            .starts_with(&format!("sub {}  t=\"2\\n\"; status []", fixture.s2)),
        "{}",
        pull_state(&fixture.ours())
    );
}

/// git's pull stops at the conflict and its `git commit` moves no submodule.
#[test]
fn the_commit_of_a_pull_s_conflicted_merge_leaves_the_submodules_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = diverged_pull_with_submodule("f", true);
    let worker = Worker::spawn(fixture.ours()).unwrap();
    let handle = worker.handle();

    let outcome = merge_pull(&handle, true).unwrap();
    assert!(
        matches!(outcome, MergeOutcome::Conflicted { .. }),
        "{outcome:?}"
    );
    let output = test_support::git(
        &fixture.theirs(),
        &["pull", "-q", "--no-rebase", "--no-edit", "origin", "main"],
    );
    assert!(!output.status.success(), "{output:?}");
    for clone in [fixture.ours(), fixture.theirs()] {
        write_file(&clone, "f", "resolved\n");
    }
    handle.stage_file("f".into()).unwrap();
    sub_git(&fixture.theirs(), &["add", "f"]);
    commit_merge(&handle).unwrap();
    sub_git(&fixture.theirs(), &["commit", "-q", "--no-edit"]);

    assert_eq!(pull_state(&fixture.ours()), pull_state(&fixture.theirs()));
    assert!(
        pull_state(&fixture.ours()).starts_with(&format!("sub {} ", fixture.s1)),
        "{}",
        pull_state(&fixture.ours())
    );
}

/// A merge of the same branch that isn't a pull's moves none, as `git merge` doesn't.
#[test]
fn the_commit_of_a_merge_that_isn_t_a_pull_s_leaves_the_submodules_as_git_merge_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = diverged_pull_with_submodule("l", false);
    let worker = Worker::spawn(fixture.ours()).unwrap();
    let handle = worker.handle();

    assert_eq!(merge_pull(&handle, false).unwrap(), MergeOutcome::Merged);
    commit_merge(&handle).unwrap();
    sub_git(
        &fixture.theirs(),
        &["merge", "-q", "--no-edit", "origin/main"],
    );

    assert_eq!(pull_state(&fixture.ours()), pull_state(&fixture.theirs()));
    assert!(
        pull_state(&fixture.ours()).starts_with(&format!("sub {} ", fixture.s1)),
        "{}",
        pull_state(&fixture.ours())
    );
}

/// A submodule the pull can't move once its merge is committed is reported; the commit stands.
#[test]
fn a_submodule_the_pull_s_merge_commit_can_t_move_is_reported() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = diverged_pull_with_submodule("l", false);
    for clone in [fixture.ours(), fixture.theirs()] {
        write_file(&clone.join("sub"), "t", "dirty\n");
    }
    let worker = Worker::spawn(fixture.ours()).unwrap();
    let handle = worker.handle();

    assert_eq!(merge_pull(&handle, true).unwrap(), MergeOutcome::Merged);
    let error = commit_merge(&handle).unwrap_err();
    let output = test_support::git(
        &fixture.theirs(),
        &["pull", "-q", "--no-rebase", "--no-edit", "origin", "main"],
    );
    assert!(!output.status.success(), "{output:?}");

    assert!(
        error.message.contains("sub") && error.message.contains("submodule.recurse"),
        "{}",
        error.message
    );
    assert_eq!(pull_state(&fixture.ours()), pull_state(&fixture.theirs()));
    assert!(
        pull_state(&fixture.ours()).ends_with("HEAD parents 2"),
        "{}",
        pull_state(&fixture.ours())
    );
}
