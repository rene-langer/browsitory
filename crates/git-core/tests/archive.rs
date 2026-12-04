//! Export as archive (#1303): `write_archive` against `git archive` on the same commit.
//!
//! Each comparison reads both archives back and compares every entry: its path, kind (folder,
//! file, executable, symlink), contents or link target, and for tar its mode, owner and mtime,
//! for zip its DOS time and UTC timestamp. The archives aren't byte-identical (compression,
//! GNU long names where git writes pax headers), but everything a reader extracts is.

mod common;

use std::io::Read;
use std::path::{Path, PathBuf};

use git2::{Oid, Repository};
use git_core::archive::{
    archive_format_for, write_archive, ArchiveError, ArchiveFormat, ArchiveProgress, ArchiveRequest,
};

/// Odd on purpose: a zip's DOS time keeps even seconds only.
const COMMIT_TIME: i64 = 1_700_000_001;
const FILE: u32 = 0o100644;
const EXEC: u32 = 0o100755;
const LINK: u32 = 0o120000;
const GITLINK: u32 = 0o160000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Folder,
    File,
    Executable,
    Symlink,
}

/// A tar entry's mode bits, uid, gid, user and group name and mtime.
type TarMeta = (u32, u64, u64, String, String, u64);
/// Year, month, day, hour, minute, second.
type DosTime = (u16, u8, u8, u8, u8, u8);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    /// Without a folder's trailing `/`.
    path: String,
    kind: Kind,
    /// A file's bytes, a symlink's target; empty for a folder.
    content: Vec<u8>,
    /// tar: mode bits, uid, gid, user and group name, mtime. zip: `None`.
    tar_meta: Option<TarMeta>,
    /// zip: the DOS time (year, month, day, hour, minute, second) and the "UT" mtime.
    zip_meta: Option<(DosTime, Option<u32>)>,
}

struct TarArchive {
    entries: Vec<Entry>,
    /// The `pax_global_header` entry's content.
    global_header: Option<Vec<u8>>,
}

fn read_tar_gz(path: &Path) -> TarArchive {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let mut entries = Vec::new();
    let mut global_header = None;
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        let header = entry.header().clone();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        let kind = match header.entry_type() {
            tar::EntryType::XGlobalHeader => {
                assert!(global_header.is_none(), "one global header");
                global_header = Some(content);
                continue;
            }
            tar::EntryType::Directory => Kind::Folder,
            tar::EntryType::Symlink => {
                content = entry.link_name_bytes().unwrap().into_owned();
                Kind::Symlink
            }
            tar::EntryType::Regular if header.mode().unwrap() & 0o100 != 0 => Kind::Executable,
            tar::EntryType::Regular => Kind::File,
            other => panic!("unexpected tar entry type {other:?}"),
        };
        let path = String::from_utf8(entry.path_bytes().into_owned()).unwrap();
        entries.push(Entry {
            path: path.trim_end_matches('/').to_string(),
            kind,
            content,
            tar_meta: Some((
                header.mode().unwrap() & 0o7777,
                header.uid().unwrap(),
                header.gid().unwrap(),
                header.username().unwrap().unwrap_or("").to_string(),
                header.groupname().unwrap().unwrap_or("").to_string(),
                header.mtime().unwrap(),
            )),
            zip_meta: None,
        });
    }
    TarArchive {
        entries,
        global_header,
    }
}

struct ZipArchive {
    entries: Vec<Entry>,
    comment: Vec<u8>,
}

fn read_zip(path: &Path) -> ZipArchive {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let comment = archive.comment().to_vec();
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap().to_string();
        let mode = entry.unix_mode().unwrap_or(0);
        let kind = if name.ends_with('/') {
            Kind::Folder
        } else if mode & 0o170000 == 0o120000 {
            Kind::Symlink
        } else if mode & 0o111 != 0 {
            Kind::Executable
        } else {
            Kind::File
        };
        let dos = entry.last_modified().unwrap();
        let ut = entry.extra_data_fields().find_map(|field| match field {
            zip::extra_fields::ExtraField::ExtendedTimestamp(stamp) => stamp.mod_time(),
            _ => None,
        });
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        entries.push(Entry {
            path: name.trim_end_matches('/').to_string(),
            kind,
            content,
            tar_meta: None,
            zip_meta: Some((
                (
                    dos.year(),
                    dos.month(),
                    dos.day(),
                    dos.hour(),
                    dos.minute(),
                    dos.second(),
                ),
                ut,
            )),
        });
    }
    ZipArchive { entries, comment }
}

/// One tree entry: path, contents (a symlink's target; a gitlink's commit id in hex), mode.
type Spec<'a> = (&'a str, &'a str, u32);

/// Commits exactly `files` as the whole tree at `COMMIT_TIME` (+0000), without touching HEAD,
/// the index or the work tree.
fn commit(repo: &Repository, files: &[Spec]) -> Oid {
    let mut index = git2::Index::new().unwrap();
    for (path, contents, mode) in files {
        let id = if *mode == GITLINK {
            Oid::from_str(contents).unwrap()
        } else {
            repo.blob(contents.as_bytes()).unwrap()
        };
        index
            .add(&git2::IndexEntry {
                ctime: git2::IndexTime::new(0, 0),
                mtime: git2::IndexTime::new(0, 0),
                dev: 0,
                ino: 0,
                mode: *mode,
                uid: 0,
                gid: 0,
                file_size: contents.len() as u32,
                id,
                flags: 0,
                flags_extended: 0,
                path: path.as_bytes().to_vec(),
            })
            .unwrap();
    }
    let tree = repo.find_tree(index.write_tree_to(repo).unwrap()).unwrap();
    let time = git2::Time::new(COMMIT_TIME, 0);
    let sig = git2::Signature::new("Test User", "test@example.com", &time).unwrap();
    repo.commit(None, &sig, &sig, "archive me", &tree, &[])
        .unwrap()
}

/// A tree with something of every kind git archives.
fn varied_tree() -> Vec<Spec<'static>> {
    vec![
        ("README.md", "# readme\n", FILE),
        ("run.sh", "#!/bin/sh\necho hi\n", EXEC),
        ("link-to-readme", "README.md", LINK),
        ("a/b/deep.txt", "deep\n", FILE),
        ("a/b/tool", "#!/bin/sh\n", EXEC),
        ("a/b/up", "../../README.md", LINK),
        ("a/sibling.txt", "sibling\n", FILE),
        ("a/empty.txt", "", FILE),
        ("docs/\u{fc}n\u{ef}c\u{f6}de.txt", "unicode\n", FILE),
        (
            "long/a-folder-name-that-is-rather-long/another-folder-name-that-is-long-too/\
             and-a-file-name-making-it-over-one-hundred-bytes.txt",
            "long path\n",
            FILE,
        ),
        (
            "long-link",
            "long/a-folder-name-that-is-rather-long/another-folder-name-that-is-long-too/\
             and-a-file-name-making-it-over-one-hundred-bytes.txt",
            LINK,
        ),
        (
            "vendor/sub",
            "0123456789abcdef0123456789abcdef01234567",
            GITLINK,
        ),
        ("big.bin", BIG.as_str(), FILE),
    ]
}

/// Larger than a deflate window, so compression has real work.
static BIG: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    (0..200_000u32)
        .map(|i| char::from(b'a' + (i * 7919 % 26) as u8))
        .collect()
});

fn git_archive(repo_dir: &Path, out: &Path, format: &str, args: &[&str]) {
    let mut command = test_support::git_command(repo_dir);
    command
        .env("TZ", "UTC")
        .args(["archive", "--format", format, "-o"]);
    command.arg(out).args(args);
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "git archive {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn request(
    commit_id: Oid,
    folder: Option<&str>,
    prefix: &str,
    format: ArchiveFormat,
) -> ArchiveRequest {
    ArchiveRequest {
        commit_id: commit_id.to_string(),
        folder: folder.map(str::to_string),
        prefix: prefix.to_string(),
        format,
    }
}

fn ours(repo: &Repository, request: &ArchiveRequest, out: &Path) -> u64 {
    write_archive(repo, request, out, &mut |_| {})
        .unwrap_or_else(|error| panic!("write_archive: {error}"))
        .files
}

/// Exports `id` (optionally `folder`, with `prefix`) both ways in both formats and compares.
fn assert_same_as_git(dir: &Path, repo: &Repository, id: Oid, folder: Option<&str>, prefix: &str) {
    let out = tempfile::TempDir::new().unwrap();
    let mut git_args = Vec::new();
    let prefix_arg = format!("--prefix={prefix}");
    if !prefix.is_empty() {
        git_args.push(prefix_arg.as_str());
    }
    let id_text = id.to_string();
    git_args.push(&id_text);
    if let Some(folder) = folder {
        git_args.extend(["--", folder]);
    }

    let git_tar = out.path().join("git.tar.gz");
    let our_tar = out.path().join("ours.tar.gz");
    git_archive(dir, &git_tar, "tar.gz", &git_args);
    let tar_files = ours(
        repo,
        &request(id, folder, prefix, ArchiveFormat::TarGz),
        &our_tar,
    );
    let (git_tar, our_tar) = (read_tar_gz(&git_tar), read_tar_gz(&our_tar));
    assert_eq!(our_tar.entries, git_tar.entries, "tar.gz entries");
    assert_eq!(
        our_tar.global_header, git_tar.global_header,
        "pax global header"
    );

    let git_zip = out.path().join("git.zip");
    let our_zip = out.path().join("ours.zip");
    git_archive(dir, &git_zip, "zip", &git_args);
    let zip_files = ours(
        repo,
        &request(id, folder, prefix, ArchiveFormat::Zip),
        &our_zip,
    );
    let (git_zip, our_zip) = (read_zip(&git_zip), read_zip(&our_zip));
    assert_eq!(our_zip.entries, git_zip.entries, "zip entries");
    assert_eq!(our_zip.comment, git_zip.comment, "zip comment");

    let files = git_tar
        .entries
        .iter()
        .filter(|entry| entry.kind != Kind::Folder)
        .count() as u64;
    assert_eq!((tar_files, zip_files), (files, files), "files reported");
}

fn paths(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.path.as_str()).collect()
}

#[test]
fn the_whole_tree_matches_git_archive_with_and_without_a_prefix() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let id = commit(&repo, &varied_tree());
    assert_same_as_git(dir.path(), &repo, id, None, "");
    assert_same_as_git(dir.path(), &repo, id, None, "project-1.0/");
}

#[test]
fn a_prefix_without_a_trailing_slash_is_a_folder_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let id = commit(&repo, &[("a.txt", "a\n", FILE)]);
    let out = tempfile::TempDir::new().unwrap();
    let archive = out.path().join("x.tar.gz");
    ours(
        &repo,
        &request(id, None, "project", ArchiveFormat::TarGz),
        &archive,
    );
    assert_eq!(
        paths(&read_tar_gz(&archive).entries),
        ["project", "project/a.txt"]
    );
    // git's `--prefix=project/` (git itself would glue `project` and `a.txt` together).
    assert_same_as_git(dir.path(), &repo, id, None, "project/");
}

#[test]
fn a_folder_matches_git_archive_of_that_path() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let id = commit(&repo, &varied_tree());
    assert_same_as_git(dir.path(), &repo, id, Some("a/b"), "");
    assert_same_as_git(dir.path(), &repo, id, Some("a/b"), "p/");
    assert_same_as_git(dir.path(), &repo, id, Some("a"), "p/");
}

#[test]
fn a_submodule_is_an_empty_folder_and_its_content_isnt_read() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    // The gitlink names a commit this repository doesn't have, as a submodule's usually is.
    let id = commit(&repo, &varied_tree());
    let out = tempfile::TempDir::new().unwrap();
    let archive = out.path().join("x.tar.gz");
    ours(
        &repo,
        &request(id, None, "", ArchiveFormat::TarGz),
        &archive,
    );
    let entries = read_tar_gz(&archive).entries;
    let sub = entries
        .iter()
        .find(|entry| entry.path == "vendor/sub")
        .unwrap();
    assert_eq!((sub.kind, sub.content.as_slice()), (Kind::Folder, &b""[..]));
    assert!(!entries
        .iter()
        .any(|entry| entry.path.starts_with("vendor/sub/")));
    assert_same_as_git(dir.path(), &repo, id, Some("vendor"), "");
}

#[test]
fn modes_owner_and_time_are_gits_in_tar() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = common::init_repo();
    let id = commit(&repo, &varied_tree());
    let out = tempfile::TempDir::new().unwrap();
    let archive = out.path().join("x.tar.gz");
    ours(
        &repo,
        &request(id, None, "", ArchiveFormat::TarGz),
        &archive,
    );
    let entries = read_tar_gz(&archive).entries;
    let meta = |path: &str| {
        let entry = entries.iter().find(|entry| entry.path == path).unwrap();
        let (mode, uid, gid, user, group, mtime) = entry.tar_meta.clone().unwrap();
        assert_eq!(
            (uid, gid, user.as_str(), group.as_str()),
            (0, 0, "root", "root")
        );
        assert_eq!(mtime, COMMIT_TIME as u64);
        mode
    };
    assert_eq!(meta("README.md"), 0o664);
    assert_eq!(meta("run.sh"), 0o775);
    assert_eq!(meta("a"), 0o775);
    assert_eq!(meta("link-to-readme"), 0o777);
}

#[test]
fn export_ignore_matches_git_archive() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let id = commit(
        &repo,
        &[
            (
                ".gitattributes",
                "# comment\n*.log export-ignore\n/build export-ignore\nnotes/ export-ignore\n\
                 **/tmp export-ignore\n\"quoted name.txt\" export-ignore\n\
                 secret-* export-ignore\n",
                FILE,
            ),
            ("keep.txt", "keep\n", FILE),
            ("debug.log", "log\n", FILE),
            ("quoted name.txt", "q\n", FILE),
            ("build/out.o", "o\n", FILE),
            (
                "src/build/kept.txt",
                "anchored pattern: only the root build\n",
                FILE,
            ),
            (
                "notes",
                "a file named like the folder pattern stays\n",
                FILE,
            ),
            ("src/notes/n.txt", "folder pattern at any depth\n", FILE),
            ("src/deep/tmp/t.txt", "t\n", FILE),
            (
                "src/.gitattributes",
                "keep.log -export-ignore\nlocal.txt export-ignore\n",
                FILE,
            ),
            ("src/keep.log", "unset below\n", FILE),
            ("src/other.log", "still ignored\n", FILE),
            ("src/local.txt", "ignored by src's file\n", FILE),
            ("local.txt", "src's file doesn't reach up\n", FILE),
            ("src/secret-key", "s\n", FILE),
            ("only-ignored/x.log", "the folder stays, empty\n", FILE),
        ],
    );
    assert_same_as_git(dir.path(), &repo, id, None, "");
    assert_same_as_git(dir.path(), &repo, id, None, "p/");
    assert_same_as_git(dir.path(), &repo, id, Some("src"), "");

    let out = tempfile::TempDir::new().unwrap();
    let archive = out.path().join("x.tar.gz");
    ours(
        &repo,
        &request(id, None, "", ArchiveFormat::TarGz),
        &archive,
    );
    let entries = read_tar_gz(&archive).entries;
    assert_eq!(
        paths(&entries),
        [
            ".gitattributes",
            "keep.txt",
            "local.txt",
            "notes",
            "only-ignored",
            "src",
            "src/.gitattributes",
            "src/build",
            "src/build/kept.txt",
            "src/keep.log",
        ]
    );
}

#[test]
fn attributes_the_commit_doesnt_have_are_not_read() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let id = commit(&repo, &[("a.txt", "a\n", FILE), ("b.txt", "b\n", FILE)]);
    // In the work tree and in the index, not in the commit: `git archive` reads neither.
    std::fs::write(dir.path().join(".gitattributes"), "a.txt export-ignore\n").unwrap();
    let mut index = repo.index().unwrap();
    let staged = repo.blob(b"b.txt export-ignore\n").unwrap();
    index
        .add(&git2::IndexEntry {
            ctime: git2::IndexTime::new(0, 0),
            mtime: git2::IndexTime::new(0, 0),
            dev: 0,
            ino: 0,
            mode: FILE,
            uid: 0,
            gid: 0,
            file_size: 0,
            id: staged,
            flags: 0,
            flags_extended: 0,
            path: b".gitattributes".to_vec(),
        })
        .unwrap();
    index.write().unwrap();
    assert_same_as_git(dir.path(), &repo, id, None, "");
    let out = tempfile::TempDir::new().unwrap();
    let archive = out.path().join("x.zip");
    ours(&repo, &request(id, None, "", ArchiveFormat::Zip), &archive);
    assert_eq!(paths(&read_zip(&archive).entries), ["a.txt", "b.txt"]);
}

#[test]
fn info_attributes_and_core_attributes_file_count_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let id = commit(
        &repo,
        &[
            (".gitattributes", "*.tmp export-ignore\n", FILE),
            ("a.tmp", "ignored by the tree\n", FILE),
            ("b.info", "ignored by info/attributes\n", FILE),
            ("c.global", "ignored by core.attributesFile\n", FILE),
            ("d.tmp-kept", "kept\n", FILE),
            ("e.tmp", "info/attributes unsets the tree's\n", FILE),
        ],
    );
    let info = repo.path().join("info");
    std::fs::create_dir_all(&info).unwrap();
    std::fs::write(
        info.join("attributes"),
        "*.info export-ignore\ne.tmp -export-ignore\n",
    )
    .unwrap();
    let global_dir = tempfile::TempDir::new().unwrap();
    let global = global_dir.path().join("attributes");
    std::fs::write(&global, "*.global export-ignore\n*.info -export-ignore\n").unwrap();
    repo.config()
        .unwrap()
        .set_str("core.attributesFile", global.to_str().unwrap())
        .unwrap();
    assert_same_as_git(dir.path(), &repo, id, None, "");
    let out = tempfile::TempDir::new().unwrap();
    let archive = out.path().join("x.zip");
    ours(&repo, &request(id, None, "", ArchiveFormat::Zip), &archive);
    assert_eq!(
        paths(&read_zip(&archive).entries),
        [".gitattributes", "d.tmp-kept", "e.tmp"]
    );
}

#[test]
fn core_ignorecase_folds_attribute_patterns_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    repo.config()
        .unwrap()
        .set_bool("core.ignoreCase", true)
        .unwrap();
    let id = commit(
        &repo,
        &[
            (
                ".gitattributes",
                "*.LOG export-ignore\n/Build/ export-ignore\n",
                FILE,
            ),
            ("x.log", "x\n", FILE),
            ("build/y.txt", "y\n", FILE),
            ("z.txt", "z\n", FILE),
        ],
    );
    assert_same_as_git(dir.path(), &repo, id, None, "");
    let out = tempfile::TempDir::new().unwrap();
    let archive = out.path().join("x.zip");
    ours(&repo, &request(id, None, "", ArchiveFormat::Zip), &archive);
    assert_eq!(
        paths(&read_zip(&archive).entries),
        [".gitattributes", "z.txt"]
    );
}

#[test]
fn the_commit_id_is_in_the_tar_header_and_the_zip_comment() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let id = commit(&repo, &[("a.txt", "a\n", FILE)]);
    let out = tempfile::TempDir::new().unwrap();
    let tar_gz = out.path().join("x.tar.gz");
    ours(&repo, &request(id, None, "", ArchiveFormat::TarGz), &tar_gz);
    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(&tar_gz).unwrap())
        .read_to_end(&mut tar)
        .unwrap();
    let mut command = test_support::git_command(dir.path());
    command
        .arg("get-tar-commit-id")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), &tar).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        id.to_string()
    );

    let zip = out.path().join("x.zip");
    ours(&repo, &request(id, None, "", ArchiveFormat::Zip), &zip);
    assert_eq!(read_zip(&zip).comment, id.to_string().into_bytes());
}

/// Documented differences from `git archive`: no `export-subst` expansion, no working-tree
/// conversion (`eol`, `text`): every blob goes in as stored.
#[test]
fn export_subst_and_eol_files_are_written_as_stored() {
    let (_dir, repo) = common::init_repo();
    let id = commit(
        &repo,
        &[
            (
                ".gitattributes",
                "version.txt export-subst\n*.bat eol=crlf\n",
                FILE,
            ),
            ("version.txt", "$Format:%H$\n", FILE),
            ("run.bat", "echo one\necho two\n", FILE),
        ],
    );
    let out = tempfile::TempDir::new().unwrap();
    for (name, format) in [
        ("x.zip", ArchiveFormat::Zip),
        ("x.tar.gz", ArchiveFormat::TarGz),
    ] {
        let archive = out.path().join(name);
        ours(&repo, &request(id, None, "", format), &archive);
        let entries = match format {
            ArchiveFormat::Zip => read_zip(&archive).entries,
            ArchiveFormat::TarGz => read_tar_gz(&archive).entries,
        };
        let content = |path: &str| {
            entries
                .iter()
                .find(|entry| entry.path == path)
                .unwrap()
                .content
                .clone()
        };
        assert_eq!(content("version.txt"), b"$Format:%H$\n", "{name}");
        assert_eq!(content("run.bat"), b"echo one\necho two\n", "{name}");
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn an_existing_file_is_replaced_only_by_a_complete_archive() {
    let (_dir, repo) = common::init_repo();
    let id = commit(&repo, &[("a.txt", "a\n", FILE)]);
    let out = tempfile::TempDir::new().unwrap();
    let destination = out.path().join("release.zip");
    std::fs::write(&destination, "old").unwrap();

    let missing = Oid::from_str("1111111111111111111111111111111111111111").unwrap();
    let failed = write_archive(
        &repo,
        &request(missing, None, "", ArchiveFormat::Zip),
        &destination,
        &mut |_| {},
    );
    assert!(matches!(failed, Err(ArchiveError::Git(_))), "{failed:?}");
    let not_a_folder = write_archive(
        &repo,
        &request(id, Some("a.txt"), "", ArchiveFormat::Zip),
        &destination,
        &mut |_| {},
    );
    assert!(
        matches!(not_a_folder, Err(ArchiveError::NotAFolder(ref path)) if path == "a.txt"),
        "{not_a_folder:?}"
    );
    let outside = write_archive(
        &repo,
        &request(id, Some("../x"), "", ArchiveFormat::Zip),
        &destination,
        &mut |_| {},
    );
    assert!(
        matches!(outside, Err(ArchiveError::InvalidPath(_))),
        "{outside:?}"
    );
    assert_eq!(std::fs::read(&destination).unwrap(), b"old");
    assert_eq!(
        names_in(out.path()),
        ["release.zip"],
        "no temporary file left"
    );

    ours(
        &repo,
        &request(id, None, "", ArchiveFormat::Zip),
        &destination,
    );
    assert_eq!(paths(&read_zip(&destination).entries), ["a.txt"]);
    assert_eq!(names_in(out.path()), ["release.zip"]);
}

#[test]
fn a_folder_destination_is_refused() {
    let (_dir, repo) = common::init_repo();
    let id = commit(&repo, &[("a.txt", "a\n", FILE)]);
    let out = tempfile::TempDir::new().unwrap();
    let folder = out.path().join("release.zip");
    std::fs::create_dir(&folder).unwrap();
    let result = write_archive(
        &repo,
        &request(id, None, "", ArchiveFormat::Zip),
        &folder,
        &mut |_| {},
    );
    assert!(
        matches!(result, Err(ArchiveError::DestinationIsFolder(_))),
        "{result:?}"
    );
    assert!(folder.is_dir());
    assert_eq!(names_in(out.path()), ["release.zip"]);
    assert!(names_in(&folder).is_empty());
}

#[test]
fn the_format_follows_the_picked_name_and_no_extension_is_added() {
    let zip = ArchiveFormat::Zip;
    let tar = ArchiveFormat::TarGz;
    for (name, chosen, expected) in [
        ("a.zip", tar, zip),
        ("a.ZIP", tar, zip),
        ("a.tar.gz", zip, tar),
        ("a.TGZ", zip, tar),
        ("a.tgz", zip, tar),
        ("a", zip, zip),
        ("a", tar, tar),
        ("a.gz", zip, zip),
        ("a.tar", zip, zip),
        ("zip", tar, tar),
        (".zip", tar, tar),
        (".tgz", zip, zip),
    ] {
        assert_eq!(
            archive_format_for(Path::new(name), chosen),
            expected,
            "{name}"
        );
    }

    let (_dir, repo) = common::init_repo();
    let id = commit(&repo, &[("a.txt", "a\n", FILE)]);
    let out = tempfile::TempDir::new().unwrap();
    let tgz = out.path().join("release.tgz");
    let summary = write_archive(
        &repo,
        &request(id, None, "", ArchiveFormat::Zip),
        &tgz,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(summary.format, ArchiveFormat::TarGz);
    assert_eq!(paths(&read_tar_gz(&tgz).entries), ["a.txt"]);

    let bare: PathBuf = out.path().join("release");
    ours(&repo, &request(id, None, "", ArchiveFormat::Zip), &bare);
    assert_eq!(paths(&read_zip(&bare).entries), ["a.txt"]);
    assert_eq!(names_in(out.path()), ["release", "release.tgz"]);
}

#[test]
fn progress_counts_files_up_to_the_total() {
    let (_dir, repo) = common::init_repo();
    let id = commit(&repo, &varied_tree());
    let out = tempfile::TempDir::new().unwrap();
    for (name, format) in [
        ("x.zip", ArchiveFormat::Zip),
        ("x.tar.gz", ArchiveFormat::TarGz),
    ] {
        let mut reports: Vec<ArchiveProgress> = Vec::new();
        let summary = write_archive(
            &repo,
            &request(id, None, "", format),
            &out.path().join(name),
            &mut |progress| reports.push(progress),
        )
        .unwrap();
        // Every file and symlink of `varied_tree` but the gitlink.
        assert_eq!(summary.files, 12, "{name}");
        let last = *reports.last().expect("a final report");
        assert_eq!(
            last,
            ArchiveProgress {
                done: 12,
                total: 12
            },
            "{name}"
        );
        assert!(reports
            .iter()
            .all(|report| report.total == 12 && report.done <= 12));
        assert!(reports.windows(2).all(|pair| pair[0].done <= pair[1].done));
    }
}

/// A dozen small files take well under the 100 ms between reports: only the first and the last
/// report go out, not one per file.
#[test]
fn progress_is_reported_at_most_every_100_ms() {
    let (_dir, repo) = common::init_repo();
    let id = commit(&repo, &varied_tree());
    let out = tempfile::TempDir::new().unwrap();
    let mut reports = 0;
    write_archive(
        &repo,
        &request(id, None, "", ArchiveFormat::Zip),
        &out.path().join("x.zip"),
        &mut |_| reports += 1,
    )
    .unwrap();
    assert!(reports < 12, "{reports} reports for 12 files");
}

/// The archive is written next to the destination (so the final rename stays on one file
/// system), as a hidden `.partial` file while it grows.
#[test]
fn the_archive_grows_in_a_temporary_file_next_to_the_destination() {
    let (_dir, repo) = common::init_repo();
    let id = commit(&repo, &varied_tree());
    let out = tempfile::TempDir::new().unwrap();
    let folder = out.path().join("releases");
    std::fs::create_dir(&folder).unwrap();
    let destination = folder.join("x.tar.gz");
    let mut seen: Vec<Vec<String>> = Vec::new();
    write_archive(
        &repo,
        &request(id, None, "", ArchiveFormat::TarGz),
        &destination,
        &mut |_| seen.push(names_in(&folder)),
    )
    .unwrap();
    let first = &seen[0];
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(
        first[0].starts_with(".browsitory-archive-") && first[0].ends_with(".partial"),
        "{first:?}"
    );
    assert_eq!(names_in(&folder), ["x.tar.gz"]);
}

/// `git archive` reads a `.gitattributes` that is a symbolic link in the tree as its blob: the
/// link's target text is taken for the file's lines.
#[test]
fn a_symlinked_gitattributes_is_read_as_its_blob_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let id = commit(
        &repo,
        &[
            (".gitattributes", "a.txt export-ignore\n", LINK),
            ("a.txt", "a\n", FILE),
            ("sub/.gitattributes", "b.txt export-ignore\n", LINK),
            ("sub/b.txt", "b\n", FILE),
        ],
    );
    assert_same_as_git(dir.path(), &repo, id, None, "");
    let out = tempfile::TempDir::new().unwrap();
    let archive = out.path().join("x.zip");
    ours(&repo, &request(id, None, "", ArchiveFormat::Zip), &archive);
    assert_eq!(
        paths(&read_zip(&archive).entries),
        [".gitattributes", "sub", "sub/.gitattributes"]
    );
}
