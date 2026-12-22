//! A switch, checkout or fast-forward checks the target out before it moves HEAD or the branch
//! (#1544). When that ref update fails (another git process holds the lock, or the reflog can't
//! be written), the index and the work tree must be as they were, every kind of local change
//! included.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::{init_repo, write_file};
use git2::{Oid, Repository};
use git_core::branch::{checkout_commit, create_branch, stash_and_switch, switch_branch};
use git_core::merge::{start_merge, MergeOptions};
use git_core::remote::pull_after_fetch;
use git_core::reset::{reset_to, ResetMode};

const FILE: u32 = 0o100644;

struct Fixture {
    dir: tempfile::TempDir,
    repo: Repository,
    base: Oid,
    topic: Oid,
}

/// `main` (checked out) at `base`; `topic` and `origin/main`, main's upstream, one commit ahead:
/// it changes `a.txt`, deletes `d/gone.txt`, adds `new/added.txt` and (though ignored) `x.log`,
/// and has a folder where `swap` was a file.
fn fixture() -> Fixture {
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    let kept = [
        (".gitignore", "*.log\n", FILE),
        ("other.txt", "other\n", FILE),
        ("rm.txt", "rm\n", FILE),
        ("same.txt", "same\n", FILE),
    ];
    let mut files = kept.to_vec();
    files.extend([
        ("a.txt", "a\n", FILE),
        ("d/gone.txt", "gone\n", FILE),
        ("swap", "swap\n", FILE),
    ]);
    let base = common::commit_tree(&repo, &files, &[], "base");
    let mut files = kept.to_vec();
    files.extend([
        ("a.txt", "a, topic\n", FILE),
        ("new/added.txt", "added\n", FILE),
        ("swap/f.txt", "f\n", FILE),
        ("x.log", "topic's log\n", FILE),
    ]);
    let topic = common::commit_tree(&repo, &files, &[base], "topic");
    for (name, id) in [
        ("refs/heads/main", base),
        ("refs/heads/topic", topic),
        ("refs/remotes/origin/main", topic),
    ] {
        repo.reference(name, id, true, "test").unwrap();
    }
    repo.remote("origin", "unused").unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("branch.main.remote", "origin").unwrap();
    config
        .set_str("branch.main.merge", "refs/heads/main")
        .unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    Fixture {
        dir,
        repo,
        base,
        topic,
    }
}

/// HEAD, the refs, the index (path, blob, mode, extended flags), the status, and every file and
/// folder of the work tree with its content.
#[derive(Debug, PartialEq)]
struct State {
    head: String,
    refs: BTreeMap<String, Option<Oid>>,
    index: Vec<(String, Oid, u32, u16)>,
    status: Vec<(String, git2::Status)>,
    files: BTreeMap<String, Option<Vec<u8>>>,
}

fn state(repo: &Repository) -> State {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|name| name == ".git") {
                continue;
            }
            let rel = path.strip_prefix(root).unwrap().to_string_lossy();
            let rel = rel.replace('\\', "/");
            if path.is_dir() {
                out.insert(rel, None);
                walk(root, &path, out);
            } else {
                out.insert(rel, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    // A handle of its own: what is on disk, not what `repo` holds in memory.
    let repo = Repository::open(repo.workdir().unwrap()).unwrap();
    let mut files = BTreeMap::new();
    let workdir = repo.workdir().unwrap();
    walk(workdir, workdir, &mut files);
    let mut options = git2::StatusOptions::new();
    options.include_untracked(true).recurse_untracked_dirs(true);
    let status = repo
        .statuses(Some(&mut options))
        .unwrap()
        .iter()
        .map(|entry| (entry.path().unwrap().to_string(), entry.status()))
        .collect();
    let head = repo.find_reference("HEAD").unwrap();
    State {
        head: match head.symbolic_target().unwrap() {
            Some(branch) => branch.to_string(),
            None => head.target().unwrap().to_string(),
        },
        refs: repo
            .references()
            .unwrap()
            .map(|reference| {
                let reference = reference.unwrap();
                (reference.name().unwrap().to_string(), reference.target())
            })
            .collect(),
        index: repo
            .index()
            .unwrap()
            .iter()
            .map(|entry| {
                let path = String::from_utf8(entry.path).unwrap();
                (path, entry.id, entry.mode, entry.flags_extended)
            })
            .collect(),
        status,
        files,
    }
}

type Outcome = Result<(), Box<dyn std::error::Error>>;

struct Operation {
    name: &'static str,
    /// The ref it moves.
    moves: &'static str,
    run: fn(&Fixture) -> Outcome,
}

const OPERATIONS: [Operation; 4] = [
    Operation {
        name: "switch",
        moves: "HEAD",
        run: |f| Ok(switch_branch(&f.repo, "topic")?),
    },
    Operation {
        name: "detached checkout",
        moves: "HEAD",
        run: |f| Ok(checkout_commit(&f.repo, &f.topic.to_string())?),
    },
    Operation {
        name: "fast-forward merge",
        moves: "refs/heads/main",
        run: |f| {
            start_merge(&f.repo, "topic", MergeOptions::default())?;
            Ok(())
        },
    },
    Operation {
        name: "fast-forward pull",
        moves: "refs/heads/main",
        run: |f| {
            pull_after_fetch(&f.repo, "origin", "main")?;
            Ok(())
        },
    },
];

fn lock(repo: &Repository, name: &str) -> std::path::PathBuf {
    let path = repo.path().join(format!("{name}.lock"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "").unwrap();
    path
}

/// `name` can be locked, but not moved: its reflog can't be written, a folder being there.
fn block_reflog(repo: &Repository, name: &str) {
    let log = repo.path().join("logs").join(name);
    let _ = std::fs::remove_file(&log);
    write_file(&log, "in-the-way", "");
}

fn stage(repo: &Repository, path: &str) {
    let mut index = repo.index().unwrap();
    index.add_path(Path::new(path)).unwrap();
    index.write().unwrap();
}

fn unstage(repo: &Repository, path: &str) {
    let mut index = repo.index().unwrap();
    index.remove_path(Path::new(path)).unwrap();
    index.write().unwrap();
}

/// Local changes the target doesn't touch, which each operation carries over: staged and then
/// edited again, unstaged, a staged deletion, a staged new file, untracked, ignored.
fn change_locally(f: &Fixture) {
    let path = f.dir.path();
    write_file(path, "same.txt", "staged\n");
    stage(&f.repo, "same.txt");
    write_file(path, "same.txt", "staged, then edited\n");
    write_file(path, "other.txt", "edited\n");
    std::fs::remove_file(path.join("rm.txt")).unwrap();
    unstage(&f.repo, "rm.txt");
    write_file(path, "mine.txt", "mine\n");
    stage(&f.repo, "mine.txt");
    write_file(path, "untracked/u.txt", "untracked\n");
    write_file(path, "y.log", "ignored\n");
}

#[test]
fn a_locked_ref_leaves_the_files_and_the_index_as_they_were() {
    for operation in OPERATIONS {
        for local_changes in [false, true] {
            let f = fixture();
            if local_changes {
                change_locally(&f);
            }
            let before = state(&f.repo);
            let held = lock(&f.repo, operation.moves);

            let failed = (operation.run)(&f);

            let error = failed.expect_err(operation.name);
            assert!(
                git_core::held_lock::is_lock_held(error.as_ref()),
                "{}: {error}",
                operation.name
            );
            std::fs::remove_file(held).unwrap();
            assert_eq!(state(&f.repo), before, "{}", operation.name);

            // Nothing is left behind that keeps the next try from working.
            (operation.run)(&f).unwrap();
            assert_eq!(common::read(f.dir.path(), "a.txt"), "a, topic\n");
            if local_changes {
                assert_eq!(common::read(f.dir.path(), "other.txt"), "edited\n");
            }
        }
    }
}

#[test]
fn a_ref_that_cant_be_moved_after_the_checkout_leaves_the_local_changes_as_they_were() {
    for operation in OPERATIONS {
        for local_changes in [false, true] {
            let f = fixture();
            if local_changes {
                change_locally(&f);
            }
            block_reflog(&f.repo, operation.moves);
            let before = state(&f.repo);

            let failed = (operation.run)(&f);

            let error = failed.expect_err(operation.name).to_string();
            assert!(error.contains("reflog"), "{}: {error}", operation.name);
            assert!(!error.contains("failed too"), "{}: {error}", operation.name);
            assert_eq!(state(&f.repo), before, "{}", operation.name);
        }
    }
}

/// Local changes at paths the target changes too, which libgit2's safe checkout goes over
/// because the file holds what HEAD or the target has, or is ignored.
#[test]
fn local_changes_the_checkout_goes_over_come_back() {
    type Change = (&'static str, fn(&Fixture));
    let changes: [Change; 8] = [
        ("an edit equal to the target's", |f| {
            write_file(f.dir.path(), "a.txt", "a, topic\n");
        }),
        ("the same edit staged", |f| {
            write_file(f.dir.path(), "a.txt", "a, topic\n");
            stage(&f.repo, "a.txt");
        }),
        ("a change only staged", |f| {
            write_file(f.dir.path(), "a.txt", "staged only\n");
            stage(&f.repo, "a.txt");
            write_file(f.dir.path(), "a.txt", "a\n");
        }),
        ("an unstaged deletion of a file the target deletes", |f| {
            std::fs::remove_file(f.dir.path().join("d/gone.txt")).unwrap();
        }),
        (
            "a file the target deletes, only taken out of the index",
            |f| {
                unstage(&f.repo, "d/gone.txt");
            },
        ),
        ("an ignored file the target has", |f| {
            write_file(f.dir.path(), "x.log", "my log\n");
        }),
        ("an ignored folder where the target has a file", |f| {
            write_file(f.dir.path(), "x.log/mine", "my log\n");
        }),
        ("an empty folder", |f| {
            std::fs::create_dir(f.dir.path().join("new")).unwrap();
        }),
    ];
    for (name, change) in changes {
        for operation in OPERATIONS {
            let f = fixture();
            change(&f);
            block_reflog(&f.repo, operation.moves);
            let before = state(&f.repo);

            let failed = (operation.run)(&f);

            let error = failed.expect_err(operation.name).to_string();
            assert!(
                error.contains("reflog"),
                "{}, {name}: {error}",
                operation.name
            );
            assert_eq!(state(&f.repo), before, "{}, {name}", operation.name);
        }
    }
}

#[cfg(unix)]
#[test]
fn an_executable_file_and_a_link_come_back() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    let base = common::commit_tree(
        &repo,
        &[
            ("link", "a.txt", 0o120000),
            ("run", "#!/bin/sh\n", 0o100755),
        ],
        &[],
        "base",
    );
    let topic = common::commit_tree(&repo, &[("run", "plain\n", 0o100755)], &[base], "topic");
    repo.reference("refs/heads/main", base, true, "test")
        .unwrap();
    repo.reference("refs/heads/topic", topic, true, "test")
        .unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    for edited in [false, true] {
        let content = match edited {
            // The target's own content, unstaged.
            true => "plain\n",
            false => "#!/bin/sh\n",
        };
        write_file(dir.path(), "run", content);
        block_reflog(&repo, "HEAD");

        let error = switch_branch(&repo, "topic").unwrap_err().to_string();

        assert!(error.contains("reflog"), "{error}");
        assert_eq!(
            std::fs::read_link(dir.path().join("link")).unwrap(),
            Path::new("a.txt")
        );
        assert_eq!(common::read(dir.path(), "run"), content);
        let meta = std::fs::metadata(dir.path().join("run")).unwrap();
        assert_eq!(meta.permissions().mode() & 0o111, 0o111);
    }
}

/// The branch is made first, as `git switch -c` does, and stays; nothing else changes.
#[test]
fn a_new_branch_that_cant_be_switched_to_leaves_the_files_alone() {
    let f = fixture();
    change_locally(&f);
    let before = state(&f.repo);
    let held = lock(&f.repo, "HEAD");

    create_branch(&f.repo, "fresh", "topic").unwrap_err();

    std::fs::remove_file(held).unwrap();
    let mut after = state(&f.repo);
    assert_eq!(after.refs.remove("refs/heads/fresh"), Some(Some(f.topic)));
    assert_eq!(after, before);
}

/// A merge or pull into a branch without commits creates the branch after the checkout.
#[test]
fn a_branch_without_commits_that_cant_be_created_leaves_the_files_alone() {
    for pull in [false, true] {
        for locked in [false, true] {
            let f = fixture();
            let path = f.dir.path();
            f.repo.set_head("refs/heads/fresh").unwrap();
            let mut index = f.repo.index().unwrap();
            index.clear().unwrap();
            index.write().unwrap();
            for name in [
                ".gitignore",
                "a.txt",
                "other.txt",
                "rm.txt",
                "same.txt",
                "swap",
            ] {
                std::fs::remove_file(path.join(name)).unwrap();
            }
            std::fs::remove_dir_all(path.join("d")).unwrap();
            write_file(path, "mine.txt", "mine\n");
            stage(&f.repo, "mine.txt");
            write_file(path, "untracked.txt", "untracked\n");
            if locked {
                lock(&f.repo, "refs/heads/fresh");
            } else {
                block_reflog(&f.repo, "refs/heads/fresh");
            }
            let before = state(&f.repo);

            let done = match pull {
                true => pull_after_fetch(&f.repo, "origin", "main").is_ok(),
                false => start_merge(&f.repo, "topic", MergeOptions::default()).is_ok(),
            };

            assert!(!done, "pull: {pull}, locked: {locked}");
            assert_eq!(state(&f.repo), before, "pull: {pull}, locked: {locked}");
        }
    }
}

/// A reset writes the index and the files before it moves the branch, as git does (#796); a
/// branch that is locked is noticed first.
#[test]
fn a_reset_of_a_locked_branch_changes_nothing() {
    for mode in [ResetMode::Mixed, ResetMode::Hard] {
        for detached in [false, true] {
            let f = fixture();
            if detached {
                checkout_commit(&f.repo, &f.base.to_string()).unwrap();
            }
            change_locally(&f);
            let before = state(&f.repo);
            let name = if detached { "HEAD" } else { "refs/heads/main" };
            let held = lock(&f.repo, name);

            reset_to(&f.repo, &f.topic.to_string(), mode).unwrap_err();

            std::fs::remove_file(held).unwrap();
            assert_eq!(state(&f.repo), before, "{mode:?}, detached: {detached}");
            reset_to(&f.repo, &f.topic.to_string(), mode).unwrap();
            assert_eq!(common::head_id(&f.repo), f.topic);
        }
    }
}

/// The branch the lock is checked on may not exist yet: the reset creates it.
#[test]
fn a_reset_on_a_branch_without_commits_creates_it() {
    for mode in [ResetMode::Mixed, ResetMode::Hard] {
        let f = fixture();
        f.repo.set_head("refs/heads/fresh").unwrap();

        reset_to(&f.repo, &f.topic.to_string(), mode).unwrap();

        assert_eq!(state(&f.repo).refs["refs/heads/fresh"], Some(f.topic));
    }
}

/// A branch file that can't be read isn't taken for a missing one, which the reset would write
/// over.
#[test]
fn a_reset_of_an_unreadable_branch_changes_nothing() {
    let f = fixture();
    let branch = f.repo.path().join("refs/heads/main");
    std::fs::write(&branch, "not an id\n").unwrap();
    let index = common::index_paths(f.dir.path());

    reset_to(&f.repo, &f.topic.to_string(), ResetMode::Hard).unwrap_err();

    assert_eq!(std::fs::read_to_string(&branch).unwrap(), "not an id\n");
    assert_eq!(common::index_paths(f.dir.path()), index);
    assert_eq!(common::read(f.dir.path(), "a.txt"), "a\n");
}

/// Undo and Redo put the files and the index back before the refs.
#[test]
fn an_undo_that_cant_move_a_locked_ref_changes_nothing() {
    use git_core::undo::{capture, restore, SnapshotScope};
    for operation in OPERATIONS {
        let f = fixture();
        change_locally(&f);
        let target = capture(&f.repo, SnapshotScope::Full).unwrap();
        (operation.run)(&f).unwrap();
        let expected = capture(&f.repo, SnapshotScope::Full).unwrap();
        let before = state(&f.repo);
        let held = lock(&f.repo, operation.moves);

        restore(&f.repo, &expected, &target, "undo").unwrap_err();

        std::fs::remove_file(held).unwrap();
        assert_eq!(state(&f.repo), before, "{}", operation.name);
        restore(&f.repo, &expected, &target, "undo").unwrap();
        assert_eq!(common::read(f.dir.path(), "a.txt"), "a\n");
    }
}

/// Abort of a cherry-pick sequence rewinds the branch after it checked its start out.
#[test]
fn an_aborted_sequence_that_cant_rewind_the_branch_keeps_its_commits_and_files() {
    use git_core::pick::{abort_sequence, cherry_pick_many};
    for locked in [false, true] {
        let (dir, repo) = init_repo();
        repo.set_head("refs/heads/main").unwrap();
        let tree = |files: &[(&str, &str)], parents: &[Oid], message: &str| {
            let files: Vec<_> = files.iter().map(|(p, c)| (*p, *c, FILE)).collect();
            common::commit_tree(&repo, &files, parents, message)
        };
        let notes = ("notes.txt", "n\n");
        let base = tree(&[("s.txt", "base\n"), notes], &[], "base");
        let one = tree(
            &[("s.txt", "base\n"), notes, ("one.txt", "1\n")],
            &[base],
            "one",
        );
        let two = tree(
            &[("s.txt", "two\n"), notes, ("one.txt", "1\n")],
            &[one],
            "two",
        );
        let ours = tree(&[("s.txt", "ours\n"), notes], &[base], "ours");
        repo.reference("refs/heads/main", ours, true, "test")
            .unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let run = cherry_pick_many(
            &repo,
            &[one.to_string(), two.to_string()],
            git_core::hooks::HookOptions::default(),
        );
        let sequence = run.state.expect("stopped at the conflict");
        write_file(dir.path(), "notes.txt", "my edit\n");
        if locked {
            lock(&repo, "refs/heads/main");
        } else {
            block_reflog(&repo, "refs/heads/main");
        }

        abort_sequence(&repo, &sequence).unwrap_err();

        assert_eq!(
            state(&repo).status,
            [("notes.txt".to_string(), git2::Status::WT_MODIFIED)],
            "locked: {locked}"
        );
        assert_eq!(common::read(dir.path(), "one.txt"), "1\n");
        if locked {
            std::fs::remove_file(repo.path().join("refs/heads/main.lock")).unwrap();
        } else {
            std::fs::remove_dir_all(repo.path().join("logs/refs/heads/main")).unwrap();
        }
        assert!(abort_sequence(&repo, &sequence).unwrap().rewound);
        assert_eq!(common::head_id(&repo), ours);
        assert!(!dir.path().join("one.txt").exists());
        assert_eq!(common::read(dir.path(), "notes.txt"), "my edit\n");
    }
}

/// Removes the loose object of a blob holding `content`, as a partial clone may lack it.
fn lose_blob(repo: &Repository, content: &str) {
    let id = Oid::hash_object(git2::ObjectType::Blob, content.as_bytes())
        .unwrap()
        .to_string();
    let object = repo.path().join("objects").join(&id[..2]).join(&id[2..]);
    // git's objects are read-only, which keeps Windows from deleting them.
    let mut permissions = std::fs::metadata(&object).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&object, permissions).unwrap();
    std::fs::remove_file(object).unwrap();
}

/// The files can't all come back (HEAD's version of one is missing from the object database):
/// the error gives both reasons, and what was staged is staged again.
#[test]
fn files_that_cant_be_put_back_are_said() {
    for operation in OPERATIONS {
        let f = fixture();
        change_locally(&f);
        let before = state(&f.repo);
        block_reflog(&f.repo, operation.moves);
        lose_blob(&f.repo, "a\n");

        let failed = (operation.run)(&f);

        let error = failed.expect_err(operation.name).to_string();
        assert!(error.contains("reflog"), "{}: {error}", operation.name);
        assert!(
            error.contains("Putting the files back failed too: object not found"),
            "{}: {error}",
            operation.name
        );
        let after = state(&f.repo);
        assert_eq!(after.head, before.head);
        assert_eq!(after.refs, before.refs);
        assert_eq!(after.index, before.index);
        for path in [
            "same.txt",
            "other.txt",
            "mine.txt",
            "untracked/u.txt",
            "y.log",
        ] {
            assert_eq!(after.files[path], before.files[path], "{path}");
        }
    }
}

/// `a.txt` is checked out through a filter command that first takes the lock `name`, as another
/// git process may while the checkout runs.
#[cfg(unix)]
fn lock_during_checkout(f: &Fixture, name: &str) -> std::path::PathBuf {
    let mut config = common::user_config(&f.repo);
    let smudge = format!("sh -c 'touch .git/{name}.lock; cat'");
    config.set_str("filter.locking.smudge", &smudge).unwrap();
    config.set_str("filter.locking.clean", "cat").unwrap();
    write_file(f.repo.path(), "info/attributes", "a.txt filter=locking\n");
    f.repo.path().join(format!("{name}.lock"))
}

#[cfg(unix)]
#[test]
fn a_lock_taken_during_the_checkout_leaves_the_local_changes_as_they_were() {
    for operation in OPERATIONS {
        let f = fixture();
        change_locally(&f);
        let held = lock_during_checkout(&f, operation.moves);
        let before = state(&f.repo);

        let failed = (operation.run)(&f);

        let error = failed.expect_err(operation.name);
        assert!(
            git_core::held_lock::is_lock_held(error.as_ref()),
            "{}: {error}",
            operation.name
        );
        std::fs::remove_file(held).unwrap();
        assert_eq!(state(&f.repo), before, "{}", operation.name);
    }
}

/// Stash and switch puts the stash back after a failed switch. When that fails too, the stash
/// stays in the list, and the error says why the switch failed as well.
#[cfg(unix)]
#[test]
fn a_stash_that_cant_come_back_after_a_failed_switch_stays_and_both_errors_are_said() {
    let mut f = fixture();
    write_file(f.dir.path(), "other.txt", "mine\n");
    let held = lock_during_checkout(&f, "index");

    let error = stash_and_switch(&mut f.repo, "topic", true).unwrap_err();

    std::fs::remove_file(held).unwrap();
    assert!(
        matches!(&error, git_core::branch::BranchError::StashKept { error, .. } if git_core::held_lock::is_lock_held(&**error)),
        "{error:?}"
    );
    assert!(git_core::held_lock::is_lock_held(&error));
    let message = error.to_string();
    assert!(message.contains("in the stash list"), "{message}");
    let stashes = git_core::stash::list_stashes(&mut f.repo).unwrap();
    assert_eq!(stashes.len(), 1);
}

#[test]
fn a_stash_comes_back_after_a_switch_on_a_locked_head() {
    let mut f = fixture();
    write_file(f.dir.path(), "a.txt", "mine\n");
    write_file(f.dir.path(), "new/added.txt", "untracked\n");
    let before = state(&f.repo);
    let held = lock(&f.repo, "HEAD");

    stash_and_switch(&mut f.repo, "topic", true).unwrap_err();

    std::fs::remove_file(held).unwrap();
    assert_eq!(state(&f.repo), before);
}

/// A sparse checkout's files outside the cone stay out, marked, through the checkout that is
/// taken back; one there anyway, edited or not, stays.
#[test]
fn a_sparse_checkout_is_as_it_was() {
    if !test_support::require_tool("git") {
        return;
    }
    for operation in OPERATIONS {
        for there_anyway in [false, true] {
            let mut f = fixture();
            common::git_ok(
                f.dir.path(),
                &["sparse-checkout", "set", "--no-cone", "/new/"],
            );
            assert!(!f.dir.path().join("a.txt").exists());
            f.repo = Repository::open(f.dir.path()).unwrap();
            if there_anyway {
                write_file(f.dir.path(), "a.txt", "a\n");
            }
            write_file(f.dir.path(), "untracked.txt", "untracked\n");
            block_reflog(&f.repo, operation.moves);
            let before = state(&f.repo);

            let error = (operation.run)(&f).expect_err(operation.name).to_string();

            assert!(error.contains("reflog"), "{}: {error}", operation.name);
            assert_eq!(
                state(&f.repo),
                before,
                "{}, there: {there_anyway}",
                operation.name
            );
        }
    }
}

/// git leaves the target's files behind there; Browsitory deliberately doesn't.
#[test]
fn git_leaves_the_targets_files_when_head_is_locked() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture();
    lock(&f.repo, "HEAD");

    let switched = test_support::git(f.dir.path(), &["switch", "topic"]);

    assert!(!switched.status.success());
    assert_eq!(state(&f.repo).head, "refs/heads/main");
    assert_eq!(common::read(f.dir.path(), "a.txt"), "a, topic\n");
}
