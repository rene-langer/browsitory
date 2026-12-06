//! The order `git tag -l` lists tags in (#1351): the `tag.sort` keys git's ref-filter supports
//! for tags that Browsitory follows, and git's `versioncmp` with `versionsort.suffix`.

use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Refname,
    Version,
    CreatorDate,
    TaggerDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SortKey {
    field: Field,
    reverse: bool,
}

/// One tag as the sort sees it.
pub(crate) struct SortEntry<'a> {
    pub name: &'a str,
    pub creator_timestamp: Option<i64>,
    pub tagger_timestamp: Option<i64>,
}

/// `tag.sort` and the version suffixes, read once per listing.
pub(crate) struct TagSort {
    /// In config order: the last one is the primary key, as with several `--sort` options.
    /// Empty: name order, also when any value is one Browsitory doesn't follow.
    keys: Vec<SortKey>,
    suffixes: Vec<Vec<u8>>,
}

impl TagSort {
    pub(crate) fn from_config(config: &git2::Config) -> Self {
        let tag_sort = multivar(config, "tag.sort");
        let keys = tag_sort
            .iter()
            .map(|value| parse_key(value))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        // git reads `versionsort.prereleaseSuffix` only when `versionsort.suffix` is unset.
        let mut suffixes = multivar(config, "versionsort.suffix");
        if suffixes.is_empty() {
            suffixes = multivar(config, "versionsort.prereleaseSuffix");
        }
        Self {
            keys,
            suffixes: suffixes.into_iter().map(String::into_bytes).collect(),
        }
    }

    /// Indices of `entries` in `git tag -l` order.
    pub(crate) fn listing_order(&self, entries: &[SortEntry]) -> Vec<usize> {
        let refnames: Vec<Vec<u8>> = entries.iter().map(|entry| refname(entry.name)).collect();
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by(|&a, &b| {
            for key in self.keys.iter().rev() {
                let ordering =
                    match key.field {
                        Field::Refname => refnames[a].cmp(&refnames[b]),
                        Field::Version => versioncmp(&refnames[a], &refnames[b], &self.suffixes),
                        Field::CreatorDate => date(entries[a].creator_timestamp)
                            .cmp(&date(entries[b].creator_timestamp)),
                        Field::TaggerDate => date(entries[a].tagger_timestamp)
                            .cmp(&date(entries[b].tagger_timestamp)),
                    };
                let ordering = if key.reverse {
                    ordering.reverse()
                } else {
                    ordering
                };
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            // ref-filter's tie-break, never reversed.
            refnames[a].cmp(&refnames[b])
        });
        order
    }

    /// Each entry's position in `git tag --sort=v:refname` order.
    pub(crate) fn version_ranks(&self, entries: &[SortEntry]) -> Vec<u32> {
        let refnames: Vec<Vec<u8>> = entries.iter().map(|entry| refname(entry.name)).collect();
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by(|&a, &b| {
            versioncmp(&refnames[a], &refnames[b], &self.suffixes)
                .then_with(|| refnames[a].cmp(&refnames[b]))
        });
        let mut ranks = vec![0; entries.len()];
        for (rank, index) in order.into_iter().enumerate() {
            ranks[index] = u32::try_from(rank).unwrap_or(u32::MAX);
        }
        ranks
    }
}

fn multivar(config: &git2::Config, name: &str) -> Vec<String> {
    let mut values = Vec::new();
    if let Ok(entries) = config.multivar(name, None) {
        entries
            .for_each(|entry| {
                if let Ok(value) = entry.value() {
                    values.push(value.to_string());
                }
            })
            .ok();
    }
    values
}

fn parse_key(value: &str) -> Option<SortKey> {
    let (reverse, rest) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    let field = match rest {
        "refname" => Field::Refname,
        "v:refname" | "version:refname" => Field::Version,
        "creatordate" => Field::CreatorDate,
        "taggerdate" => Field::TaggerDate,
        _ => return None,
    };
    Some(SortKey { field, reverse })
}

/// ref-filter compares and version-sorts the full refname.
fn refname(name: &str) -> Vec<u8> {
    format!("refs/tags/{name}").into_bytes()
}

/// A missing date counts as 0, as in ref-filter.
fn date(timestamp: Option<i64>) -> i64 {
    timestamp.unwrap_or(0)
}

const S_N: usize = 0;
const S_I: usize = 3;
const S_F: usize = 6;
const S_Z: usize = 9;
const CMP: i8 = 2;
const LEN: i8 = 3;

const NEXT_STATE: [usize; 12] = [
    S_N, S_I, S_Z, // S_N
    S_N, S_I, S_I, // S_I
    S_N, S_F, S_F, // S_F
    S_N, S_F, S_Z, // S_Z
];

#[rustfmt::skip]
const RESULT_TYPE: [i8; 36] = [
    // x/x  x/d  x/0  d/x  d/d  d/0  0/x  0/d  0/0
    CMP, CMP, CMP, CMP, LEN, CMP, CMP, CMP, CMP, // S_N
    CMP, -1,  -1,  1,   LEN, LEN, 1,   LEN, LEN, // S_I
    CMP, CMP, CMP, CMP, CMP, CMP, CMP, CMP, CMP, // S_F
    CMP, 1,   1,   -1,  CMP, CMP, -1,  CMP, CMP, // S_Z
];

/// 0 for a non-digit, 1 for a digit, 2 for `0`: the column of the state tables.
fn class(c: u8) -> usize {
    usize::from(c == b'0') + usize::from(c.is_ascii_digit())
}

/// The byte at `index`, 0 past the end like C's terminating NUL.
fn at(text: &[u8], index: usize) -> u8 {
    text.get(index).copied().unwrap_or(0)
}

/// git's `versioncmp` (versioncmp.c): runs of digits compare as numbers, and a configured
/// pre-release suffix sorts before the release.
fn versioncmp(s1: &[u8], s2: &[u8], suffixes: &[Vec<u8>]) -> Ordering {
    // C walks both strings to their first difference or their common NUL; a bounded search keeps
    // a broken `at` or index from looping forever.
    let end = s1.len().max(s2.len());
    let Some(index) = (0..end).find(|&i| at(s1, i) != at(s2, i)) else {
        return Ordering::Equal;
    };
    let mut state = S_N + class(at(s1, 0));
    for i in 1..=index {
        state = NEXT_STATE[state] + class(at(s1, i));
    }
    let c1 = at(s1, index);
    let c2 = at(s2, index);
    let diff = i32::from(c1) - i32::from(c2);
    if !suffixes.is_empty() {
        if let Some(swapped) = swap_prereleases(s1, s2, index, suffixes) {
            return swapped.cmp(&0);
        }
    }
    match RESULT_TYPE[state * 3 + class(c2)] {
        CMP => diff.cmp(&0),
        LEN => {
            let mut p1 = index + 1;
            let mut p2 = index + 1;
            loop {
                let d1 = at(s1, p1);
                p1 += 1;
                if !d1.is_ascii_digit() {
                    break;
                }
                let d2 = at(s2, p2);
                p2 += 1;
                if !d2.is_ascii_digit() {
                    return Ordering::Greater;
                }
            }
            if at(s2, p2).is_ascii_digit() {
                Ordering::Less
            } else {
                diff.cmp(&0)
            }
        }
        result => result.cmp(&0),
    }
}

struct SuffixMatch {
    conf_pos: Option<usize>,
    start: usize,
    len: Option<usize>,
}

/// A better match starts earlier, or at the same offset and is longer.
fn find_better_matching_suffix(
    tag: &[u8],
    suffix: &[u8],
    start: usize,
    conf_pos: usize,
    found: &mut SuffixMatch,
) {
    let end = match found.len {
        Some(len) if len >= suffix.len() => found.start.checked_sub(1),
        _ => Some(found.start),
    };
    let Some(end) = end else {
        return;
    };
    for offset in start..=end {
        if tag
            .get(offset..)
            .is_some_and(|rest| rest.starts_with(suffix))
        {
            *found = SuffixMatch {
                conf_pos: Some(conf_pos),
                start: offset,
                len: Some(suffix.len()),
            };
            break;
        }
    }
}

/// `Some(diff)` when a suffix around offset `off` (the first differing byte) decides the
/// order: a tag with a suffix sorts first, and two different suffixes by their config order.
fn swap_prereleases(s1: &[u8], s2: &[u8], off: usize, suffixes: &[Vec<u8>]) -> Option<i64> {
    let fresh = || SuffixMatch {
        conf_pos: None,
        start: off,
        len: None,
    };
    let mut match1 = fresh();
    let mut match2 = fresh();
    for (conf_pos, suffix) in suffixes.iter().enumerate() {
        let start = off.saturating_sub(suffix.len());
        find_better_matching_suffix(s1, suffix, start, conf_pos, &mut match1);
        find_better_matching_suffix(s2, suffix, start, conf_pos, &mut match2);
    }
    match (match1.conf_pos, match2.conf_pos) {
        (None, None) => None,
        (Some(a), Some(b)) if a == b => None,
        (Some(a), Some(b)) => Some(a as i64 - b as i64),
        (Some(_), None) => Some(-1),
        (None, Some(_)) => Some(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmp(a: &str, b: &str, suffixes: &[&str]) -> Ordering {
        let suffixes: Vec<Vec<u8>> = suffixes.iter().map(|s| s.as_bytes().to_vec()).collect();
        versioncmp(a.as_bytes(), b.as_bytes(), &suffixes)
    }

    #[test]
    fn digit_runs_compare_as_numbers() {
        assert_eq!(cmp("v1.9", "v1.10", &[]), Ordering::Less);
        assert_eq!(cmp("v1.10", "v1.9", &[]), Ordering::Greater);
        assert_eq!(cmp("v1.0", "v1.0", &[]), Ordering::Equal);
        assert_eq!(cmp("a", "b", &[]), Ordering::Less);
        // A leading digit starts in a number already (refnames start with "refs/" instead).
        assert_eq!(cmp("9", "10", &[]), Ordering::Less);
    }

    #[test]
    fn leading_zeros_sort_as_fractions_before_integers() {
        assert_eq!(cmp("v1.02", "v1.1", &[]), Ordering::Less);
        assert_eq!(cmp("v1.1", "v1.02", &[]), Ordering::Greater);
        assert_eq!(cmp("v1.002", "v1.01", &[]), Ordering::Less);
        assert_eq!(cmp("1.0", "1.00", &[]), Ordering::Greater);
    }

    #[test]
    fn a_suffix_sorts_the_pre_release_first() {
        assert_eq!(cmp("v2.0-rc1", "v2.0", &["-rc"]), Ordering::Less);
        assert_eq!(cmp("v2.0", "v2.0-rc1", &["-rc"]), Ordering::Greater);
        assert_eq!(cmp("v2.0-rc1", "v2.0-rc2", &["-rc"]), Ordering::Less);
        assert_eq!(
            cmp("v2.0-beta", "v2.0-rc", &["-rc", "-beta"]),
            Ordering::Greater
        );
        assert_eq!(
            cmp("v2.0-rc", "v2.0-beta", &["-rc", "-beta"]),
            Ordering::Less
        );
        assert_eq!(cmp("v2.0-rc1", "v2.0", &[]), Ordering::Greater);
    }

    #[test]
    fn parses_only_the_followed_keys() {
        assert_eq!(
            parse_key("-v:refname"),
            Some(SortKey {
                field: Field::Version,
                reverse: true,
            })
        );
        assert_eq!(
            parse_key("taggerdate"),
            Some(SortKey {
                field: Field::TaggerDate,
                reverse: false,
            })
        );
        assert_eq!(parse_key("objectsize"), None);
        assert_eq!(parse_key("--refname"), None);
        assert_eq!(parse_key("v:-refname"), None);
    }
}
