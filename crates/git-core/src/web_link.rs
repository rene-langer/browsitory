//! A remote's web page on its forge (#1347), for "Open on GitHub" and "Copy link to commit":
//! derived from the remote's fetch URL (after git's `url.<base>.insteadOf`, which libgit2 applies
//! when it loads a remote) without asking the network. Pure parsing.

use url::Url;

/// A forge whose commit, file, line and branch URL patterns are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum WebProvider {
    GitHub,
    GitLab,
    Bitbucket,
    /// Gitea and Forgejo (Codeberg), which share their URL patterns.
    Gitea,
}

/// A repository's web page: `https://<host>/<path>` without `.git`, user name or password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRepository {
    pub provider: WebProvider,
    pub url: String,
}

/// The web page of the repository at `remote_url`, when its host is a known forge: GitHub,
/// GitLab, Bitbucket Cloud, Codeberg or Gitea by host name, and a self-hosted GitHub Enterprise,
/// GitLab, Gitea or Forgejo by its host name's first label (`gitlab.example.com`). An http(s)
/// remote keeps its scheme and port; any other (`ssh://`, scp-like `git@host:path`, `git://`)
/// becomes `https://<host>`, as the forge's SSH port is not its web port. The user name and
/// password are always left out.
pub fn web_repository(remote_url: &str) -> Option<WebRepository> {
    let (base, host, path) = if remote_url.contains("://") {
        let parsed = Url::parse(remote_url).ok()?;
        let host = parsed.host_str()?.to_ascii_lowercase();
        let base = match parsed.scheme() {
            scheme @ ("https" | "http") => match parsed.port() {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            },
            "ssh" | "git" | "git+ssh" | "ssh+git" => format!("https://{host}"),
            _ => return None,
        };
        (base, host, parsed.path().to_string())
    } else {
        let (_, host, path) = crate::forge::split_scp_like(remote_url)?;
        let host = host.to_ascii_lowercase();
        // Percent-encodes the path as a URL's would be.
        let mut url = Url::parse(&format!("https://{host}")).ok()?;
        url.set_path(path);
        (format!("https://{host}"), host, url.path().to_string())
    };
    let provider = provider(&host)?;
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let (last, owner) = segments.split_last()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    // GitLab nests groups (`group/sub/app`); the others are exactly `owner/name`.
    let fits = match provider {
        WebProvider::GitLab => !owner.is_empty(),
        _ => owner.len() == 1,
    };
    if name.is_empty() || !fits {
        return None;
    }
    Some(WebRepository {
        provider,
        url: format!("{base}/{}/{name}", owner.join("/")),
    })
}

fn provider(host: &str) -> Option<WebProvider> {
    match host {
        "github.com" => Some(WebProvider::GitHub),
        "gitlab.com" => Some(WebProvider::GitLab),
        "bitbucket.org" => Some(WebProvider::Bitbucket),
        "codeberg.org" | "gitea.com" => Some(WebProvider::Gitea),
        // Bitbucket Data Center's URLs differ from Bitbucket Cloud's, so it has none.
        _ => match host.split('.').next() {
            Some("github") => Some(WebProvider::GitHub),
            Some("gitlab") => Some(WebProvider::GitLab),
            Some("gitea" | "forgejo") => Some(WebProvider::Gitea),
            _ => None,
        },
    }
}
