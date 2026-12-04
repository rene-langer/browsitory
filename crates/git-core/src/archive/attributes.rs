//! `export-ignore` as `git archive` reads it (`attr.c`): from the `.gitattributes` files of the
//! exported commit (never the work tree's or the index's), `$GIT_DIR/info/attributes` and the
//! global attributes file. Attribute macros (`[attr]`) and the system file aren't read.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::wildmatch::{is_glob_special, wildmatch, Flags};

/// git's `ATTR_MAX_LINE_LENGTH`: longer lines are skipped.
const MAX_LINE: usize = 2048;
/// git's `ATTR_MAX_FILE_SIZE`: larger attribute files are skipped.
const MAX_FILE: usize = 100 * 1024 * 1024;

const ATTRIBUTE: &[u8] = b"export-ignore";

/// One pattern line that names `export-ignore`.
struct Rule {
    text: Vec<u8>,
    /// A trailing `/`: it matches folders only.
    folder_only: bool,
    /// No `/` in the pattern: it matches a path's last name, at any depth.
    basename: bool,
    /// The length of the part before the first glob character.
    literal: usize,
    /// `export-ignore` set; unset (`-`), unspecified (`!`) or given a value is not.
    ignored: bool,
}

/// One attributes file's rules, and the folder it applies below (`""`: everywhere).
pub(super) struct File {
    base: Vec<u8>,
    rules: Vec<Rule>,
}

impl File {
    pub(super) fn parse(base: &[u8], bytes: &[u8]) -> Self {
        let rules = if bytes.len() > MAX_FILE {
            Vec::new()
        } else {
            let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            bytes
                .split(|byte| *byte == b'\n')
                .filter(|line| line.len() <= MAX_LINE)
                .filter_map(Rule::parse)
                .collect()
        };
        Self {
            base: base.to_vec(),
            rules,
        }
    }

    fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

/// git's `unquote_c_style` on a pattern starting with `"`: the unquoted pattern and the rest of
/// the line, or `None` when the quoting is broken (git then skips the line).
fn unquote(line: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let mut out = Vec::new();
    let mut bytes = line.get(1..)?.iter();
    let octal = |byte: Option<u8>| {
        byte.filter(|byte| (b'0'..=b'7').contains(byte))
            .map(|byte| byte - b'0')
    };
    loop {
        match *bytes.next()? {
            b'"' => return Some((out, bytes.as_slice())),
            b'\\' => {
                let escaped = *bytes.next()?;
                let value = match escaped {
                    b'a' => 0x07,
                    b'b' => 0x08,
                    b'f' => 0x0c,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'v' => 0x0b,
                    b'\\' | b'"' => escaped,
                    b'0'..=b'3' => {
                        let (high, low) =
                            (octal(bytes.next().copied())?, octal(bytes.next().copied())?);
                        ((escaped - b'0') << 6) | (high << 3) | low
                    }
                    _ => return None,
                };
                out.push(value);
            }
            byte => out.push(byte),
        }
    }
}

impl Rule {
    /// git's `parse_attr_line`, keeping only a line that names `export-ignore`.
    fn parse(line: &[u8]) -> Option<Self> {
        let start = line.iter().position(|byte| !is_space(*byte))?;
        let line = &line[start..];
        if line[0] == b'#' {
            return None;
        }
        let (pattern, rest) = if line[0] == b'"' {
            unquote(line)?
        } else {
            let end = line
                .iter()
                .position(|byte| is_space(*byte))
                .unwrap_or(line.len());
            (line[..end].to_vec(), &line[end..])
        };
        // Macro definitions, and negative patterns, which git refuses in attributes files.
        if pattern.starts_with(b"[attr]") || pattern.starts_with(b"!") {
            return None;
        }
        // The last mention on the line wins, as git applies a line's attributes in order.
        let ignored = rest
            .split(|byte| is_space(*byte))
            .filter(|token| !token.is_empty())
            .rev()
            .find_map(|token| match token {
                ATTRIBUTE => Some(true),
                [b'-' | b'!', name @ ..] if name == ATTRIBUTE => Some(false),
                _ if token.starts_with(ATTRIBUTE) && token.get(ATTRIBUTE.len()) == Some(&b'=') => {
                    Some(false)
                }
                _ => None,
            })?;
        let (folder_only, text) = match pattern.strip_suffix(b"/") {
            Some(text) => (true, text.to_vec()),
            None => (false, pattern.clone()),
        };
        let literal = pattern
            .iter()
            .position(|byte| is_glob_special(*byte))
            .unwrap_or(pattern.len())
            .min(text.len());
        Some(Self {
            basename: !text.contains(&b'/'),
            folder_only,
            literal,
            text,
            ignored,
        })
    }
}

/// The attribute files that apply to an export, lowest priority first: the global file, the
/// commit's `.gitattributes` from the top down (pushed and popped as the walk enters and leaves
/// folders), then `info/attributes`.
pub(super) struct ExportIgnore {
    global: File,
    tree: Vec<File>,
    info: File,
    ignore_case: bool,
}

impl ExportIgnore {
    pub(super) fn read(repo: &git2::Repository) -> Self {
        let config = repo.config().ok();
        let ignore_case = config
            .as_ref()
            .and_then(|config| config.get_bool("core.ignorecase").ok())
            .unwrap_or(false);
        let attributes_file = config
            .as_ref()
            .and_then(|config| config.get_path("core.attributesfile").ok());
        let global = global_file(attributes_file, &|name| std::env::var_os(name))
            .and_then(|path| std::fs::read(path).ok())
            .map(|bytes| File::parse(b"", &bytes));
        let info = std::fs::read(repo.commondir().join("info").join("attributes"))
            .ok()
            .map(|bytes| File::parse(b"", &bytes));
        let empty = || File::parse(b"", b"");
        Self {
            global: global.unwrap_or_else(empty),
            tree: Vec::new(),
            info: info.unwrap_or_else(empty),
            ignore_case,
        }
    }

    /// Adds the `.gitattributes` of the folder the walk enters (`base`: its path, `""` at the
    /// top). Returns whether one was added, for [`Self::pop`].
    pub(super) fn push(&mut self, base: &[u8], bytes: Option<&[u8]>) -> bool {
        let Some(bytes) = bytes else {
            return false;
        };
        let file = File::parse(base, bytes);
        if file.is_empty() {
            return false;
        }
        self.tree.push(file);
        true
    }

    pub(super) fn pop(&mut self, pushed: bool) {
        if pushed {
            self.tree.pop();
        }
    }

    /// Whether `path` (`/`-separated, from the top of the commit) is left out. A file's rules
    /// count only below its folder.
    pub(super) fn ignores(&self, path: &[u8], folder: bool) -> bool {
        let name = path
            .iter()
            .rposition(|byte| *byte == b'/')
            .map_or(0, |slash| slash + 1);
        std::iter::once(&self.info)
            .chain(self.tree.iter().rev())
            .chain(std::iter::once(&self.global))
            .find_map(|file| {
                file.rules
                    .iter()
                    .rev()
                    .find(|rule| self.matches(file, rule, path, name, folder))
            })
            .is_some_and(|rule| rule.ignored)
    }

    /// git's `path_matches`: `match_basename` or `match_pathname` below the file's folder.
    fn matches(&self, file: &File, rule: &Rule, path: &[u8], name: usize, folder: bool) -> bool {
        if rule.folder_only && !folder {
            return false;
        }
        let base = &file.base;
        let rest = if base.is_empty() {
            path
        } else if path.len() > base.len()
            && path[base.len()] == b'/'
            && self.same(&path[..base.len()], base)
        {
            &path[base.len() + 1..]
        } else {
            return false;
        };
        if rule.basename {
            return self.matches_name(rule, &path[name..]);
        }
        let (text, literal) = match rule.text.strip_prefix(b"/") {
            Some(text) => (text, rule.literal.saturating_sub(1)),
            None => (&rule.text[..], rule.literal),
        };
        if literal > rest.len() || !self.same(&text[..literal], &rest[..literal]) {
            return false;
        }
        if literal == text.len() {
            return literal == rest.len();
        }
        // The literal part's last byte stays, so a `**` right after it knows it doesn't start a
        // folder name (as in `sparse.rs`).
        let keep = literal.saturating_sub(1);
        wildmatch(&text[keep..], &rest[keep..], self.flags(true))
    }

    /// git's `match_basename`.
    fn matches_name(&self, rule: &Rule, name: &[u8]) -> bool {
        if rule.literal == rule.text.len() {
            self.same(&rule.text, name)
        } else {
            wildmatch(&rule.text, name, self.flags(false))
        }
    }

    fn same(&self, a: &[u8], b: &[u8]) -> bool {
        if self.ignore_case {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    }

    fn flags(&self, pathname: bool) -> Flags {
        Flags {
            pathname,
            casefold: self.ignore_case,
        }
    }
}

/// An environment variable's value, as `std::env::var_os` gives it.
type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// `core.attributesFile` (`attributes_file`), else `$XDG_CONFIG_HOME/git/attributes`, else
/// `~/.config/git/attributes`.
fn global_file(attributes_file: Option<PathBuf>, env: Env) -> Option<PathBuf> {
    if attributes_file.is_some() {
        return attributes_file;
    }
    let xdg = env("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home(env).map(|home| home.join(".config")))?;
    Some(xdg.join("git").join("attributes"))
}

fn home(env: Env) -> Option<PathBuf> {
    env("HOME")
        .filter(|value| !value.is_empty())
        .or_else(|| env("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignore(files: &[(&str, &str)]) -> ExportIgnore {
        let mut ignore = ExportIgnore {
            global: File::parse(b"", b""),
            tree: Vec::new(),
            info: File::parse(b"", b""),
            ignore_case: false,
        };
        for (base, text) in files {
            ignore.push(base.as_bytes(), Some(text.as_bytes()));
        }
        ignore
    }

    #[test]
    fn reads_set_unset_unspecified_and_valued_mentions() {
        let rules = ignore(&[(
            "",
            "a export-ignore\nb -export-ignore\nc !export-ignore\nd export-ignore=yes\n\
             e export-ignore -export-ignore\nf -export-ignore export-ignore\n",
        )]);
        let ignored: Vec<bool> = ["a", "b", "c", "d", "e", "f"]
            .iter()
            .map(|path| rules.ignores(path.as_bytes(), false))
            .collect();
        assert_eq!(ignored, [true, false, false, false, false, true]);
    }

    #[test]
    fn skips_comments_macros_negative_patterns_and_long_lines() {
        let long = format!("{} export-ignore\n", "x".repeat(MAX_LINE));
        let text = format!(
            "  # a export-ignore\n[attr]b export-ignore\n!c export-ignore\n{long}  \td export-ignore\n"
        );
        let rules = ignore(&[("", &text)]);
        assert!(!rules.ignores(b"# a", false));
        assert!(!rules.ignores(b"[attr]b", false));
        assert!(!rules.ignores(b"c", false));
        assert!(!rules.ignores("x".repeat(MAX_LINE).as_bytes(), false));
        assert!(rules.ignores(b"d", false));
    }

    #[test]
    fn unquotes_c_style_patterns() {
        let rules = ignore(&[(
            "",
            "\"a b\\t\\\"c\\303\\274\" export-ignore\n\"broken export-ignore\n",
        )]);
        assert!(rules.ignores("a b\t\"c\u{fc}".as_bytes(), false));
        assert!(!rules.ignores(b"\"broken", false));
    }

    #[test]
    fn a_deeper_file_and_a_later_line_win() {
        let rules = ignore(&[
            ("", "*.txt export-ignore\nkeep.txt -export-ignore\n"),
            ("src", "*.txt -export-ignore\n"),
        ]);
        assert!(rules.ignores(b"a.txt", false));
        assert!(!rules.ignores(b"keep.txt", false));
        assert!(!rules.ignores(b"src/a.txt", false));
        assert!(rules.ignores(b"other/a.txt", false));
    }

    #[test]
    fn path_patterns_are_relative_to_their_files_folder() {
        let rules = ignore(&[(
            "src",
            "gen/*.rs export-ignore\n/top export-ignore\n**/deep export-ignore\n",
        )]);
        assert!(rules.ignores(b"src/gen/a.rs", false));
        assert!(!rules.ignores(b"src/gen/sub/a.rs", false));
        assert!(!rules.ignores(b"gen/a.rs", false));
        assert!(rules.ignores(b"src/top", false));
        assert!(!rules.ignores(b"src/x/top", false));
        assert!(rules.ignores(b"src/deep", false));
        assert!(rules.ignores(b"src/a/b/deep", false));
        assert!(!rules.ignores(b"srcdeep", false));
    }

    #[test]
    fn a_trailing_slash_matches_folders_only() {
        let rules = ignore(&[("", "out/ export-ignore\n")]);
        assert!(rules.ignores(b"out", true));
        assert!(rules.ignores(b"a/out", true));
        assert!(!rules.ignores(b"out", false));
    }

    #[test]
    fn ignore_case_folds_names_and_folders() {
        let mut rules = ignore(&[("Src", "*.LOG export-ignore\n/Gen export-ignore\n")]);
        assert!(!rules.ignores(b"src/x.log", false));
        rules.ignore_case = true;
        assert!(rules.ignores(b"src/x.log", false));
        assert!(rules.ignores(b"SRC/gen", true));
    }

    #[test]
    fn info_attributes_beat_the_tree_and_the_tree_beats_the_global_file() {
        let mut rules = ignore(&[("", "a -export-ignore\nb export-ignore\n")]);
        rules.global = File::parse(b"", b"a export-ignore\nc export-ignore\n");
        rules.info = File::parse(b"", b"b -export-ignore\n");
        assert!(!rules.ignores(b"a", false));
        assert!(!rules.ignores(b"b", false));
        assert!(rules.ignores(b"c", false));
    }

    #[test]
    fn unquotes_every_escape_git_knows() {
        let rules = ignore(&[(
            "",
            "\"a\\ab\\bc\\fd\\ne\\rf\\tg\\vh\\\"j\\101\" export-ignore\n\"bad\\q\" export-ignore\n\
             \"short\\10\" export-ignore\n\"high\\8\" export-ignore\n",
        )]);
        assert!(rules.ignores(b"a\x07b\x08c\x0cd\ne\rf\tg\x0bh\"jA", false));
        assert!(!rules.ignores(b"badq", false));
        assert!(!rules.ignores(b"short\x08", false));
    }

    #[test]
    fn other_attributes_and_longer_names_on_the_line_dont_count() {
        let rules = ignore(&[(
            "",
            "a export-ignore -text\nb export-ignore text\nc export-ignore !diff\n\
             d export-ignore export-ignore=yes\ne export-ignore export-ignored\n\
             f export-ignore -export-ignored\n",
        )]);
        let ignored: Vec<bool> = ["a", "b", "c", "d", "e", "f"]
            .iter()
            .map(|path| rules.ignores(path.as_bytes(), false))
            .collect();
        assert_eq!(ignored, [true, true, true, false, true, true]);
    }

    #[test]
    fn a_skipped_macro_or_negative_line_matches_nothing() {
        let rules = ignore(&[("", "[attr]b export-ignore\n!c export-ignore\n")]);
        for path in ["ab", "tb", "rb", "!c", "c"] {
            assert!(!rules.ignores(path.as_bytes(), false), "{path}");
        }
    }

    #[test]
    fn a_files_rules_dont_reach_its_own_folder_or_a_longer_name() {
        let rules = ignore(&[("src", "src export-ignore\n*.txt export-ignore\n")]);
        assert!(!rules.ignores(b"src", true));
        assert!(!rules.ignores(b"srcx/a.txt", false));
        assert!(!rules.ignores(b"other/src/a.txt", false));
        assert!(rules.ignores(b"src/a.txt", false));
        assert!(rules.ignores(b"src/x/src", false));
    }

    #[test]
    fn the_global_file_is_core_attributes_file_else_xdg_else_home() {
        let root = std::env::temp_dir();
        let path = |name: &str| root.join(name).to_string_lossy().into_owned();
        let env = |pairs: Vec<(&'static str, String)>| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        let in_git = |base: PathBuf| Some(base.join("git").join("attributes"));
        let set = root.join("my-attributes");
        assert_eq!(
            global_file(
                Some(set.clone()),
                &env(vec![("XDG_CONFIG_HOME", path("xdg"))])
            ),
            Some(set)
        );
        assert_eq!(
            global_file(
                None,
                &env(vec![("XDG_CONFIG_HOME", path("xdg")), ("HOME", path("me"))])
            ),
            in_git(root.join("xdg"))
        );
        let home_config = in_git(root.join("me").join(".config"));
        assert_eq!(
            global_file(
                None,
                &env(vec![
                    ("XDG_CONFIG_HOME", String::new()),
                    ("HOME", path("me"))
                ])
            ),
            home_config
        );
        assert_eq!(
            global_file(None, &env(vec![("HOME", path("me"))])),
            home_config
        );
        assert_eq!(
            global_file(
                None,
                &env(vec![
                    ("HOME", String::new()),
                    ("USERPROFILE", path("profile"))
                ])
            ),
            in_git(root.join("profile").join(".config"))
        );
        assert_eq!(
            global_file(None, &env(vec![("HOME", "relative".to_string())])),
            None
        );
        assert_eq!(global_file(None, &env(vec![])), None);
    }
}
