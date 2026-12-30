//! A switch where a file `p` and a folder `p` want one name (#1551), for every combination of
//! `p`, `p/x` and `p/y` in HEAD, the target, the index and the work tree, compared with the git
//! CLI. Single cases, with every operation, are in `staged_change_checkout.rs`.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use common::{git_ok, init_repo, state, write_file, State};
use git2::{Oid, Repository};
use git_core::branch::{switch_branch, switch_conflicts, BranchError};

const FILE: u32 = 0o100644;
const PATHS: [&str; 3] = ["p", "p/x", "p/y"];

/// Whose version of a path: HEAD's, the target's, a staged one, an edit in the file only.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Version {
    Head,
    Target,
    Staged,
    Edited,
}
use Version::{Edited, Head, Staged, Target};

/// The files at `PATHS`: either `p`, or the others.
type Files = BTreeMap<&'static str, Version>;

fn content(path: &str, version: Version) -> String {
    format!("{path} {version:?}\n")
}

fn blob(path: &str, version: Version) -> Oid {
    Oid::hash_object(git2::ObjectType::Blob, content(path, version).as_bytes()).unwrap()
}

/// Every set of files whose versions are among `versions`.
fn every(versions: &[Version]) -> Vec<Files> {
    let or_none = || std::iter::once(None).chain(versions.iter().copied().map(Some));
    let mut all: Vec<Files> = versions.iter().map(|p| Files::from([("p", *p)])).collect();
    for x in or_none() {
        for y in or_none() {
            let files = [("p/x", x), ("p/y", y)];
            all.push(
                files
                    .into_iter()
                    .filter_map(|(path, version)| Some((path, version?)))
                    .collect(),
            );
        }
    }
    all
}

/// Each version `files` has is one that exists: HEAD's or the target's file is there.
fn makes_sense(files: &Files, head: &Files, target: &Files, index: &Files) -> bool {
    files.iter().all(|(path, version)| match version {
        Head => head.contains_key(path),
        // The same as HEAD's where the target doesn't change it.
        Target => target.get(path) == Some(&Target),
        Staged => index.get(path) == Some(&Staged),
        Edited => true,
    })
}

fn swaps(all: [&Files; 4]) -> bool {
    all.iter().any(|files| files.contains_key("p"))
        && all
            .iter()
            .any(|files| files.keys().any(|path| *path != "p"))
}

struct Case<'a> {
    head: &'a Files,
    target: &'a Files,
    index: &'a Files,
    /// `None` for an empty folder `p`.
    files: Option<&'a Files>,
    /// The content of `.git/info/exclude`.
    ignored: &'a str,
    ignore_case: bool,
}

impl Case<'_> {
    fn on_disk(&self, path: &str) -> Option<Version> {
        self.files.and_then(|files| files.get(path).copied())
    }

    fn set_up(&self, repo: &Repository) {
        let dir = repo.workdir().unwrap();
        repo.set_head("refs/heads/main").unwrap();
        let _ = std::fs::remove_file(dir.join("p"));
        let _ = std::fs::remove_dir_all(dir.join("p"));
        let _ = std::fs::remove_file(repo.path().join("index"));
        write_file(dir, ".git/info/exclude", self.ignored);
        let mut index = git2::Index::open(&repo.path().join("index")).unwrap();
        let mut add = |path: &str, content: &str| {
            let entry = git2::IndexEntry {
                ctime: git2::IndexTime::new(0, 0),
                mtime: git2::IndexTime::new(0, 0),
                dev: 0,
                ino: 0,
                mode: FILE,
                uid: 0,
                gid: 0,
                file_size: 0,
                id: repo.blob(content.as_bytes()).unwrap(),
                flags: 0,
                flags_extended: 0,
                path: path.as_bytes().to_vec(),
            };
            index.add(&entry).unwrap();
        };
        add("keep", "keep\n");
        for (path, version) in self.index {
            add(path, &content(path, *version));
        }
        index.write().unwrap();
        match self.files {
            None => std::fs::create_dir(dir.join("p")).unwrap(),
            Some(files) => {
                for (path, version) in files {
                    write_file(dir, path, &content(path, *version));
                }
            }
        }
    }

    /// What is staged or in a file, and neither in HEAD nor in the target, but not in `after`.
    fn lost(&self, after: &State) -> Vec<String> {
        let mut lost = Vec::new();
        for (path, version) in self.index {
            if *version == Staged && staged(after, path) != Some(blob(path, Staged)) {
                lost.push(format!("staged {path}"));
            }
        }
        for path in PATHS {
            let Some(version @ (Staged | Edited)) = self.on_disk(path) else {
                continue;
            };
            if on_disk(after, path) != Some(blob(path, version)) {
                lost.push(path.to_string());
            }
        }
        lost
    }

    /// A state git gets through without a loss and Browsitory refuses, by decision.
    fn is_refused_only_here(&self) -> bool {
        // An unstaged deletion of a file the target changes (docs/guide/limitations.md).
        let deleted = self.head.iter().any(|(path, version)| {
            self.index.get(path) == Some(version)
                && self.target.get(path) != Some(version)
                && self.on_disk(path).is_none()
                && (*path == "p" || self.target.contains_key(path))
        });
        // A staged file in place of a folder: only with core.ignorecase git knows the file.
        let in_place = self.ignore_case
            && self.index.contains_key("p")
            && self.on_disk("p").is_some()
            && !self.head.contains_key("p");
        // An ignored file in a folder that a file replaces, or that replaces a file.
        deleted || in_place || !self.ignored.is_empty()
    }

    /// What is wrong about how the switch ended.
    fn wrong(
        &self,
        before: &State,
        ours: &Result<(), BranchError>,
        after: &State,
        git: Option<&State>,
        conflicts: &[String],
    ) -> Option<&'static str> {
        let git_keeps_all = git.is_some_and(|git| self.lost(git).is_empty());
        if let Err(error) = ours {
            return if !matches!(error, BranchError::LocalChanges(name) if name == "topic") {
                Some("another error")
            } else if after != before {
                Some("refused, but written")
            } else if git_keeps_all && !self.is_refused_only_here() {
                Some("refused")
            } else if conflicts.is_empty() && self.ignored.is_empty() {
                Some("refused without a reason")
            } else {
                None
            };
        }
        let lost = self.lost(after);
        // git writes over an ignored file with the target's too.
        let as_git = !self.ignored.is_empty() && git.is_some_and(|git| self.lost(git) == lost);
        if !lost.is_empty() && !as_git {
            return Some("lost");
        }
        if staged(after, "p").is_some() && PATHS[1..].iter().any(|p| staged(after, p).is_some()) {
            return Some("a file and a folder in the index");
        }
        for path in PATHS {
            let id = |files: &Files| files.get(path).map(|version| blob(path, *version));
            let (head, target, index) = (id(self.head), id(self.target), id(self.index));
            if head != target && index == head {
                if staged(after, path) != target {
                    return Some("the index hasn't the target's version");
                }
                if on_disk(after, path) != target {
                    return Some("the file isn't the target's");
                }
            } else if index != head && staged(after, path) != index {
                return Some("a staged change isn't carried over");
            }
        }
        match git {
            // git leaves an ignored file with HEAD's content that is no longer tracked.
            Some(git) if !self.ignored.is_empty() => {
                (git_keeps_all && after.index != git.index).then_some("not git's index")
            }
            Some(git) if git_keeps_all && files_only(after) != files_only(git) => {
                Some("not as with git")
            }
            _ => None,
        }
    }
}

fn staged(state: &State, path: &str) -> Option<Oid> {
    let entry = state.index.iter().find(|entry| entry.0 == path)?;
    Some(entry.1)
}

fn on_disk(state: &State, path: &str) -> Option<Oid> {
    let content = state.files.get(path)?.as_ref()?;
    Some(Oid::hash_object(git2::ObjectType::Blob, content).unwrap())
}

/// Without the empty folders, which git doesn't record.
fn files_only(state: &State) -> impl PartialEq + '_ {
    let files: BTreeMap<_, _> = state.files.iter().filter(|(_, c)| c.is_some()).collect();
    (&state.head, &state.index, &state.status, files)
}

/// Runs every case with `head` and `target`; returns those that end wrong, and how many ran.
fn run(head: &Files, target: &Files, ignored: &[&str], ignore_case: bool) -> (Vec<String>, usize) {
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    let mut config = repo.config().unwrap();
    config.set_bool("core.ignorecase", ignore_case).unwrap();
    let commit = |name: &str, files: &Files, parents: &[Oid]| {
        let contents: Vec<_> = files.iter().map(|(p, v)| (*p, content(p, *v))).collect();
        let mut all = vec![("keep", "keep\n", FILE)];
        all.extend(contents.iter().map(|(path, text)| (*path, &text[..], FILE)));
        let id = common::commit_tree(&repo, &all, parents, name);
        let name = format!("refs/heads/{name}");
        repo.reference(&name, id, true, "test").unwrap();
        id
    };
    let base = commit("main", head, &[]);
    commit("topic", target, &[base]);
    write_file(dir.path(), "keep", "keep\n");

    let mut wrong = Vec::new();
    let mut ran = 0;
    let none = Files::new();
    for index in every(&[Head, Target, Staged]) {
        if !makes_sense(&index, head, target, &none) {
            continue;
        }
        let on_disk = every(&[Head, Target, Staged, Edited]);
        for files in std::iter::once(None).chain(on_disk.iter().map(Some)) {
            let listed = files.unwrap_or(&none);
            if !makes_sense(listed, head, target, &index) || !swaps([head, target, &index, listed])
            {
                continue;
            }
            for ignored in ignored {
                let case = Case {
                    head,
                    target,
                    index: &index,
                    files,
                    ignored,
                    ignore_case,
                };
                case.set_up(&repo);
                let before = state(&repo);
                let reopened = Repository::open(dir.path()).unwrap();
                let conflicts = switch_conflicts(&reopened, "topic").unwrap();
                let ours = switch_branch(&reopened, "topic");
                let after = state(&repo);

                case.set_up(&repo);
                let done = test_support::git(dir.path(), &["switch", "topic"])
                    .status
                    .success();
                let git = done.then(|| state(&repo));

                ran += 1;
                if let Some(what) = case.wrong(&before, &ours, &after, git.as_ref(), &conflicts) {
                    wrong.push(format!(
                        "{what}: head {head:?}, target {target:?}, index {index:?}, work tree \
                         {files:?}, ignored {ignored:?}, ignorecase {ignore_case}, git {done}"
                    ));
                }
            }
        }
    }
    (wrong, ran)
}

#[test]
fn no_combination_loses_a_change_or_mixes_a_file_and_a_folder() {
    if !test_support::require_tool("git") {
        return;
    }
    // One setting where names always fold case, the rarer HEAD left out: git starts slowly there.
    let (ignore_case, two_files): (&[bool], bool) = match cfg!(target_os = "linux") {
        true => (&[false, true], true),
        false => (&[true], false),
    };
    let mut heads = vec![
        Files::new(),
        Files::from([("p", Head)]),
        Files::from([("p/x", Head)]),
    ];
    if two_files {
        heads.push(Files::from([("p/x", Head), ("p/y", Head)]));
    }
    let mut jobs = Vec::new();
    for ignore_case in ignore_case {
        for head in &heads {
            for target in every(&[Head, Target]) {
                let unchanged = |(path, version): (&&str, &Version)| {
                    *version != Head || head.contains_key(path)
                };
                if &target != head && target.iter().all(unchanged) {
                    jobs.push((head, target, *ignore_case));
                }
            }
        }
    }
    let next = AtomicUsize::new(0);
    let results = Mutex::new((Vec::new(), 0));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some((head, target, ignore_case)) =
                    jobs.get(next.fetch_add(1, Ordering::SeqCst))
                {
                    let ignored: &[&str] = match cfg!(target_os = "linux") {
                        true => &["", "p/y\n", "p\n"],
                        false => &[""],
                    };
                    let (wrong, ran) = run(head, target, ignored, *ignore_case);
                    let mut results = results.lock().unwrap();
                    results.0.extend(wrong);
                    results.1 += ran;
                }
            });
        }
    });
    let (mut wrong, ran) = results.into_inner().unwrap();
    wrong.sort();
    let expected = if cfg!(target_os = "linux") { 1700 } else { 180 };
    assert!(ran > expected, "only {ran} cases");
    assert!(
        wrong.is_empty(),
        "{} of {ran} end wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

type Make = fn(&Path);

/// A name `p` that changes its kind: HEAD's and the target's, and the local change.
struct Kinds {
    name: &'static str,
    base: Make,
    target: Make,
    local: Make,
    ends: Ends,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ends {
    AsWithGit,
    Refused,
    /// Only the target's files are there; git leaves the submodule's too, untracked.
    Replaced,
}
use Ends::{AsWithGit, Refused, Replaced};

fn file(dir: &Path) {
    write_file(dir, "p", "a file\n");
}

fn folder(dir: &Path) {
    write_file(dir, "p/x", "x\n");
}

fn deep_folder(dir: &Path) {
    write_file(dir, "p/x", "x\n");
    write_file(dir, "p/deep/er/z", "z\n");
}

/// A repository in `p`, whose own repository is a folder there.
fn repository(dir: &Path) {
    let nested = dir.join("p");
    std::fs::create_dir_all(&nested).unwrap();
    git_ok(&nested, &["init", "-q"]);
    write_file(&nested, "inner", "inner\n");
    git_ok(&nested, &["add", "."]);
    // Dated, so it is the same commit each time.
    let commit = test_support::git_command(&nested)
        .env("GIT_AUTHOR_DATE", "1112911993 +0000")
        .env("GIT_COMMITTER_DATE", "1112911993 +0000")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["commit", "-q", "-m", "inner"])
        .output()
        .unwrap();
    assert!(commit.status.success(), "{commit:?}");
}

/// The same with its repository elsewhere, as `git submodule add` leaves it.
fn submodule(dir: &Path) {
    repository(dir);
    let elsewhere = dir.join(".git/modules/p");
    if elsewhere.exists() {
        std::fs::remove_dir_all(dir.join("p/.git")).unwrap();
    } else {
        std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        std::fs::rename(dir.join("p/.git"), &elsewhere).unwrap();
    }
    write_file(dir, "p/.git", "gitdir: ../.git/modules/p\n");
}

fn nothing(_: &Path) {}

/// `p` deleted, not staged.
fn gone(dir: &Path) {
    if dir.join("p").is_dir() {
        std::fs::remove_dir_all(dir.join("p")).unwrap();
    } else {
        std::fs::remove_file(dir.join("p")).unwrap();
    }
}

fn staged_gone(dir: &Path) {
    gone(dir);
    git_ok(dir, &["rm", "-q", "-r", "--cached", "p"]);
}

fn empty_folders(dir: &Path) {
    std::fs::create_dir_all(dir.join("p/empty/deep")).unwrap();
}

/// The untracked files of a folder in place of what HEAD has at `p`.
fn untracked_instead(dir: &Path) {
    gone(dir);
    write_file(dir, "p/mine", "mine\n");
}

const KINDS: [Kinds; 21] = [
    Kinds {
        name: "a submodule the target doesn't have",
        base: submodule,
        target: nothing,
        local: |dir| {
            gone(dir);
            submodule(dir);
        },
        ends: AsWithGit,
    },
    Kinds {
        name: "a file for a deeper folder losing a file",
        base: |dir| {
            deep_folder(dir);
            // After `z`, at which libgit2 has passed the file by then.
            write_file(dir, "p/deep/er/zz", "gone\n");
        },
        target: deep_folder,
        local: |dir| {
            std::fs::remove_dir_all(dir.join("p/deep/er")).unwrap();
            write_file(dir, "p/deep/er", "mine\n");
        },
        ends: Refused,
    },
    Kinds {
        name: "a file no longer tracked, now ignored",
        base: file,
        target: folder,
        local: |dir| {
            git_ok(dir, &["rm", "-q", "--cached", "p"]);
            write_file(dir, ".git/info/exclude", "p\n");
        },
        ends: AsWithGit,
    },
    Kinds {
        name: "empty folders in the folder",
        base: folder,
        target: file,
        local: empty_folders,
        ends: AsWithGit,
    },
    Kinds {
        name: "only empty folders left",
        base: folder,
        target: file,
        local: |dir| {
            gone(dir);
            empty_folders(dir)
        },
        ends: AsWithGit,
    },
    Kinds {
        name: "empty folders for a new file",
        base: nothing,
        target: file,
        local: empty_folders,
        ends: AsWithGit,
    },
    Kinds {
        name: "a deep folder",
        base: deep_folder,
        target: file,
        local: nothing,
        ends: AsWithGit,
    },
    Kinds {
        name: "a part of a deep folder deleted",
        base: deep_folder,
        target: file,
        local: |dir| std::fs::remove_dir_all(dir.join("p/deep")).unwrap(),
        ends: AsWithGit,
    },
    Kinds {
        name: "a repository in the folder",
        base: folder,
        target: file,
        local: |dir| {
            write_file(dir, "p/repo/f", "f\n");
            git_ok(&dir.join("p/repo"), &["init", "-q"]);
        },
        ends: Refused,
    },
    Kinds {
        name: "submodule to folder, clean",
        base: submodule,
        target: folder,
        local: |dir| {
            gone(dir);
            submodule(dir);
        },
        ends: Replaced,
    },
    Kinds {
        name: "submodule to folder, not checked out",
        base: submodule,
        target: folder,
        local: nothing,
        ends: AsWithGit,
    },
    Kinds {
        name: "submodule to folder, its folder deleted",
        base: submodule,
        target: folder,
        local: gone,
        ends: AsWithGit,
    },
    Kinds {
        name: "submodule to folder, deletion staged",
        base: submodule,
        target: folder,
        local: staged_gone,
        ends: AsWithGit,
    },
    Kinds {
        name: "submodule to folder, other files there",
        base: submodule,
        target: folder,
        local: untracked_instead,
        ends: Refused,
    },
    Kinds {
        name: "submodule to folder, its repository in it",
        base: repository,
        target: folder,
        local: |dir| {
            gone(dir);
            repository(dir)
        },
        ends: Refused,
    },
    Kinds {
        name: "submodule to folder, an ignored file in it",
        base: submodule,
        target: folder,
        local: |dir| {
            gone(dir);
            submodule(dir);
            write_file(dir, ".git/modules/p/info/exclude", "*.log\n");
            write_file(dir, "p/mine.log", "mine\n");
        },
        ends: Refused,
    },
    Kinds {
        name: "submodule to file, its folder deleted",
        base: submodule,
        target: file,
        local: gone,
        ends: AsWithGit,
    },
    Kinds {
        name: "file to submodule, deleted",
        base: file,
        target: submodule,
        local: gone,
        ends: AsWithGit,
    },
    Kinds {
        name: "file to submodule, a folder there",
        base: file,
        target: submodule,
        local: untracked_instead,
        ends: Refused,
    },
    Kinds {
        name: "folder to submodule, deleted",
        base: folder,
        target: submodule,
        local: gone,
        ends: AsWithGit,
    },
    Kinds {
        name: "folder to submodule, a file in it",
        base: folder,
        target: submodule,
        local: |dir| write_file(dir, "p/mine", "mine\n"),
        ends: Refused,
    },
];

/// `main` with `base`'s `p`, checked out, and `topic` with `target`'s.
fn branches(base: Make, target: Make) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = init_repo();
    let path = dir.path();
    write_file(path, "keep", "keep\n");
    for (branch, make) in [("main", base), ("topic", target)] {
        git_ok(
            path,
            &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
        );
        write_file(path, "changed", branch);
        make(path);
        git_ok(path, &["add", "-A"]);
        git_ok(path, &["commit", "-q", "-m", branch]);
        git_ok(path, &["rm", "-q", "-r", "--cached", "."]);
        if path.join("p").symlink_metadata().is_ok() {
            gone(path);
        }
    }
    git_ok(path, &["checkout", "-q", "-f", "main"]);
    (dir, repo)
}

/// Compares a switch from `base` to `target` with git's, for the local change `local`; the error
/// says how it differs.
fn ends(base: Make, target: Make, local: Make, expected: Ends) -> Result<(), String> {
    let (dir, repo) = branches(base, target);
    local(dir.path());
    let before = state(&repo);
    let reopened = Repository::open(dir.path()).unwrap();
    let conflicts = switch_conflicts(&reopened, "topic").unwrap();
    let ours = switch_branch(&reopened, "topic");
    let after = state(&repo);
    let right = match expected {
        Refused => {
            let mine = dir.path().join("p/mine").exists();
            matches!(ours, Err(BranchError::LocalChanges(_)))
                && after == before
                && !conflicts.is_empty()
                && (!mine || conflicts.iter().any(|path| path == "p/mine"))
        }
        AsWithGit | Replaced => {
            let (dir, repo) = branches(base, target);
            local(dir.path());
            git_ok(dir.path(), &["switch", "topic"]);
            let theirs = state(&repo);
            ours.is_ok()
                && after.index == theirs.index
                && match expected {
                    Replaced => after.status.is_empty(),
                    _ => files_only(&after) == files_only(&theirs),
                }
        }
    };
    match right {
        true => Ok(()),
        false => Err(format!("{ours:?}, {:?}, {:?}", after.files, after.status)),
    }
}

#[test]
fn a_name_that_changes_its_kind_ends_as_with_git_or_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut wrong = Vec::new();
    for kinds in KINDS {
        if let Err(how) = ends(kinds.base, kinds.target, kinds.local, kinds.ends) {
            wrong.push(format!("{}: {how}", kinds.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[cfg(unix)]
fn link(dir: &Path) {
    std::os::unix::fs::symlink("keep", dir.join("p")).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_that_becomes_a_folder_or_a_file_ends_as_with_git_or_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let cases: [(&str, Make, Make, Make, Ends); 7] = [
        ("link to folder", link, folder, nothing, AsWithGit),
        ("link to folder, deleted", link, folder, gone, AsWithGit),
        ("folder to link, deleted", folder, link, gone, AsWithGit),
        (
            "folder to link, a file in it",
            folder,
            link,
            |dir| {
                write_file(dir, "p/mine", "mine\n");
            },
            Refused,
        ),
        // As for any unstaged deletion of a file the target changes; git restores it.
        ("link to file, deleted", link, file, gone, Refused),
        ("file to link, deleted", file, link, gone, Refused),
        (
            "link to file, a folder there",
            link,
            file,
            untracked_instead,
            Refused,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, base, target, local, expected) in cases {
        if let Err(how) = ends(base, target, local, expected) {
            wrong.push(format!("{name}: {how}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Outside a sparse checkout the files are missing without being deleted.
#[test]
fn a_swap_outside_a_sparse_checkout_ends_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    fn leave_out(dir: &Path) {
        git_ok(dir, &["sparse-checkout", "set", "--no-cone", "/keep"]);
        assert!(!dir.join("p").exists());
    }
    let swaps: &[(Make, Make)] = &[
        (file, folder),
        (folder, file),
        (deep_folder, file),
        #[cfg(unix)]
        (link, file),
        #[cfg(unix)]
        (link, folder),
    ];
    for (base, target) in swaps {
        assert_eq!(ends(*base, *target, leave_out, AsWithGit), Ok(()));
    }
}
