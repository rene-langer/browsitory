//! A remote's web page on its forge (#1347): derived from the fetch URL, in every form git
//! accepts, and after `url.<base>.insteadOf` as `git remote get-url` reports it.

mod common;

use common::init_repo;
use git_core::remote::list_remotes;
use git_core::web_link::{web_repository, WebProvider, WebRepository};

fn web(provider: WebProvider, url: &str) -> Option<WebRepository> {
    Some(WebRepository {
        provider,
        url: url.to_string(),
    })
}

#[test]
fn github_remotes_in_every_form_lead_to_the_same_page() {
    let page = web(WebProvider::GitHub, "https://github.com/acme/app");
    for url in [
        "https://github.com/acme/app.git",
        "https://github.com/acme/app",
        "https://github.com/acme/app/",
        "http://github.com/acme/app.git",
        "git@github.com:acme/app.git",
        "github.com:acme/app",
        "ssh://git@github.com/acme/app.git",
        "ssh://git@github.com:22/acme/app.git",
        "git+ssh://git@github.com/acme/app.git",
        "git://github.com/acme/app.git",
        "https://GitHub.com/acme/app.git",
    ] {
        let expected = if url.starts_with("http://") {
            web(WebProvider::GitHub, "http://github.com/acme/app")
        } else {
            page.clone()
        };
        assert_eq!(web_repository(url), expected, "{url}");
    }
}

#[test]
fn credentials_in_the_url_never_reach_the_page() {
    for url in [
        "https://ada:secret@github.com/acme/app.git",
        "https://ghp_0123456789abcdef@github.com/acme/app.git",
        "https://ada@github.com/acme/app.git",
        "ssh://ada:secret@github.com/acme/app.git",
    ] {
        assert_eq!(
            web_repository(url),
            web(WebProvider::GitHub, "https://github.com/acme/app"),
            "{url}"
        );
    }
}

#[test]
fn gitlab_keeps_nested_groups() {
    for url in [
        "https://gitlab.com/group/sub/app.git",
        "git@gitlab.com:group/sub/app.git",
        "ssh://git@gitlab.com/group/sub/app",
    ] {
        assert_eq!(
            web_repository(url),
            web(WebProvider::GitLab, "https://gitlab.com/group/sub/app"),
            "{url}"
        );
    }
}

#[test]
fn bitbucket_gitea_and_forgejo_hosts() {
    let cases = [
        (
            "https://ada@bitbucket.org/team/app.git",
            web(WebProvider::Bitbucket, "https://bitbucket.org/team/app"),
        ),
        (
            "git@bitbucket.org:team/app.git",
            web(WebProvider::Bitbucket, "https://bitbucket.org/team/app"),
        ),
        (
            "https://codeberg.org/ada/app.git",
            web(WebProvider::Gitea, "https://codeberg.org/ada/app"),
        ),
        (
            "git@codeberg.org:ada/app.git",
            web(WebProvider::Gitea, "https://codeberg.org/ada/app"),
        ),
        (
            "https://gitea.com/ada/app",
            web(WebProvider::Gitea, "https://gitea.com/ada/app"),
        ),
    ];
    for (url, expected) in cases {
        assert_eq!(web_repository(url), expected, "{url}");
    }
}

#[test]
fn a_self_hosted_forge_is_known_by_its_host_names_first_label() {
    let cases = [
        (
            "https://gitlab.example.com/group/app.git",
            web(WebProvider::GitLab, "https://gitlab.example.com/group/app"),
        ),
        (
            "http://gitlab.internal:8080/group/app.git",
            web(WebProvider::GitLab, "http://gitlab.internal:8080/group/app"),
        ),
        (
            "git@github.example.com:acme/app.git",
            web(WebProvider::GitHub, "https://github.example.com/acme/app"),
        ),
        (
            "ssh://git@gitea.example.org:2222/ada/app.git",
            web(WebProvider::Gitea, "https://gitea.example.org/ada/app"),
        ),
        (
            "https://forgejo.example.net/ada/app.git",
            web(WebProvider::Gitea, "https://forgejo.example.net/ada/app"),
        ),
    ];
    for (url, expected) in cases {
        assert_eq!(web_repository(url), expected, "{url}");
    }
}

#[test]
fn unknown_hosts_paths_and_shapes_have_no_page() {
    for url in [
        "https://example.com/acme/app.git",
        "git@example.com:acme/app.git",
        "https://mygitlab.example.com/group/app.git",
        "/srv/git/app.git",
        "file:///srv/git/app.git",
        "../app",
        "C:\\repos\\app",
        "https://github.com/acme",
        "https://github.com/acme/app/extra",
        "https://github.com/acme/.git",
        "https://gitlab.com/app.git",
        "git@github.com:acme",
        "",
    ] {
        assert_eq!(web_repository(url), None, "{url}");
    }
}

#[test]
fn list_remotes_reports_each_remotes_page() {
    let (_dir, repo) = init_repo();
    repo.remote("origin", "git@github.com:acme/app.git")
        .unwrap();
    repo.remote("mirror", "https://example.com/app.git")
        .unwrap();

    let remotes = list_remotes(&repo).unwrap();
    let page = |name: &str| {
        remotes
            .iter()
            .find(|remote| remote.name == name)
            .unwrap()
            .web
            .clone()
    };

    assert_eq!(
        page("origin"),
        web(WebProvider::GitHub, "https://github.com/acme/app")
    );
    assert_eq!(page("mirror"), None);
}

#[test]
fn the_page_follows_url_instead_of_as_git_remote_get_url_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    {
        let mut config = repo.config().unwrap();
        config
            .set_str("url.git@gitlab.com:.insteadOf", "work:")
            .unwrap();
        config
            .set_str("url.git@github.com:.pushInsteadOf", "work:")
            .unwrap();
    }
    repo.remote("origin", "work:group/app.git").unwrap();

    let output = test_support::git(dir.path(), &["remote", "get-url", "origin"]);
    assert!(output.status.success(), "{output:?}");
    let git_url = String::from_utf8(output.stdout).unwrap();
    assert_eq!(git_url.trim(), "git@gitlab.com:group/app.git");

    let repo = git2::Repository::open(dir.path()).unwrap();
    let remotes = list_remotes(&repo).unwrap();
    assert_eq!(remotes[0].web, web_repository(git_url.trim()));
    assert_eq!(
        remotes[0].web,
        web(WebProvider::GitLab, "https://gitlab.com/group/app")
    );
}
