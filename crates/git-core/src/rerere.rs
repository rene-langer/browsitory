//! git's rerere, "reuse recorded resolution" (#1404). Scaffold: nothing is recorded or replayed
//! yet.

#![allow(dead_code)]

use std::collections::BTreeMap;

use git2::Repository;

use crate::status::StatusEntry;

/// git's rerere pass (`repo_rerere`): after an operation stopped with conflicts, and after a
/// commit.
pub(crate) fn run(_repo: &Repository) {}

/// Forgets the conflict session (`MERGE_RR`), as git's `remove_branch_state` does.
pub(crate) fn forget_session(_repo: &Repository) {}

/// git's `rerere clear`, which `git rebase --abort` runs.
pub(crate) fn clear(_repo: &Repository) {}

/// Sets `StatusEntry::reused_resolution` on each conflicted entry whose file a recorded
/// resolution resolved.
pub(crate) fn annotate(_repo: &Repository, _entries: &mut [StatusEntry]) {}

/// git's `handle_path` result: no conflict hunk, conflict hunks, or hunks it can't read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scan {
    Clean,
    Conflicts,
    Broken,
}

/// A file's content with its conflict hunks normalized, and the conflict id of those hunks.
#[derive(Debug)]
struct Normalized {
    scan: Scan,
    text: Vec<u8>,
    id: [u8; 20],
}

fn normalize(_content: &[u8], _marker_size: usize) -> Normalized {
    Normalized {
        scan: Scan::Clean,
        text: Vec::new(),
        id: [0; 20],
    }
}

fn marker(_line: &[u8], _size: usize) -> Option<u8> {
    None
}

/// A conflict id with its variant: `None` until one is assigned (git's `-1`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Id {
    hex: String,
    variant: Option<usize>,
}

fn parse_merge_rr(_bytes: &[u8]) -> Option<BTreeMap<Vec<u8>, Id>> {
    Some(BTreeMap::new())
}

fn merge_rr_bytes(_session: &BTreeMap<Vec<u8>, Id>) -> Vec<u8> {
    Vec::new()
}

fn rr_file_variant(_name: &str, _file: &str) -> Option<usize> {
    None
}

fn to_hex(_id: &[u8; 20]) -> String {
    String::new()
}

struct Sha1;

impl Sha1 {
    fn new() -> Self {
        Sha1
    }

    fn update(&mut self, _data: &[u8]) {}

    fn finish(self) -> [u8; 20] {
        [0; 20]
    }
}
