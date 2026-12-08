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

#[cfg(test)]
mod tests {
    use super::*;

    fn sha1_hex(pieces: &[&[u8]]) -> String {
        let mut hasher = Sha1::new();
        for piece in pieces {
            hasher.update(piece);
        }
        to_hex(&hasher.finish())
    }

    #[test]
    fn sha1_gives_the_standard_digests() {
        assert_eq!(sha1_hex(&[]), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            sha1_hex(&[b"abc"]),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        // 56 bytes: the length no longer fits the last block.
        assert_eq!(
            sha1_hex(&[b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"]),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            sha1_hex(&[&[b'a'; 1_000_000]]),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }

    #[test]
    fn sha1_of_pieces_is_that_of_the_whole() {
        let data: Vec<u8> = (0..=255u8).cycle().take(300).collect();
        let whole = sha1_hex(&[&data]);
        assert_eq!(
            sha1_hex(&[
                &data[..10],
                &data[10..64],
                &data[64..65],
                &data[65..200],
                &data[200..]
            ]),
            whole
        );
        assert_eq!(sha1_hex(&[&data[..128], &data[128..]]), whole);
    }

    /// git 2.56.1's id and preimage of the issue's conflict (`b` against `c`).
    const ISSUE_ID: &str = "eae74f9cbdbc2625377f9663e106ffe1dfbf8814";
    const ISSUE_PREIMAGE: &[u8] = b"<<<<<<<\nb\n=======\nc\n>>>>>>>\n";

    #[test]
    fn a_conflict_is_normalized_and_named_as_git_does() {
        let found = normalize(b"<<<<<<< HEAD\nc\n=======\nb\n>>>>>>> feat\n", 7);
        assert_eq!(found.scan, Scan::Conflicts);
        assert_eq!(found.text, ISSUE_PREIMAGE);
        assert_eq!(to_hex(&found.id), ISSUE_ID);
        // The sides in either order, and a diff3 ancestor, make the same conflict.
        let swapped = normalize(b"<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> feat\n", 7);
        assert_eq!(swapped.text, ISSUE_PREIMAGE);
        assert_eq!(to_hex(&swapped.id), ISSUE_ID);
        let diff3 = normalize(
            b"<<<<<<< ours\nc\n||||||| base\na\n=======\nb\n>>>>>>> theirs\n",
            7,
        );
        assert_eq!(diff3.scan, Scan::Conflicts);
        assert_eq!(diff3.text, ISSUE_PREIMAGE);
        assert_eq!(to_hex(&diff3.id), ISSUE_ID);
    }

    #[test]
    fn the_lines_around_a_conflict_are_kept_and_not_hashed() {
        let found = normalize(b"top\n<<<<<<< a\nc\n=======\nb\n>>>>>>> b\nend", 7);
        assert_eq!(found.scan, Scan::Conflicts);
        assert_eq!(found.text, b"top\n<<<<<<<\nb\n=======\nc\n>>>>>>>\nend");
        assert_eq!(to_hex(&found.id), ISSUE_ID);
    }

    #[test]
    fn every_conflict_counts_in_the_id() {
        let found = normalize(
            b"<<<<<<< a\nc\n=======\nb\n>>>>>>> b\nmid\n<<<<<<< a\nx\n=======\ny\n>>>>>>> b\n",
            7,
        );
        assert_eq!(found.scan, Scan::Conflicts);
        assert_eq!(to_hex(&found.id), sha1_hex(&[b"b\n\0c\n\0x\n\0y\n\0"]));
    }

    #[test]
    fn a_file_without_conflicts_is_clean_and_unchanged() {
        let found = normalize(b"one\n=======\ntwo", 7);
        assert_eq!(found.scan, Scan::Clean);
        assert_eq!(found.text, b"one\n=======\ntwo");
        assert_eq!(to_hex(&found.id), sha1_hex(&[]));
        assert_eq!(normalize(b"", 7).scan, Scan::Clean);
    }

    #[test]
    fn a_conflict_that_doesn_t_end_properly_is_broken() {
        for content in [
            &b"<<<<<<< a\nb\n"[..],
            b"<<<<<<< a\nb\n>>>>>>> c\n",
            b"<<<<<<< a\nb\n=======\nc\n|||||||\n",
            b"<<<<<<< a\nb\n=======\nc\n=======\n",
            b"<<<<<<< a\n=======\nc\n<<<<<<< d\n",
            // The last conflict decides.
            b"<<<<<<< a\nb\n=======\nc\n>>>>>>> d\n<<<<<<< e\n",
        ] {
            assert_eq!(
                normalize(content, 7).scan,
                Scan::Broken,
                "{}",
                String::from_utf8_lossy(content)
            );
        }
        // An ancestor section right after the first side is fine, a second one isn't.
        assert_eq!(
            normalize(b"<<<<<<< a\n||||||| o\nx\n=======\nc\n>>>>>>> d\n", 7).scan,
            Scan::Conflicts
        );
        assert_eq!(
            normalize(
                b"<<<<<<< a\n||||||| o\n||||||| p\n=======\nc\n>>>>>>> d\n",
                7
            )
            .scan,
            Scan::Broken
        );
    }

    #[test]
    fn a_nested_conflict_is_normalized_into_its_side() {
        let found = normalize(
            b"<<<<<<< a\n<<<<<<< b\nq\n=======\np\n>>>>>>> c\n=======\nz\n>>>>>>> d\n",
            7,
        );
        assert_eq!(found.scan, Scan::Conflicts);
        let one: &[u8] = b"<<<<<<<\np\n=======\nq\n>>>>>>>\n";
        let mut text = b"<<<<<<<\n".to_vec();
        text.extend_from_slice(one);
        text.extend_from_slice(b"=======\nz\n>>>>>>>\n");
        assert_eq!(found.text, text);
        assert_eq!(to_hex(&found.id), sha1_hex(&[one, b"\0z\n\0"]));
        // In the ancestor section or the second side, it belongs to the second side.
        let found = normalize(
            b"<<<<<<< a\ny\n||||||| o\n<<<<<<< b\nq\n=======\np\n>>>>>>> c\n=======\nz\n>>>>>>> d\n",
            7,
        );
        assert_eq!(
            found.text,
            b"<<<<<<<\n<<<<<<<\np\n=======\nq\n>>>>>>>\nz\n=======\ny\n>>>>>>>\n"
        );
        // A broken nested conflict breaks the outer one.
        assert_eq!(
            normalize(
                b"<<<<<<< a\n<<<<<<< b\nq\n>>>>>>> c\n=======\nz\n>>>>>>> d\n",
                7
            )
            .scan,
            Scan::Broken
        );
    }

    #[test]
    fn crlf_lines_keep_their_ends_and_markers_get_a_newline() {
        let found = normalize(b"<<<<<<< a\r\nc\r\n=======\r\nb\r\n>>>>>>> d\r\n", 7);
        assert_eq!(found.scan, Scan::Conflicts);
        assert_eq!(found.text, b"<<<<<<<\nb\r\n=======\nc\r\n>>>>>>>\n");
    }

    #[test]
    fn markers_are_read_as_git_reads_them() {
        let cases: &[(&[u8], usize, Option<u8>)] = &[
            (b"<<<<<<< x\n", 7, Some(b'<')),
            (b">>>>>>> x\n", 7, Some(b'>')),
            (b"=======\n", 7, Some(b'=')),
            (b"|||||||\n", 7, Some(b'|')),
            (b"||||||| base\n", 7, Some(b'|')),
            (b"=======\t\n", 7, Some(b'=')),
            (b"=======\r\n", 7, Some(b'=')),
            (b"======= \n", 7, Some(b'=')),
            (b"<<<<<<<\n", 7, None),
            (b">>>>>>>\r\n", 7, None),
            (b"=======", 7, None),
            (b"========\n", 7, None),
            (b"======\n", 7, None),
            (b"=======x\n", 7, None),
            (b"=======\x0b\n", 7, None),
            (b"=======\x0c\n", 7, None),
            (b"=====-=\n", 7, None),
            (b"abcdefg\n", 7, None),
            (b"", 7, None),
            (b"<<<<<<<<<< x\n", 10, Some(b'<')),
            (b"<<<<<<< x\n", 10, None),
            (b"= \n", 1, Some(b'=')),
        ];
        for (line, size, expected) in cases {
            assert_eq!(
                marker(line, *size),
                *expected,
                "{:?} at {size}",
                String::from_utf8_lossy(line)
            );
        }
    }

    fn id(hex: char, variant: usize) -> Id {
        Id {
            hex: hex.to_string().repeat(40),
            variant: Some(variant),
        }
    }

    #[test]
    fn merge_rr_is_read_as_git_writes_it() {
        let a = "a".repeat(40);
        let b = "B".repeat(40);
        let bytes = format!("{a}\tf\0{b}.12\tdir/g h\0{a}.0\tlast");
        let session = parse_merge_rr(bytes.as_bytes()).unwrap();
        let expected: BTreeMap<Vec<u8>, Id> = [
            (b"f".to_vec(), id('a', 0)),
            (b"dir/g h".to_vec(), id('B', 12)),
            (b"last".to_vec(), id('a', 0)),
        ]
        .into_iter()
        .collect();
        assert_eq!(session, expected);
        assert_eq!(parse_merge_rr(b"").unwrap(), BTreeMap::new());
        // A later record of a path wins.
        let twice = format!("{a}\tf\0{a}.3\tf\0");
        assert_eq!(
            parse_merge_rr(twice.as_bytes()).unwrap()[&b"f".to_vec()],
            id('a', 3)
        );
        // `<id>.` reads as variant 0, as git's `strtol` reads it.
        let dot = format!("{a}.\tf\0");
        assert_eq!(
            parse_merge_rr(dot.as_bytes()).unwrap()[&b"f".to_vec()],
            id('a', 0)
        );
    }

    #[test]
    fn a_corrupt_merge_rr_is_refused() {
        let a = "a".repeat(40);
        for bytes in [
            format!("{a}\t"),
            format!("{}\tf\0", "a".repeat(39)),
            format!("{}g\tf\0", "a".repeat(39)),
            format!("{a} f\0"),
            format!("{a}.1x\tf\0"),
            format!("{a}.1001\tf\0"),
            format!("{a}\tf\0\0"),
        ] {
            assert_eq!(parse_merge_rr(bytes.as_bytes()), None, "{bytes:?}");
        }
        assert!(parse_merge_rr(format!("{a}.1000\tf\0").as_bytes()).is_some());
        assert!(parse_merge_rr(format!("{a}\tf").as_bytes()).is_some());
    }

    #[test]
    fn merge_rr_is_written_as_git_writes_it() {
        let session: BTreeMap<Vec<u8>, Id> = [
            (b"z".to_vec(), id('a', 0)),
            (b"b".to_vec(), id('c', 2)),
            (
                b"m".to_vec(),
                Id {
                    hex: "d".repeat(40),
                    variant: None,
                },
            ),
        ]
        .into_iter()
        .collect();
        let a = "a".repeat(40);
        let c = "c".repeat(40);
        assert_eq!(
            merge_rr_bytes(&session),
            format!("{c}.2\tb\0{a}\tz\0").into_bytes()
        );
        assert_eq!(merge_rr_bytes(&BTreeMap::new()), b"");
    }

    #[test]
    fn rr_cache_file_names_give_their_variant() {
        let cases: &[(&str, Option<usize>)] = &[
            ("preimage", Some(0)),
            ("preimage.3", Some(3)),
            ("preimage.", Some(0)),
            ("preimage.1000", Some(1000)),
            ("preimage.1001", None),
            ("preimage.x", None),
            ("preimage.1x", None),
            ("preimagex", None),
            ("postimage", None),
            ("thisimage", None),
        ];
        for (name, expected) in cases {
            assert_eq!(rr_file_variant(name, "preimage"), *expected, "{name}");
        }
    }

    #[test]
    fn an_id_is_written_in_lowercase_hex() {
        let mut id = [0u8; 20];
        id[0] = 0xab;
        id[19] = 0x0f;
        assert_eq!(to_hex(&id), format!("ab{}0f", "0".repeat(36)));
    }
}
