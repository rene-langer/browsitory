//! Settings other than the identity and signing ones come from a file that
//! `[includeIf "hasconfig:remote.*.url:<pattern>"]` includes, as in git (#1373); libgit2 skips
//! such includes. Each case puts one setting in the included file, checks that `git config`
//! reads it, and that Browsitory acts on it.

mod common;

use std::path::Path;

use git_core::remote::{
    fetch_remote, list_remotes, pull_defaults, CredentialProvider, PullStrategy, TransferProgress,
    TransferReporter,
};
use test_support::{AuthServer, HttpGitServer};

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

struct NoCredentials;

impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("no credentials in this test"))
    }
}

/// A repository with `origin` at `url` whose own config includes a file holding `included` (git
/// config text) when a remote's URL matches `pattern`. Returns the folder holding the file too.
fn repo_including(
    url: &str,
    pattern: &str,
    included: &str,
) -> (tempfile::TempDir, tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    repo.remote("origin", url).unwrap();
    let files = tempfile::TempDir::new().unwrap();
    let file = files.path().join("work.inc");
    std::fs::write(&file, included).unwrap();
    let path = file.to_str().unwrap().replace('\\', "/");
    let config = repo.path().join("config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[includeIf \"hasconfig:remote.*.url:{pattern}\"]\n\tpath = {path}\n"
    ));
    std::fs::write(&config, text).unwrap();
    (dir, files, repo)
}

const URL: &str = "https://example.com/work/x.git";
const PATTERN: &str = "https://example.com/work/**";

/// What `git config <key>` prints in `dir`.
fn git_config(dir: &Path, key: &str) -> String {
    let output = test_support::git(dir, &["config", key]);
    assert!(output.status.success(), "git config {key}: {output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

#[test]
fn pull_rebase_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _files, repo) = repo_including(URL, PATTERN, "[pull]\n\trebase = true\n");

    assert_eq!(git_config(dir.path(), "pull.rebase"), "true", "git");
    assert_eq!(pull_defaults(&repo), Some(PullStrategy::Rebase));
}

#[test]
fn fetch_prune_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _files, repo) = repo_including(URL, PATTERN, "[fetch]\n\tprune = true\n");

    let remotes = list_remotes(&repo).unwrap();

    assert_eq!(git_config(dir.path(), "fetch.prune"), "true", "git");
    assert!(remotes[0].prune, "{remotes:?}");
}

#[test]
fn merge_ff_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _files, repo) = repo_including(URL, PATTERN, "[merge]\n\tff = false\n");

    let options = git_core::merge::merge_defaults(&repo);

    assert_eq!(git_config(dir.path(), "merge.ff"), "false", "git");
    assert_eq!(options.fast_forward, git_core::merge::FastForward::Never);
}

#[test]
fn core_hooks_path_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let hooks = tempfile::TempDir::new().unwrap();
    let hooks_path = hooks.path().to_str().unwrap().replace('\\', "/");
    let (dir, _files, repo) = repo_including(
        URL,
        PATTERN,
        &format!("[core]\n\thooksPath = {hooks_path}\n"),
    );
    // `init_repo` pins core.hooksPath in the repository's config, before the include.
    let local = repo.path().join("config");
    let text = std::fs::read_to_string(&local).unwrap();
    std::fs::write(&local, text.replace("hooksPath", "unusedHooksPath")).unwrap();

    let found = git_core::hooks::hooks_dir(&repo).unwrap();

    assert_eq!(git_config(dir.path(), "core.hooksPath"), hooks_path, "git");
    assert_eq!(found, hooks.path());
}

#[test]
fn commit_template_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let templates = tempfile::TempDir::new().unwrap();
    let template = templates.path().join("template.txt");
    std::fs::write(&template, "Work template\n").unwrap();
    let template_path = template.to_str().unwrap().replace('\\', "/");
    let (dir, _files, repo) = repo_including(
        URL,
        PATTERN,
        &format!("[commit]\n\ttemplate = {template_path}\n"),
    );

    let text = git_core::commit::commit_template(&repo);

    assert_eq!(
        git_config(dir.path(), "commit.template"),
        template_path,
        "git"
    );
    assert_eq!(text.as_deref().map(str::trim_end), Some("Work template"));
}

/// A new branch from a local branch tracks it with `branch.autoSetupMerge = always`.
#[test]
fn branch_auto_setup_merge_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _files, repo) = repo_including(URL, PATTERN, "[branch]\n\tautoSetupMerge = always\n");
    common::git_ok(dir.path(), &["checkout", "-q", "-b", "main"]);
    common::git_ok(dir.path(), &["commit", "-q", "--allow-empty", "-m", "i"]);

    git_core::branch::create_branch_only(&repo, "topic", "main").unwrap();

    assert_eq!(
        git_config(dir.path(), "branch.autoSetupMerge"),
        "always",
        "git"
    );
    let config = repo.config().unwrap();
    assert_eq!(
        config.get_string("branch.topic.remote").ok().as_deref(),
        Some(".")
    );
}

/// The proxy for an `https://` remote: the fetch tunnels through it (`CONNECT`).
#[test]
fn http_proxy_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let host = "browsitory-test.invalid:8443";
    let (dir, _files, repo) = repo_including(
        &format!("https://{host}/work/x.git"),
        &format!("https://{host}/work/**"),
        &format!("[http]\n\tproxy = {}\n", proxy.base),
    );

    let _ = fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    );

    assert_eq!(git_config(dir.path(), "http.proxy"), proxy.base, "git");
    let expected = format!("CONNECT {host} HTTP/1.1");
    let lines = proxy.request_lines();
    assert_eq!(lines.first(), Some(&expected), "{lines:?}");
}

#[test]
fn http_extra_header_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = tempfile::TempDir::new().unwrap();
    git2::Repository::init_bare(root.path().join("up.git")).unwrap();
    let server = HttpGitServer::start(root.path(), Some("X-Test: yes"));
    let (dir, _files, repo) = repo_including(
        &server.url("up.git"),
        &format!("{}/**", server.base),
        "[http]\n\textraHeader = X-Test: yes\n",
    );

    let fetched = fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    );

    assert_eq!(
        git_config(dir.path(), "http.extraHeader"),
        "X-Test: yes",
        "git"
    );
    assert!(fetched.is_ok(), "{fetched:?}");
}

/// A hook defined in git config (`hook.<name>.command`/`event`) from an included file runs.
#[cfg(unix)]
#[test]
fn a_configured_hook_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _files, mut repo) = repo_including(
        URL,
        PATTERN,
        "[hook \"stop\"]\n\tcommand = false\n\tevent = pre-commit\n",
    );
    common::write_file(dir.path(), "f", "f\n");
    common::git_ok(dir.path(), &["add", "f"]);

    let result = git_core::commit::commit(&mut repo, "x", git_core::hooks::HookOptions::default());

    assert_eq!(
        git_config(dir.path(), "hook.stop.event"),
        "pre-commit",
        "git"
    );
    assert!(
        matches!(
            result,
            Err(git_core::commit::CommitError::HookFailed { .. })
        ),
        "{result:?}"
    );
}

/// `merge.suppressDest` from an included file leaves ` into <branch>` out of `MERGE_MSG`.
#[test]
fn merge_suppress_dest_comes_from_a_hasconfig_include() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _files, repo) = repo_including(URL, PATTERN, "[merge]\n\tsuppressDest = topic\n");
    let path = dir.path();
    common::git_ok(path, &["checkout", "-q", "-b", "topic"]);
    common::git_ok(path, &["commit", "-q", "--allow-empty", "-m", "base"]);
    common::git_ok(path, &["branch", "feature"]);
    common::git_ok(path, &["commit", "-q", "--allow-empty", "-m", "on topic"]);
    common::git_ok(path, &["switch", "-q", "feature"]);
    common::git_ok(path, &["commit", "-q", "--allow-empty", "-m", "on feature"]);
    common::git_ok(path, &["switch", "-q", "topic"]);

    git_core::merge::start_merge(&repo, "feature", git_core::merge::MergeOptions::default())
        .unwrap();

    assert_eq!(git_config(path, "merge.suppressDest"), "topic", "git");
    let message = std::fs::read_to_string(repo.path().join("MERGE_MSG")).unwrap();
    assert_eq!(message.trim_end(), "Merge branch 'feature'");
}
