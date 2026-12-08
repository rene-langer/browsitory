//! Author and committer identities as git shows them, mapped by `.mailmap` (#1275).
//!
//! git reads, in this order, later entries replacing earlier ones: the work tree's `.mailmap`
//! (not when it is a symbolic link, git 2.32 on), the blob `mailmap.blob` names (`HEAD:.mailmap`
//! in a bare repository unless set), and the file `mailmap.file` names. It matches emails and
//! names regardless of ASCII case (`strcasecmp`).
//!
//! libgit2 has a mailmap too, but it matches case-sensitively, can't map a signature whose name
//! is empty or holds `<`/`>`, and isn't `Send`, so the worker couldn't keep it between reads.
//! This one follows git's `mailmap.c` (`read_mailmap_line`, `add_mapping`, `map_user`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use git2::{Commit, Repository, Signature};

/// What one entry puts in place of a matched identity; `None` keeps that part.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Replacement {
    name: Option<String>,
    email: Option<String>,
}

/// The entries for one email: the one without a name, and those for a name (keys lowercased).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct EmailEntry {
    any_name: Replacement,
    by_name: HashMap<String, Replacement>,
}

/// The mailmap read from [`Sources`] (keys lowercased).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Mailmap {
    entries: HashMap<String, EmailEntry>,
}

/// The text of the work tree's `.mailmap`, of `mailmap.blob` and of `mailmap.file`, in the order
/// git reads them; `None` where there is none. Equal sources make an equal [`Mailmap`].
pub(crate) type Sources = [Option<Vec<u8>>; 3];

impl Mailmap {
    /// The mailmap of `repo` as it is now.
    pub(crate) fn load(repo: &Repository) -> Self {
        Self::parse(&sources(repo))
    }

    pub(crate) fn parse(sources: &Sources) -> Self {
        let mut map = Self::default();
        for text in sources.iter().flatten() {
            for line in crate::message_text::text(text).split('\n') {
                map.read_line(line);
            }
        }
        map
    }

    /// git's `read_mailmap_line`.
    fn read_line(&mut self, line: &str) {
        if line.starts_with('#') {
            return;
        }
        let Some((new_name, new_email, rest)) = name_and_email(line, false) else {
            return;
        };
        // Text after the first identity that holds no second one is ignored, as git does (a
        // `\r` of a CRLF line too).
        let (old_name, old_email) = match rest.and_then(|rest| name_and_email(rest, true)) {
            Some((name, email, _)) => (name, Some(email)),
            None => (None, None),
        };
        self.add(new_name, new_email, old_name, old_email);
    }

    /// git's `add_mapping`.
    fn add(
        &mut self,
        new_name: Option<&str>,
        new_email: &str,
        old_name: Option<&str>,
        old_email: Option<&str>,
    ) {
        let (old_email, new_email) = match old_email {
            Some(old_email) => (old_email, Some(new_email)),
            None => (new_email, None),
        };
        let entry = self
            .entries
            .entry(old_email.to_ascii_lowercase())
            .or_default();
        match old_name {
            None => {
                if let Some(name) = new_name {
                    entry.any_name.name = Some(name.to_string());
                }
                if let Some(email) = new_email {
                    entry.any_name.email = Some(email.to_string());
                }
            }
            Some(old_name) => {
                entry.by_name.insert(
                    old_name.to_ascii_lowercase(),
                    Replacement {
                        name: new_name.map(str::to_string),
                        email: new_email.map(str::to_string),
                    },
                );
            }
        }
    }

    /// `name` and `email` mapped (git's `map_user`).
    pub(crate) fn resolve(&self, name: String, email: String) -> (String, String) {
        let Some(entry) = self.entries.get(&email.to_ascii_lowercase()) else {
            return (name, email);
        };
        let replacement = entry
            .by_name
            .get(&name.to_ascii_lowercase())
            .unwrap_or(&entry.any_name);
        (
            replacement.name.clone().unwrap_or(name),
            replacement.email.clone().unwrap_or(email),
        )
    }

    /// The name and email of `signature`, `commit`'s author or committer, as `git log` shows
    /// them (`%aN`, `%aE`).
    pub(crate) fn identity(
        &self,
        commit: &Commit<'_>,
        signature: &Signature<'_>,
    ) -> (String, String) {
        self.resolve(
            crate::message_text::name(commit, signature),
            crate::message_text::email(commit, signature),
        )
    }
}

/// git's `parse_name_and_email`: the name before the first `<` (trimmed, `None` when empty),
/// the email up to the next `>`, and what follows it (`None` when nothing does).
fn name_and_email(
    text: &str,
    allow_empty_email: bool,
) -> Option<(Option<&str>, &str, Option<&str>)> {
    let left = text.find('<')?;
    let right = left + 1 + text[left + 1..].find('>')?;
    let email = &text[left + 1..right];
    if email.is_empty() && !allow_empty_email {
        return None;
    }
    let name = text[..left].trim_matches(is_c_space);
    let rest = &text[right + 1..];
    Some((
        (!name.is_empty()).then_some(name),
        email,
        (!rest.is_empty()).then_some(rest),
    ))
}

/// C's `isspace` in the C locale, which git's parser uses.
fn is_c_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

/// The mailmap texts of `repo`, as git finds them (see the module docs).
pub(crate) fn sources(repo: &Repository) -> Sources {
    let config = crate::remote_url_includes::config(repo)
        .and_then(|mut config| config.snapshot())
        .ok();
    let blob = config
        .as_ref()
        .and_then(|config| config.get_string("mailmap.blob").ok())
        .or_else(|| repo.is_bare().then(|| "HEAD:.mailmap".to_string()));
    let file = config
        .as_ref()
        .and_then(|config| config.get_path("mailmap.file").ok());
    let work_tree = repo
        .workdir()
        .and_then(|workdir| read_unless_link(&workdir.join(".mailmap")));
    [
        work_tree,
        blob.and_then(|spec| read_blob(repo, &spec)),
        file.and_then(|path| std::fs::read(relative_to_top(repo, path)).ok()),
    ]
}

/// git reads the work tree's `.mailmap` with `O_NOFOLLOW`.
fn read_unless_link(path: &Path) -> Option<Vec<u8>> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if metadata.file_type().is_symlink() {
        return None;
    }
    std::fs::read(path).ok()
}

/// git reads only a blob there; anything else (a tree, a tag) is an error it reports and skips.
fn read_blob(repo: &Repository, spec: &str) -> Option<Vec<u8>> {
    let object = repo.revparse_single(spec).ok()?;
    let blob = object.into_blob().ok()?;
    Some(blob.content().to_vec())
}

/// git runs at the top of the work tree, so a relative `mailmap.file` is read from there (from
/// the git folder in a bare repository); an absolute one replaces the folder in `join`.
fn relative_to_top(repo: &Repository, path: PathBuf) -> PathBuf {
    repo.workdir().unwrap_or_else(|| repo.path()).join(path)
}
