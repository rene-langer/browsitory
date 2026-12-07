use git2::Repository;
use thiserror::Error;
use url::Url;

/// A forge (GitHub/Bitbucket Cloud) host that pull-request integration can talk to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeProvider {
    GitHub,
    Bitbucket,
}

impl ForgeProvider {
    fn from_host(host: &str) -> Option<Self> {
        match host {
            "github.com" => Some(Self::GitHub),
            "bitbucket.org" => Some(Self::Bitbucket),
            _ => None,
        }
    }
}

/// A repository identity resolved from one of the local repo's remotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeRepository {
    pub provider: ForgeProvider,
    pub host: String,
    pub owner: String,
    pub name: String,
    pub remote_name: String,
}

#[derive(Debug, Error)]
pub enum ForgeError {
    #[error("git remote operation failed: {0}")]
    Git(#[from] git2::Error),
}

/// Enumerates the repo's remotes and resolves the ones that point at a supported forge
/// (GitHub or Bitbucket Cloud) to an explicit `owner`/`name` identity.
///
/// Remotes on unrecognized hosts are silently skipped (no HTTP request is ever implied by
/// this function — it's pure parsing). Remotes on a recognized forge host whose path can't be
/// read as exactly `owner/name`, and remotes whose URL carries embedded `user:pass`
/// credentials or a GitHub token as its user name, are likewise skipped (a plain user name is
/// ignored) rather than surfaced through this Vec — each remote is
/// judged independently, so one unsupported/ambiguous/credential-bearing remote never hides
/// the other, perfectly good, remotes on the same repository. `Err` is reserved for a truly
/// fatal failure to enumerate the repo's remotes at all.
pub fn detect_forge_repositories(repo: &Repository) -> Result<Vec<ForgeRepository>, ForgeError> {
    let mut repositories = Vec::new();
    for name in repo.remotes()?.iter().flatten().flatten() {
        let Ok(remote) = repo.find_remote(name) else {
            continue;
        };
        let Ok(url) = remote.url() else {
            continue;
        };
        if let Ok(Some(identity)) = classify_remote_url(url) {
            repositories.push(ForgeRepository {
                provider: identity.provider,
                host: identity.host,
                owner: identity.owner,
                name: identity.name,
                remote_name: name.to_string(),
            });
        }
    }
    Ok(repositories)
}

struct ForgeIdentity {
    provider: ForgeProvider,
    host: String,
    owner: String,
    name: String,
}

enum ClassifyError {
    CredentialBearingUrl,
    AmbiguousPath,
}

fn classify_remote_url(url: &str) -> Result<Option<ForgeIdentity>, ClassifyError> {
    if url.contains("://") {
        classify_scheme_url(url)
    } else if let Some((userinfo, host, path)) = split_scp_like(url) {
        if userinfo.is_some_and(|info| info.contains(':')) {
            return Err(ClassifyError::CredentialBearingUrl);
        }
        classify_host_and_path(&host.to_ascii_lowercase(), path)
    } else {
        Ok(None)
    }
}

fn classify_scheme_url(url: &str) -> Result<Option<ForgeIdentity>, ClassifyError> {
    let Ok(parsed) = Url::parse(url) else {
        return Ok(None);
    };
    // A user name alone (Bitbucket's copy URL, #1101) is left out of the identity, so it is never
    // sent or shown; a password or a token in its place keeps the remote out.
    if matches!(parsed.scheme(), "http" | "https")
        && (parsed.password().is_some() || is_github_token(parsed.username()))
    {
        return Err(ClassifyError::CredentialBearingUrl);
    }
    let Some(host) = parsed.host_str() else {
        return Ok(None);
    };
    classify_host_and_path(&host.to_ascii_lowercase(), parsed.path())
}

/// Whether `user` has the prefix of a GitHub token, which git sends as the user name of an
/// https URL.
fn is_github_token(user: &str) -> bool {
    ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"]
        .iter()
        .any(|prefix| user.starts_with(prefix))
}

/// Splits owner/name out of `path`, stripping only a terminal `.git` off the last segment,
/// and requires exactly two non-empty segments once `host` is a recognized forge host.
fn classify_host_and_path(host: &str, path: &str) -> Result<Option<ForgeIdentity>, ClassifyError> {
    let Some(provider) = ForgeProvider::from_host(host) else {
        return Ok(None);
    };
    let mut segments = path.split('/').filter(|segment| !segment.is_empty());
    let (Some(owner), Some(name), None) = (segments.next(), segments.next(), segments.next())
    else {
        return Err(ClassifyError::AmbiguousPath);
    };
    let name = name.strip_suffix(".git").unwrap_or(name);
    // `owner` can never be empty here: `segments` is already filtered to non-empty pieces
    // above, so `segments.next()` only ever yields `Some(owner)` for a non-empty `owner`.
    // `name` can still end up empty after stripping a lone `.git` segment (e.g. `acme/.git`).
    if name.is_empty() {
        return Err(ClassifyError::AmbiguousPath);
    }
    Ok(Some(ForgeIdentity {
        provider,
        host: host.to_string(),
        owner: owner.to_string(),
        name: name.to_string(),
    }))
}

/// Parses git's scp-like syntax (`[user@]host:path`, as opposed to a schemed URL). Returns
/// `None` for anything that doesn't fit the shape (e.g. a plain local filesystem path), since
/// that's simply not a forge remote rather than a parse error.
pub(crate) fn split_scp_like(url: &str) -> Option<(Option<&str>, &str, &str)> {
    let (userinfo, rest) = match url.rsplit_once('@') {
        Some((user, rest)) => (Some(user), rest),
        None => (None, url),
    };
    let (host, path) = rest.split_once(':')?;
    if host.is_empty() || path.is_empty() || host.contains('/') {
        return None;
    }
    Some((userinfo, host, path))
}

/// The clone URL of the repository `full_name` (`owner/name`) on the same host, spelled like
/// `remote_url` (scheme, user name, port, SSH or scp-like form, `.git` suffix), for a pull
/// request from a fork (#1348). `None` when `full_name` isn't exactly `owner/name` of safe
/// characters or `remote_url` can't be read.
pub fn fork_url(remote_url: &str, full_name: &str) -> Option<String> {
    let safe = |segment: &str| {
        !segment.is_empty()
            && !segment.starts_with('.')
            && segment
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    };
    let (owner, name) = full_name.split_once('/')?;
    if !safe(owner) || !safe(name) {
        return None;
    }
    let suffix = |path: &str| if path.ends_with(".git") { ".git" } else { "" };
    if remote_url.contains("://") {
        let mut parsed = Url::parse(remote_url).ok()?;
        parsed.host_str()?;
        let path = format!("/{owner}/{name}{}", suffix(parsed.path()));
        parsed.set_path(&path);
        parsed.set_query(None);
        parsed.set_fragment(None);
        Some(parsed.to_string())
    } else {
        let (userinfo, host, path) = split_scp_like(remote_url)?;
        let user = userinfo.map(|user| format!("{user}@")).unwrap_or_default();
        Some(format!("{user}{host}:{owner}/{name}{}", suffix(path)))
    }
}
