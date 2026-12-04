//! `export-ignore` as `git archive` reads it (`attr.c`): from the `.gitattributes` files of the
//! exported commit (never the work tree's or the index's), `$GIT_DIR/info/attributes` and the
//! global attributes file. Attribute macros (`[attr]`) and the system file aren't read.

use std::path::{Path, PathBuf};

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
    let mut at = 1;
    loop {
        let byte = *line.get(at)?;
        at += 1;
        match byte {
            b'"' => return Some((out, &line[at..])),
            b'\\' => {
                let escaped = *line.get(at)?;
                at += 1;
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
                        let digits = line.get(at..at + 2)?;
                        if !digits.iter().all(|digit| (b'0'..=b'7').contains(digit)) {
                            return None;
                        }
                        at += 2;
                        ((escaped - b'0') << 6) | ((digits[0] - b'0') << 3) | (digits[1] - b'0')
                    }
                    _ => return None,
                };
                out.push(value);
            }
            _ => out.push(byte),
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
        let global = global_file(config.as_ref())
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

    /// Whether `path` (`/`-separated, from the top of the commit) is left out. Only the files
    /// of its folder and above count, which the walk guarantees for the pushed ones.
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
        if rule.basename {
            return self.matches_name(rule, &path[name..]);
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

/// `core.attributesFile`, else `$XDG_CONFIG_HOME/git/attributes` (`~/.config/git/attributes`).
fn global_file(config: Option<&git2::Config>) -> Option<PathBuf> {
    if let Some(path) = config.and_then(|config| config.get_path("core.attributesfile").ok()) {
        return Some(path);
    }
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|home| home.join(".config")))?;
    Some(xdg.join("git").join("attributes"))
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .filter(|path| Path::new(path).is_absolute())
}
