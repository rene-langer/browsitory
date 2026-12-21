//! Filter drivers from the user's own git config run (#1470): a path whose `filter` attribute
//! names a driver whose `clean`, `smudge` or `process` command comes from the user's or the
//! system's config goes through that command on its way into and out of the repository, as
//! git runs it. A driver the repository's own config sets stays refused (#1063): that config
//! arrives with the folder and must not choose a program to run.
//!
//! Every test of this binary shares one user config (libgit2's global search path, set once),
//! which configures these drivers:
//!
//! - `rot`: `clean` and `smudge` are `tr` running ROT13, so the stored blob is the work-tree
//!   file rotated and a checkout rotates it back.
//! - `rotp`: the same through git's long-running `process` protocol (a Perl script that notes
//!   each start in `.git/rotp-starts` and answers `status=error` for a path holding `error`).
//! - `flaky`: commands that fail; not `required`, so git passes the content through.
//! - `strict`: commands that fail, `required`.
//! - `lfs`: Git LFS's `git-lfs filter-process`, `required`, as `git lfs install` writes it.
//!   Browsitory runs it to clean; it checks a pointer's object out of the repository's LFS
//!   store itself, and leaves the pointer of an object that isn't there.
//!
//! The twins run the git CLI with the same user config.
mod common;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use common::{commit_all, init_repo, write_file};
use git2::{Oid, Repository};
use git_core::merge::{MergeOptions, MergeOutcome};
use git_core::rebase::{RebaseAction, RebasePlanEntry};
use git_core::reset::ResetMode;
use git_core::stash::StashOptions;
use tempfile::TempDir;

/// git's long-running filter protocol, version 2, as a ROT13 filter.
const ROTP_SCRIPT: &str = r#"
use strict;
use warnings;
binmode STDIN;
binmode STDOUT;
$| = 1;
open(my $log, '>>', '.git/rotp-starts') or die "log: $!";
print $log "start\n";
close($log);

sub packet {
    my $read = read(STDIN, my $len, 4);
    return undef if !defined($read) || $read == 0;
    die "short length" if $read != 4;
    return "" if $len eq "0000";
    my $size = hex($len) - 4;
    my $buf = "";
    while (length($buf) < $size) {
        my $got = read(STDIN, $buf, $size - length($buf), length($buf));
        die "short packet" if !$got;
    }
    return $buf;
}
sub send_packet { my ($data) = @_; printf STDOUT "%04x", length($data) + 4; print STDOUT $data; }
sub flush { print STDOUT "0000"; }

packet() eq "git-filter-client\n" or die "welcome";
packet() eq "version=2\n" or die "version";
while (packet() ne "") {}
send_packet("git-filter-server\n");
send_packet("version=2\n");
flush();
while (packet() ne "") {}
send_packet("capability=clean\n");
send_packet("capability=smudge\n");
flush();
while (defined(my $line = packet())) {
    $line =~ /^command=(clean|smudge)\n$/ or die "command: $line";
    my $path = "";
    while ((my $meta = packet()) ne "") {
        $path = $1 if $meta =~ /^pathname=(.*)\n$/;
    }
    my $content = "";
    while ((my $chunk = packet()) ne "") {
        $content .= $chunk;
    }
    if ($path =~ /error/) {
        send_packet("status=error\n");
        flush();
        next;
    }
    (my $out = $content) =~ tr/A-Za-z/N-ZA-Mn-za-m/;
    send_packet("status=success\n");
    flush();
    for (my $at = 0; $at < length($out); $at += 65516) {
        send_packet(substr($out, $at, 65516));
    }
    flush();
    flush();
}
"#;

/// The user's git config file every test shares (see the module docs).
fn user_config_file() -> &'static Path {
    static FILE: OnceLock<PathBuf> = OnceLock::new();
    FILE.get_or_init(|| {
        let dir = TempDir::new().unwrap().keep();
        let script = dir.join("rotp.pl");
        std::fs::write(&script, ROTP_SCRIPT).unwrap();
        let script = script.to_string_lossy().replace('\\', "/");
        let rot = "tr A-Za-z N-ZA-Mn-za-m";
        let text = format!(
            "[filter \"rot\"]\n\tclean = {rot}\n\tsmudge = {rot}\n\
             [filter \"rotp\"]\n\tprocess = perl '{script}'\n\
             [filter \"flaky\"]\n\tclean = false\n\tsmudge = false\n\
             [filter \"strict\"]\n\tclean = false\n\tsmudge = false\n\trequired = true\n\
             [filter \"lfs\"]\n\tprocess = git-lfs filter-process\n\trequired = true\n"
        );
        let file = dir.join(".gitconfig");
        std::fs::write(&file, text).unwrap();
        // SAFETY: runs once, under the `OnceLock`, before any test of this binary uses libgit2's
        // config (each test calls `fixture` or `user_config_file` first).
        unsafe {
            git2::opts::set_search_path(git2::ConfigLevel::Global, &dir).unwrap();
        }
        file
    })
}

/// A repository whose `.gitattributes` sends `*.rot` through `rot`, `*.rotp` through `rotp`,
/// `*.flaky` through `flaky`, `*.strict` through `strict` and `*.bin` through `lfs`, committed
/// with `plain.txt`.
fn fixture() -> (TempDir, Repository) {
    user_config_file();
    let (dir, repo) = init_repo();
    write_file(
        dir.path(),
        ".gitattributes",
        "*.rot filter=rot\n*.rotp filter=rotp\n*.flaky filter=flaky\n*.strict filter=strict\n\
         *.bin filter=lfs -text\n",
    );
    write_file(dir.path(), "plain.txt", "plain\n");
    commit_all(&repo, "base");
    (dir, repo)
}

/// `git <args>` in `dir` with the shared user config; must succeed. Its stdout.
fn twin_git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = test_support::git_command(dir)
        .env("GIT_CONFIG_GLOBAL", user_config_file())
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    output.stdout
}

/// A copy of `dir`'s work tree and git folder, for the twin.
fn twin(dir: &Path) -> TempDir {
    let copy = TempDir::new().unwrap();
    copy_tree(dir, copy.path());
    copy
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn head_commit(repo: &Repository) -> Oid {
    repo.head().unwrap().peel_to_commit().unwrap().id()
}

/// The content of the stage-0 index entry of `path`.
fn staged(repo: &Repository, path: &str) -> Vec<u8> {
    let index = repo.index().unwrap();
    let entry = index.get_path(Path::new(path), 0).expect("staged");
    repo.find_blob(entry.id).unwrap().content().to_vec()
}

/// `git rev-parse :<path>` in `dir`: the id git staged.
fn twin_staged_id(dir: &Path, path: &str) -> String {
    String::from_utf8(twin_git(dir, &["rev-parse", &format!(":{path}")]))
        .unwrap()
        .trim()
        .to_string()
}

fn staged_id(repo: &Repository, path: &str) -> String {
    let index = repo.index().unwrap();
    index
        .get_path(Path::new(path), 0)
        .expect("staged")
        .id
        .to_string()
}

fn read(dir: &Path, path: &str) -> Vec<u8> {
    std::fs::read(dir.join(path)).unwrap()
}

/// Commits `files` (top-level paths, stored content as given) onto `parent`'s tree on
/// `branch`, without touching the work tree or the index.
fn commit_on(repo: &Repository, branch: &str, parent: Oid, files: &[(&str, &[u8])]) -> Oid {
    let parent = repo.find_commit(parent).unwrap();
    let mut builder = repo.treebuilder(Some(&parent.tree().unwrap())).unwrap();
    for (path, content) in files {
        let blob = repo.blob(content).unwrap();
        builder.insert(path, blob, 0o100644).unwrap();
    }
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(
        Some(&format!("refs/heads/{branch}")),
        &signature,
        &signature,
        &format!("change on {branch}"),
        &tree,
        &[&parent],
    )
    .unwrap()
}

// --- Clean direction: the work tree into the repository ---

#[test]
fn staging_a_file_stores_what_the_clean_command_writes_as_git_does() {
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.rot", "Hello\n");
    let twin_dir = twin(dir.path());

    git_core::stage::stage_file(&repo, "a.rot").unwrap();
    twin_git(twin_dir.path(), &["add", "a.rot"]);

    assert_eq!(staged(&repo, "a.rot"), b"Uryyb\n");
    assert_eq!(
        staged_id(&repo, "a.rot"),
        twin_staged_id(twin_dir.path(), "a.rot")
    );
    assert_eq!(
        read(dir.path(), "a.rot"),
        b"Hello\n",
        "the work tree is left"
    );
}

#[test]
fn staging_several_paths_and_an_untracked_folder_cleans_each_file() {
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.rot", "one\n");
    write_file(dir.path(), "plain.txt", "plain two\n");
    write_file(dir.path(), "new/b.rot", "two\n");

    git_core::stage::stage_paths(&repo, &["a.rot".into(), "plain.txt".into()]).unwrap();
    git_core::stage::stage_file(&repo, "new/").unwrap();

    assert_eq!(staged(&repo, "a.rot"), b"bar\n");
    assert_eq!(staged(&repo, "plain.txt"), b"plain two\n");
    assert_eq!(staged(&repo, "new/b.rot"), b"gjb\n");
}

#[test]
fn the_status_compares_through_the_clean_command_as_git_does() {
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.rot", "Hello\n");
    git_core::stage::stage_file(&repo, "a.rot").unwrap();
    commit_all(&repo, "add a.rot");
    // Rewritten with the same content: stat-dirty, unchanged after the clean command.
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_file(dir.path(), "a.rot", "Hello\n");
    write_file(dir.path(), "b.rot", "new\n");

    let status = git_core::status::status_refreshing_index(&repo).unwrap();

    let listed: Vec<(&str, Option<&str>)> = status
        .iter()
        .map(|entry| (entry.path.as_str(), entry.external_filter.as_deref()))
        .collect();
    assert_eq!(listed, vec![("b.rot", None)]);
    let head = git_core::repo::head_info(&repo).unwrap();
    assert!(head.external_filters.is_empty(), "{head:?}");
}

#[test]
fn a_failing_driver_that_is_not_required_stores_the_file_as_it_is_as_git_does() {
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.flaky", "Hello\n");
    let twin_dir = twin(dir.path());

    git_core::stage::stage_file(&repo, "a.flaky").unwrap();
    twin_git(twin_dir.path(), &["add", "a.flaky"]);

    assert_eq!(staged(&repo, "a.flaky"), b"Hello\n");
    assert_eq!(
        staged_id(&repo, "a.flaky"),
        twin_staged_id(twin_dir.path(), "a.flaky")
    );
}

#[test]
fn a_failing_required_driver_fails_staging_and_stages_nothing() {
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.strict", "Hello\n");

    let error = git_core::stage::stage_file(&repo, "a.strict").unwrap_err();

    let message = error.to_string();
    assert!(
        message.contains("a.strict") && message.contains("strict"),
        "{message}"
    );
    assert!(repo
        .index()
        .unwrap()
        .get_path(Path::new("a.strict"), 0)
        .is_none());
}

#[test]
fn staging_a_part_of_a_filtered_file_is_still_refused() {
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.rot", "one\n");
    git_core::stage::stage_file(&repo, "a.rot").unwrap();
    commit_all(&repo, "add a.rot");
    write_file(dir.path(), "a.rot", "one\ntwo\n");
    let options = git_core::diff::DiffOptions {
        ignore_whitespace: false,
        context_lines: 3,
        algorithm: git_core::diff::DiffAlgorithm::Default,
        max_file_bytes: None,
    };
    let hunks = git_core::diff::working_diff(&repo, "a.rot", false, &options).unwrap();

    let result = git_core::stage::stage_hunk(
        &repo,
        "a.rot",
        hunks[0].old_start,
        hunks[0].new_start,
        common::hunk_ctx(3),
    );

    let message = result.unwrap_err().to_string();
    assert!(
        message.contains("'a.rot'") && message.contains("'rot'"),
        "{message}"
    );
}

// --- Smudge direction: the repository into the work tree ---

/// `a.rot` committed on `main` as "one" (stored "bar"); `other` stores "gjb" ("two").
fn with_other_branch() -> (TempDir, Repository, Oid) {
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.rot", "one\n");
    git_core::stage::stage_file(&repo, "a.rot").unwrap();
    commit_all(&repo, "add a.rot");
    let other = commit_on(&repo, "other", head_commit(&repo), &[("a.rot", b"gjb\n")]);
    (dir, repo, other)
}

#[test]
fn switching_branches_writes_what_the_smudge_command_writes_as_git_does() {
    let (dir, repo, _) = with_other_branch();
    let twin_dir = twin(dir.path());

    git_core::branch::switch_branch(&repo, "other").unwrap();
    twin_git(twin_dir.path(), &["switch", "other"]);

    assert_eq!(read(dir.path(), "a.rot"), b"two\n");
    assert_eq!(read(dir.path(), "a.rot"), read(twin_dir.path(), "a.rot"));
    let status = git_core::status::status_refreshing_index(&repo).unwrap();
    assert!(status.is_empty(), "{status:?}");
}

#[test]
fn checking_out_a_commit_smudges_the_file() {
    let (dir, repo, other) = with_other_branch();

    git_core::branch::checkout_commit(&repo, &other.to_string()).unwrap();

    assert_eq!(read(dir.path(), "a.rot"), b"two\n");
}

#[test]
fn a_hard_reset_smudges_the_file() {
    let (dir, repo, other) = with_other_branch();

    git_core::reset::reset_to(&repo, &other.to_string(), ResetMode::Hard).unwrap();

    assert_eq!(read(dir.path(), "a.rot"), b"two\n");
}

#[test]
fn discarding_a_change_smudges_the_stored_file() {
    let (dir, repo, _) = with_other_branch();
    write_file(dir.path(), "a.rot", "changed\n");

    git_core::stage::discard_file(&repo, "a.rot").unwrap();

    assert_eq!(read(dir.path(), "a.rot"), b"one\n");
}

#[test]
fn a_fast_forward_merge_smudges_the_file() {
    let (dir, repo, _) = with_other_branch();

    git_core::merge::start_merge(&repo, "other", MergeOptions::default()).unwrap();

    assert_eq!(read(dir.path(), "a.rot"), b"two\n");
}

#[test]
fn a_merge_smudges_the_file_it_brings_in() {
    let (dir, repo, _) = with_other_branch();
    write_file(dir.path(), "plain.txt", "plain two\n");
    commit_all(&repo, "main side");

    let outcome = git_core::merge::start_merge(&repo, "other", MergeOptions::default()).unwrap();

    assert!(
        !matches!(outcome, MergeOutcome::Conflicted { .. }),
        "{outcome:?}"
    );
    assert_eq!(read(dir.path(), "a.rot"), b"two\n");
    assert_eq!(read(dir.path(), "plain.txt"), b"plain two\n");
}

#[test]
fn a_cherry_pick_smudges_the_file() {
    let (dir, repo, other) = with_other_branch();

    git_core::pick::cherry_pick(
        &repo,
        &other.to_string(),
        None,
        git_core::hooks::HookOptions::default(),
    )
    .unwrap();

    assert_eq!(read(dir.path(), "a.rot"), b"two\n");
    let head_tree = repo.head().unwrap().peel_to_tree().unwrap();
    let stored = head_tree.get_path(Path::new("a.rot")).unwrap().id();
    assert_eq!(repo.find_blob(stored).unwrap().content(), b"gjb\n");
}

#[test]
fn a_revert_smudges_the_file() {
    let (dir, repo, _) = with_other_branch();
    write_file(dir.path(), "a.rot", "three\n");
    git_core::stage::stage_file(&repo, "a.rot").unwrap();
    commit_all(&repo, "change a.rot");
    let changed = head_commit(&repo);

    git_core::pick::revert(
        &repo,
        &changed.to_string(),
        None,
        git_core::hooks::HookOptions::default(),
    )
    .unwrap();

    assert_eq!(read(dir.path(), "a.rot"), b"one\n");
}

#[test]
fn a_rebase_smudges_the_file() {
    let (dir, repo, _) = with_other_branch();
    let base = head_commit(&repo);
    let onto = commit_on(&repo, "onto", base, &[("plain.txt", b"plain two\n")]);
    write_file(dir.path(), "a.rot", "three\n");
    git_core::stage::stage_file(&repo, "a.rot").unwrap();
    commit_all(&repo, "change a.rot");
    let changed = head_commit(&repo);
    let plan = vec![RebasePlanEntry {
        commit_id: changed.to_string(),
        action: RebaseAction::Pick,
        combined_message: None,
    }];

    git_core::rebase::start_rebase(&repo, &onto.to_string(), plan).unwrap();

    assert_eq!(read(dir.path(), "a.rot"), b"three\n");
    assert_eq!(read(dir.path(), "plain.txt"), b"plain two\n");
}

#[test]
fn a_stash_and_its_pop_go_through_the_filter_both_ways() {
    let (dir, mut repo, _) = with_other_branch();
    write_file(dir.path(), "a.rot", "stashed\n");

    git_core::stash::save_stash(&mut repo, &StashOptions::default()).unwrap();

    assert_eq!(
        read(dir.path(), "a.rot"),
        b"one\n",
        "reset to HEAD, smudged"
    );
    let stored = {
        let stash = repo
            .revparse_single("stash@{0}")
            .unwrap()
            .peel_to_tree()
            .unwrap();
        let id = stash.get_path(Path::new("a.rot")).unwrap().id();
        repo.find_blob(id).unwrap().content().to_vec()
    };
    assert_eq!(stored, b"fgnfurq\n");

    git_core::stash::pop_stash(&mut repo, 0, None, false).unwrap();

    assert_eq!(read(dir.path(), "a.rot"), b"stashed\n");
}

// --- The long-running process protocol ---

#[test]
fn a_process_driver_cleans_and_smudges_as_git_runs_it() {
    if !test_support::require_tool("perl") {
        return;
    }
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.rotp", "Hello\n");
    write_file(dir.path(), "b.rotp", "World\n");
    let twin_dir = twin(dir.path());

    git_core::stage::stage_paths(&repo, &["a.rotp".into(), "b.rotp".into()]).unwrap();
    twin_git(twin_dir.path(), &["add", "a.rotp", "b.rotp"]);

    assert_eq!(staged(&repo, "a.rotp"), b"Uryyb\n");
    for path in ["a.rotp", "b.rotp"] {
        assert_eq!(
            staged_id(&repo, path),
            twin_staged_id(twin_dir.path(), path)
        );
    }
    let starts = std::fs::read_to_string(repo.path().join("rotp-starts")).unwrap();
    assert_eq!(starts, "start\n", "one process for both files");

    commit_all(&repo, "add the files");
    std::fs::remove_file(dir.path().join("a.rotp")).unwrap();
    git_core::stage::discard_file(&repo, "a.rotp").unwrap();
    assert_eq!(read(dir.path(), "a.rotp"), b"Hello\n");
}

#[test]
fn a_process_driver_that_answers_error_passes_the_file_through_as_git_does() {
    if !test_support::require_tool("perl") {
        return;
    }
    let (dir, repo) = fixture();
    write_file(dir.path(), "error.rotp", "Hello\n");
    let twin_dir = twin(dir.path());

    git_core::stage::stage_file(&repo, "error.rotp").unwrap();
    twin_git(twin_dir.path(), &["add", "error.rotp"]);

    assert_eq!(staged(&repo, "error.rotp"), b"Hello\n");
    assert_eq!(
        staged_id(&repo, "error.rotp"),
        twin_staged_id(twin_dir.path(), "error.rotp")
    );
}

// --- Which drivers run ---

#[test]
fn a_driver_from_the_repository_config_is_still_refused() {
    let (dir, repo) = fixture();
    write_file(dir.path(), ".gitattributes", "*.own filter=own\n");
    write_file(dir.path(), "a.own", "Hello\n");
    let mut config = repo.config().unwrap();
    config.set_str("filter.own.clean", "cat").unwrap();
    config.set_str("filter.own.smudge", "cat").unwrap();

    let message = git_core::stage::stage_file(&repo, "a.own")
        .unwrap_err()
        .to_string();

    assert!(
        message.contains("'a.own'") && message.contains("'own'"),
        "{message}"
    );
    assert!(repo
        .index()
        .unwrap()
        .get_path(Path::new("a.own"), 0)
        .is_none());
}

#[test]
fn a_command_the_repository_config_sets_for_a_user_driver_is_refused() {
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.rot", "Hello\n");
    repo.config()
        .unwrap()
        .set_str("filter.rot.clean", "cat")
        .unwrap();

    let message = git_core::stage::stage_file(&repo, "a.rot")
        .unwrap_err()
        .to_string();

    assert!(
        message.contains("'a.rot'") && message.contains("'rot'"),
        "{message}"
    );
    let status = git_core::status::status_refreshing_index(&repo).unwrap();
    let marked: Vec<Option<&str>> = status
        .iter()
        .map(|entry| entry.external_filter.as_deref())
        .collect();
    assert_eq!(marked, vec![Some("rot")]);
}

// --- Git LFS ---

/// The pointer git-lfs stores for `content`.
fn lfs_pointer(content: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let oid: String = Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
        content.len()
    )
    .into_bytes()
}

#[test]
fn git_lfs_stores_a_pointer_and_checks_out_a_local_object() {
    if !test_support::require_tool("git-lfs") {
        return;
    }
    let (dir, repo) = fixture();
    write_file(dir.path(), "a.bin", "large content\n");
    let twin_dir = twin(dir.path());

    git_core::stage::stage_file(&repo, "a.bin").unwrap();
    twin_git(twin_dir.path(), &["add", "a.bin"]);

    assert_eq!(staged(&repo, "a.bin"), lfs_pointer(b"large content\n"));
    assert_eq!(
        staged_id(&repo, "a.bin"),
        twin_staged_id(twin_dir.path(), "a.bin")
    );
    commit_all(&repo, "add a.bin");
    let base = head_commit(&repo);
    write_file(dir.path(), "a.bin", "changed content\n");
    git_core::stage::stage_file(&repo, "a.bin").unwrap();
    commit_all(&repo, "change a.bin");

    git_core::reset::reset_to(&repo, &base.to_string(), ResetMode::Hard).unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    let status = git_core::status::status_refreshing_index(&repo).unwrap();
    assert!(status.is_empty(), "{status:?}");
}

#[test]
fn git_lfs_leaves_the_pointer_of_an_object_it_has_not_downloaded() {
    if !test_support::require_tool("git-lfs") {
        return;
    }
    let (dir, repo) = fixture();
    let pointer = lfs_pointer(b"never downloaded\n");
    commit_on(&repo, "other", head_commit(&repo), &[("a.bin", &pointer)]);
    let twin_dir = twin(dir.path());

    git_core::branch::switch_branch(&repo, "other").unwrap();
    let twin_switch = test_support::git_command(twin_dir.path())
        .env("GIT_CONFIG_GLOBAL", user_config_file())
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .args(["switch", "other"])
        .output()
        .unwrap();
    assert!(twin_switch.status.success(), "{twin_switch:?}");

    assert_eq!(read(dir.path(), "a.bin"), pointer);
    assert_eq!(read(dir.path(), "a.bin"), read(twin_dir.path(), "a.bin"));
    let status = git_core::status::status_refreshing_index(&repo).unwrap();
    assert!(status.is_empty(), "{status:?}");
}

/// Puts `content` into the repository's LFS store as the object `oid`.
fn store_lfs_object(repo: &Repository, oid: &str, content: &[u8]) {
    let folder = repo
        .path()
        .join("lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4]);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(oid), content).unwrap();
}

/// The id on a pointer's `oid` line.
fn pointer_oid(pointer: &[u8]) -> String {
    let text = String::from_utf8(pointer.to_vec()).unwrap();
    let start = text.find("sha256:").unwrap() + "sha256:".len();
    text[start..start + 64].to_string()
}

#[test]
fn an_lfs_object_in_the_local_store_is_checked_out_without_running_git_lfs() {
    // No `require_tool`: Browsitory reads the store itself, so this runs without git-lfs.
    let (dir, repo) = fixture();
    let pointer = lfs_pointer(b"stored content\n");
    store_lfs_object(&repo, &pointer_oid(&pointer), b"stored content\n");
    commit_on(&repo, "other", head_commit(&repo), &[("a.bin", &pointer)]);

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"stored content\n");
}

#[test]
fn an_lfs_object_that_does_not_match_its_id_is_not_checked_out() {
    let (dir, repo) = fixture();
    let pointer = lfs_pointer(b"stored content\n");
    // Same size, other bytes.
    store_lfs_object(&repo, &pointer_oid(&pointer), b"STORED CONTENT\n");
    commit_on(&repo, "other", head_commit(&repo), &[("a.bin", &pointer)]);

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), pointer);
}

#[test]
fn a_file_under_lfs_that_is_not_a_pointer_is_checked_out_as_it_is() {
    let (dir, repo) = fixture();
    commit_on(
        &repo,
        "other",
        head_commit(&repo),
        &[("a.bin", b"not a pointer\n")],
    );

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"not a pointer\n");
}
