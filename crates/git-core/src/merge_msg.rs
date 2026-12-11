//! The text git leaves in `MERGE_MSG` for the commit that concludes a merge, cherry-pick, revert
//! or rebase step: a merge's message as `git fmt-merge-msg` writes it (#1401), and the list of
//! the conflicts after any of them (`append_conflicts_hint`, #1384).

use git2::Repository;

/// git's `DEFAULT_MERGE_LOG_LEN`: how many subjects `merge.log=true` lists.
const DEFAULT_MERGE_LOG_LEN: usize = 20;

/// What a merge merges, named as git names it.
enum Source {
    /// A local branch: `branch 'x'`.
    Branch(String),
    /// A remote-tracking branch by its short name: `remote-tracking branch 'origin/x'`.
    RemoteTracking(String),
    /// What `git pull` merges, as its `FETCH_HEAD` names it: `branch 'x' of <url>`.
    Pulled { branch: String, url: String },
    /// A tag by its name, as `git merge <name>` names it (#1393): `tag 'v1'`.
    Tag(String),
    /// A commit by the id it was given (#1393): `commit '<id>'`.
    Commit(String),
}

impl Source {
    /// `target` as `merge::start_merge` takes it: a local branch name, a full ref or a commit id.
    fn of(repo: &Repository, target: &str, pull: bool) -> Self {
        // A pull's upstream no refspec maps (#1413): named as `FETCH_HEAD` names it.
        if target == crate::remote::FETCH_HEAD {
            if let Some((Some(name), url, _)) = crate::remote::fetch_head_merge(repo, None) {
                if let Some(branch) = name.strip_prefix("refs/heads/") {
                    let url = fetch_head_url(&url);
                    return Source::Pulled {
                        branch: branch.to_string(),
                        url,
                    };
                }
            }
        }
        if let Some(short) = target.strip_prefix("refs/remotes/") {
            if pull {
                if let Some((branch, url)) = pulled_branch(repo, target) {
                    return Source::Pulled { branch, url };
                }
            }
            return Source::RemoteTracking(short.to_string());
        }
        if let Some(name) = target.strip_prefix("refs/tags/") {
            return Source::Tag(name.to_string());
        }
        // A full id that is also a branch's name merges the commit but is named as the branch,
        // as git names it.
        let is_branch = target.starts_with("refs/")
            || repo.find_reference(&format!("refs/heads/{target}")).is_ok();
        if !is_branch && crate::merge::is_full_object_id(target) {
            return Source::Commit(target.to_string());
        }
        Source::Branch(
            target
                .strip_prefix("refs/heads/")
                .unwrap_or(target)
                .to_string(),
        )
    }

    /// The merge commit's subject without ` into <branch>`.
    fn title(&self) -> String {
        match self {
            Source::Branch(name) => format!("Merge branch '{name}'"),
            Source::RemoteTracking(name) => format!("Merge remote-tracking branch '{name}'"),
            Source::Pulled { branch, url } => format!("Merge branch '{branch}' of {url}"),
            Source::Tag(name) => format!("Merge tag '{name}'"),
            Source::Commit(id) => format!("Merge commit '{id}'"),
        }
    }

    /// The name `merge.log`'s list goes under.
    fn log_name(&self) -> String {
        match self {
            Source::Branch(name) | Source::RemoteTracking(name) => name.clone(),
            Source::Pulled { branch, url } => format!("'{branch}' of {url}"),
            Source::Tag(name) => format!("tag '{name}'"),
            Source::Commit(id) => format!("commit '{id}'"),
        }
    }
}

/// The message of the annotated tag `refs/tags/<name>` as `git fmt-merge-msg` adds it under the
/// title (`fmt_merge_msg_sigs`): the tag's body up to its signature, ending in a newline; `None`
/// for a lightweight tag or an empty body. git's verdict on the signature, which it adds as
/// comment lines the commit drops, is left out.
fn tag_body(repo: &Repository, name: &str) -> Option<String> {
    let target = repo
        .find_reference(&format!("refs/tags/{name}"))
        .ok()?
        .target()?;
    let odb = repo.odb().ok()?;
    let object = odb.read(target).ok()?;
    if object.kind() != git2::ObjectType::Tag {
        return None;
    }
    let raw = object.data();
    let raw = &raw[..signature_start(raw)];
    let body = raw.windows(2).position(|pair| pair == b"\n\n")? + 2;
    let mut text = String::from_utf8_lossy(&raw[body..]).into_owned();
    if text.is_empty() {
        return None;
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Some(text)
}

/// Where the signature of a signed tag object starts (git's `parse_signed_buffer`): the last
/// line that opens one, else the end.
fn signature_start(raw: &[u8]) -> usize {
    const STARTS: [&[u8]; 4] = [
        b"-----BEGIN PGP SIGNATURE-----",
        b"-----BEGIN PGP MESSAGE-----",
        b"-----BEGIN SIGNED MESSAGE-----",
        b"-----BEGIN SSH SIGNATURE-----",
    ];
    let mut found = raw.len();
    let mut offset = 0;
    for line in raw.split_inclusive(|&byte| byte == b'\n') {
        if STARTS.iter().any(|start| line.starts_with(start)) {
            found = offset;
        }
        offset += line.len();
    }
    found
}

/// The message `git merge --no-commit` (or, with `pull`, `git pull --no-commit`) leaves for the
/// merge of `target` (`their` is its commit) into HEAD, before any list of conflicts: the
/// subject with ` into <branch>` unless `merge.suppressDest` matches the branch (`main` and
/// `master` when unset; `HEAD` when detached), then an annotated tag's message (#1393), then
/// with `merge.log` the merged commits'
/// subjects, newest first, merge commits left out. Without `git merge`'s editor, so no `By`/`Via`
/// comment lines.
pub(crate) fn merge_message(
    repo: &Repository,
    target: &str,
    their: git2::Oid,
    pull: bool,
) -> Result<String, git2::Error> {
    let config = crate::remote_url_includes::config(repo)?.snapshot()?;
    let source = Source::of(repo, target, pull);
    let mut message = source.title();
    let current = current_branch(repo)?;
    if !dest_suppressed(&config, &current) {
        message.push_str(" into ");
        message.push_str(&current);
    }
    message.push('\n');
    if let Source::Tag(name) = &source {
        if let Some(body) = tag_body(repo, name) {
            message.push('\n');
            message.push_str(&body);
        }
    }
    if let Some(limit) = merge_log_limit(&config) {
        message.push_str(&shortlog(repo, &source.log_name(), their, limit)?);
    }
    Ok(message)
}

/// HEAD's branch by its short name, `HEAD` when detached (git's `fmt_merge_msg`).
fn current_branch(repo: &Repository) -> Result<String, git2::Error> {
    let head = repo.find_reference("HEAD")?;
    Ok(match head.symbolic_target()? {
        Some(target) => target
            .strip_prefix("refs/heads/")
            .unwrap_or(target)
            .to_string(),
        None => "HEAD".to_string(),
    })
}

/// git's `dest_suppressed`: `merge.suppressDest` values are patterns (`WM_PATHNAME`); an empty
/// one clears those before it; unset means `main` and `master`.
fn dest_suppressed(config: &git2::Config, branch: &str) -> bool {
    let mut patterns: Option<Vec<String>> = None;
    if let Ok(entries) = config.multivar("merge.suppressdest", None) {
        let _ = entries.for_each(|entry| {
            let value = entry.value().unwrap_or_default();
            let list = patterns.get_or_insert_with(Vec::new);
            if value.is_empty() {
                list.clear();
            } else {
                list.push(value.to_string());
            }
        });
    }
    let patterns = patterns.unwrap_or_else(|| vec!["main".to_string(), "master".to_string()]);
    let flags = crate::wildmatch::Flags {
        pathname: true,
        casefold: false,
    };
    patterns
        .iter()
        .any(|pattern| crate::wildmatch::wildmatch(pattern.as_bytes(), branch.as_bytes(), flags))
}

/// How many subjects `merge.log` (or its old name `merge.summary`) asks for: a count, or 20 for
/// `true`; `None` when off.
fn merge_log_limit(config: &git2::Config) -> Option<usize> {
    let key = ["merge.log", "merge.summary"]
        .into_iter()
        .find(|key| config.get_entry(key).is_ok())?;
    let limit = match config.get_i64(key) {
        Ok(count) => usize::try_from(count).ok()?,
        Err(_) => match config.get_bool(key) {
            Ok(true) => DEFAULT_MERGE_LOG_LEN,
            _ => return None,
        },
    };
    (limit > 0).then_some(limit)
}

/// git's `shortlog` of `fmt-merge-msg`: the commits of `their` not in HEAD, newest first, merge
/// commits left out; `limit` subjects, then `...`, and the count when there are more.
fn shortlog(
    repo: &Repository,
    name: &str,
    their: git2::Oid,
    limit: usize,
) -> Result<String, git2::Error> {
    let (mut count, mut subjects) = (0usize, Vec::new());
    for commit in newest_first(repo, their)? {
        if commit.parent_count() > 1 {
            continue;
        }
        count += 1;
        if subjects.len() > limit {
            continue;
        }
        let subject = crate::message_text::summary(&commit);
        let subject = subject.trim_start();
        subjects.push(if subject.is_empty() {
            commit.id().to_string()
        } else {
            subject.to_string()
        });
    }
    let mut out = if count > limit {
        format!("\n* {name}: ({count} commits)\n")
    } else {
        format!("\n* {name}:\n")
    };
    for (index, subject) in subjects.iter().enumerate() {
        if index >= limit {
            out.push_str("  ...\n");
        } else {
            out.push_str(&format!("  {subject}\n"));
        }
    }
    Ok(out)
}

/// The commits of `their` not in HEAD in the order git's revision walk gives them: by commit
/// date, newest first, a tie in the order the walk came upon them (libgit2's time sort orders
/// ties differently).
fn newest_first(repo: &Repository, their: git2::Oid) -> Result<Vec<git2::Commit<'_>>, git2::Error> {
    use std::cmp::Reverse;
    let mut walk = repo.revwalk()?;
    walk.push(their)?;
    if let Ok(head) = repo.head().and_then(|head| head.peel_to_commit()) {
        walk.hide(head.id())?;
    }
    let wanted = walk.collect::<Result<std::collections::HashSet<_>, _>>()?;
    let mut queue = std::collections::BinaryHeap::new();
    let mut seen = std::collections::HashSet::new();
    let mut found = 0u64;
    let mut out = Vec::new();
    let mut add =
        |commit: git2::Commit<'_>,
         queue: &mut std::collections::BinaryHeap<(i64, Reverse<u64>, git2::Oid)>| {
            if wanted.contains(&commit.id()) && seen.insert(commit.id()) {
                queue.push((commit.time().seconds(), Reverse(found), commit.id()));
                found += 1;
            }
        };
    add(repo.find_commit(their)?, &mut queue);
    while let Some((_, _, oid)) = queue.pop() {
        let commit = repo.find_commit(oid)?;
        for parent in commit.parents() {
            add(parent, &mut queue);
        }
        out.push(commit);
    }
    Ok(out)
}

/// The remote's branch that `tracking_ref` (a remote-tracking branch) is fetched from, and the
/// remote's URL as `git fetch` writes it into `FETCH_HEAD`.
fn pulled_branch(repo: &Repository, tracking_ref: &str) -> Option<(String, String)> {
    let names = repo.remotes().ok()?;
    for name in names.iter().flatten().flatten() {
        let Ok(remote) = repo.find_remote(name) else {
            continue;
        };
        let Ok(url) = remote.url() else {
            continue;
        };
        for spec in remote.refspecs() {
            if spec.direction() != git2::Direction::Fetch || !spec.dst_matches(tracking_ref) {
                continue;
            }
            let Ok(source) = spec.rtransform(tracking_ref) else {
                continue;
            };
            let source = source.as_str().ok();
            if let Some(branch) = source.and_then(|s| s.strip_prefix("refs/heads/")) {
                return Some((branch.to_string(), fetch_head_url(url)));
            }
        }
    }
    None
}

/// `url` as `git fetch` writes it into `FETCH_HEAD`: without a user name or password
/// (`transport_anonymize_url`), then without trailing slashes and one `.git` after them.
fn fetch_head_url(url: &str) -> String {
    let url = anonymize_url(url);
    let mut end = url.trim_end_matches('/').len();
    // git: `4 < i` for `i` the last kept byte's index.
    if end > 5 && url[..end].ends_with(".git") {
        end -= 4;
    }
    url[..end].to_string()
}

/// git's `transport_anonymize_url`: `scheme://user:pass@host/…` → `scheme://host/…`,
/// `user@host:path` → `host:path`; a local path stays.
fn anonymize_url(url: &str) -> String {
    let Some(at) = url.find('@') else {
        return url.to_string();
    };
    if is_local_path(url) {
        return url.to_string();
    }
    let rest = &url[at + 1..];
    let prefix = match url.find("://") {
        None if !rest.contains(':') => return url.to_string(),
        None => "",
        Some(scheme_end) => {
            let scheme = &url[..scheme_end];
            if !scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
            {
                return url.to_string();
            }
            // An `@` past the first slash is part of the path.
            if url[scheme_end + 3..]
                .find('/')
                .is_some_and(|slash| scheme_end + 3 + slash < at)
            {
                return url.to_string();
            }
            &url[..scheme_end + 3]
        }
    };
    format!("{prefix}{rest}")
}

/// git's `url_is_local_not_ssh`: no `:`, a `/` before the first `:`, or a DOS drive.
fn is_local_path(url: &str) -> bool {
    let Some(colon) = url.find(':') else {
        return true;
    };
    let bytes = url.as_bytes();
    url.find('/').is_some_and(|slash| slash < colon)
        || (colon == 1 && bytes[0].is_ascii_alphabetic())
}

/// The conflicted paths of `index`, in its order, each once (git's `append_conflicts_hint`).
pub(crate) fn conflicted_paths(index: &git2::Index) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for entry in index.iter() {
        if (entry.flags >> 12) & 0x3 == 0 {
            continue;
        }
        let path = String::from_utf8_lossy(&entry.path).into_owned();
        if paths.last() != Some(&path) {
            paths.push(path);
        }
    }
    paths
}

/// `message` with git's list of `files` (conflicted paths) after it, as `git merge`,
/// `git cherry-pick`, `git revert` and `git rebase` write it into `MERGE_MSG`: a blank line,
/// `# Conflicts:` and a `#\t<path>` line each, in the comment character `core.commentChar`
/// sets (`#` for `auto`), after git's scissors line with `commit.cleanup=scissors`. `message`
/// alone when there are none.
pub(crate) fn with_conflicts(repo: &Repository, message: &str, files: &[String]) -> String {
    let mut out = message.to_string();
    if files.is_empty() {
        return out;
    }
    let config = crate::remote_url_includes::config(repo)
        .and_then(|mut config| config.snapshot())
        .ok();
    let comment = config
        .as_ref()
        .and_then(crate::commit::comment_prefix)
        .unwrap_or_else(|| "#".to_string());
    let scissors = config
        .as_ref()
        .is_some_and(|config| config.get_string("commit.cleanup").as_deref() == Ok("scissors"));
    if scissors {
        out.push('\n');
        out.push_str(&crate::commit::cut_line(&comment));
        out.push_str(&format!(
            "{comment} Do not modify or remove the line above.\n"
        ));
        out.push_str(&format!("{comment} Everything below it will be ignored.\n"));
        out.push_str(&comment);
    }
    out.push('\n');
    out.push_str(&format!("{comment} Conflicts:\n"));
    for file in files {
        out.push_str(&format!("{comment}\t{file}\n"));
    }
    out
}

/// Writes `message` with the list of `index`'s conflicts ([`with_conflicts`]) as `MERGE_MSG`.
pub(crate) fn write(repo: &Repository, message: &str, index: &git2::Index) -> std::io::Result<()> {
    let text = with_conflicts(repo, message, &conflicted_paths(index));
    std::fs::write(repo.path().join("MERGE_MSG"), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_loses_its_user_name_and_password_as_git_s_fetch_head_shows_it() {
        assert_eq!(
            fetch_head_url("https://user:secret@example.com/team/repo.git"),
            "https://example.com/team/repo"
        );
        assert_eq!(
            fetch_head_url("ssh://git@example.com:22/team/repo.git/"),
            "ssh://example.com:22/team/repo"
        );
        assert_eq!(
            fetch_head_url("git@example.com:team/repo.git"),
            "example.com:team/repo"
        );
    }

    #[test]
    fn an_at_sign_in_the_path_or_a_local_path_stays() {
        assert_eq!(
            fetch_head_url("https://example.com/~me@home/repo"),
            "https://example.com/~me@home/repo"
        );
        assert_eq!(fetch_head_url("/srv/me@home/repo.git"), "/srv/me@home/repo");
        assert_eq!(fetch_head_url("C:/me@home/repo"), "C:/me@home/repo");
        assert_eq!(fetch_head_url("me@home"), "me@home");
        assert_eq!(
            fetch_head_url("we ird://me@example.com/repo"),
            "we ird://me@example.com/repo"
        );
    }

    #[test]
    fn trailing_slashes_and_one_git_suffix_go_but_a_short_url_keeps_it() {
        assert_eq!(fetch_head_url("/srv/repo.git//"), "/srv/repo");
        assert_eq!(fetch_head_url("/srv/repo/.git/"), "/srv/repo/");
        assert_eq!(fetch_head_url("/srv/repo.git.git"), "/srv/repo.git");
        assert_eq!(fetch_head_url("a.git"), "a.git");
        assert_eq!(fetch_head_url("ab.git"), "ab");
    }

    /// git's `transport_anonymize_url` on the edges of its rules.
    #[test]
    fn only_a_user_name_before_the_host_goes() {
        // A short user part right before the host's first slash.
        assert_eq!(fetch_head_url("https://u@h/x"), "https://h/x");
        // An `@` after the first slash, however far from the scheme, is the path's.
        assert_eq!(fetch_head_url("http://a/b@cdefgh"), "http://a/b@cdefgh");
        // Without a scheme, only `user@host:path` loses the user name.
        assert_eq!(fetch_head_url("ab:c@host/x"), "ab:c@host/x");
        // A local path (a `/` before the first `:`) stays, even with `@` and `:` in it.
        assert_eq!(fetch_head_url("/srv/me@host:x"), "/srv/me@host:x");
    }
}
