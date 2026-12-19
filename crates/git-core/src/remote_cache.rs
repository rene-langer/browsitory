//! Remote lookups of the per-branch reads (#1495). libgit2's remote lookup reads the whole
//! configuration (it snapshots it and scans it for `url.<base>.insteadOf`), and the
//! configuration grows with the tracking branches (`branch.<name>.remote`/`.merge`), so a lookup
//! per branch makes the branch list quadratic in them.

use std::collections::HashMap;

use git2::{Remote, Repository};

/// The remotes one read looked up, by name: each looked up once however many branches name it.
/// A remote that isn't configured (or fails to load) is kept as `None`.
pub(crate) struct Remotes<'r> {
    repo: &'r Repository,
    found: HashMap<String, Option<Remote<'r>>>,
}

impl<'r> Remotes<'r> {
    pub(crate) fn new(repo: &'r Repository) -> Self {
        Self {
            repo,
            found: HashMap::new(),
        }
    }

    pub(crate) fn repo(&self) -> &'r Repository {
        self.repo
    }

    /// The remote `name`, `None` when there is none.
    pub(crate) fn get(&mut self, name: &str) -> Option<&Remote<'r>> {
        let repo = self.repo;
        self.found
            .entry(name.to_string())
            .or_insert_with(|| find_remote(repo, name).ok())
            .as_ref()
    }
}

#[cfg(test)]
thread_local! {
    static LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `repo.find_remote(name)`, counted in tests.
pub(crate) fn find_remote<'r>(repo: &'r Repository, name: &str) -> Result<Remote<'r>, git2::Error> {
    #[cfg(test)]
    LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    repo.find_remote(name)
}

#[cfg(test)]
mod tests {
    use git2::{BranchType, Repository};

    use super::LOOKUPS;

    /// Remote lookups `read` does on this thread.
    fn lookups<T>(read: impl FnOnce() -> T) -> (usize, T) {
        LOOKUPS.with(|lookups| lookups.set(0));
        let result = read();
        (LOOKUPS.with(std::cell::Cell::get), result)
    }

    /// A repository with two commits, HEAD's branch at the first; remotes `origin` (default refspec, and a push refspec) and
    /// `mirror` (storing under `refs/remotes/copy/`); 20 branches tracking each, their tracking
    /// refs present, and 5 tracking `nowhere`, a remote that isn't configured. `origin-0` pushes
    /// to `mirror`.
    fn tracking_branches() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        {
            let signature = git2::Signature::now("Test User", "test@example.com").unwrap();
            let tree = repo.treebuilder(None).unwrap().write().unwrap();
            let tree = repo.find_tree(tree).unwrap();
            let commit = repo
                .commit(Some("HEAD"), &signature, &signature, "i", &tree, &[])
                .unwrap();
            let commit = repo.find_commit(commit).unwrap();
            // Ahead of HEAD's branch, so the cleanup finds none of them merged.
            let commit = repo
                .commit(None, &signature, &signature, "b", &tree, &[&commit])
                .unwrap();
            let commit = repo.find_commit(commit).unwrap();
            repo.remote("origin", "https://example.invalid/origin.git")
                .unwrap();
            repo.remote_with_fetch(
                "mirror",
                "https://example.invalid/mirror.git",
                "+refs/heads/*:refs/remotes/copy/*",
            )
            .unwrap();
            let mut config = repo.config().unwrap();
            for (remote, store, count) in [
                ("origin", Some("origin"), 20),
                ("mirror", Some("copy"), 20),
                ("nowhere", None, 5),
            ] {
                for index in 0..count {
                    let name = format!("{remote}-{index}");
                    repo.branch(&name, &commit, false).unwrap();
                    config
                        .set_str(&format!("branch.{name}.remote"), remote)
                        .unwrap();
                    config
                        .set_str(
                            &format!("branch.{name}.merge"),
                            &format!("refs/heads/{name}"),
                        )
                        .unwrap();
                    if let Some(store) = store {
                        repo.reference(
                            &format!("refs/remotes/{store}/{name}"),
                            commit.id(),
                            false,
                            "test",
                        )
                        .unwrap();
                    }
                }
            }
            config
                .set_str("remote.origin.push", "refs/heads/*:refs/heads/pushed/*")
                .unwrap();
            config
                .set_str("branch.origin-0.pushRemote", "mirror")
                .unwrap();
        }
        (dir, repo)
    }

    #[test]
    fn the_branch_list_looks_up_each_remote_once() {
        let (_dir, repo) = tracking_branches();
        // The 45 tracking branches and the one HEAD names.
        assert_eq!(repo.branches(Some(BranchType::Local)).unwrap().count(), 46);

        let (lookups, branches) = lookups(|| crate::branch::list_branches(&repo).unwrap());

        assert_eq!(branches.len(), 46);
        let shown = |name: &str| {
            let branch = branches.iter().find(|branch| branch.name == name).unwrap();
            (
                branch.tracking_name.clone(),
                branch.ahead,
                branch.behind,
                branch.upstream_gone,
            )
        };
        let tracked = |tracking: &str| (Some(tracking.to_string()), Some(0), Some(0), false);
        assert_eq!(shown("origin-1"), tracked("origin/origin-1"));
        assert_eq!(shown("mirror-1"), tracked("copy/mirror-1"));
        assert_eq!(
            shown("nowhere-1"),
            (Some("nowhere/nowhere-1".to_string()), None, None, true)
        );
        assert!(lookups <= 3, "{lookups} remote lookups for 3 remotes");
    }

    #[test]
    fn the_upstreams_of_a_remote_look_up_each_remote_once() {
        let (_dir, repo) = tracking_branches();

        let (lookups, upstreams) =
            lookups(|| crate::remote::remote_upstreams(&repo, "origin").unwrap());

        assert_eq!(upstreams.len(), 20);
        let pushed = |name: &str| {
            let upstream = upstreams
                .iter()
                .find(|upstream| upstream.local_branch == name)
                .unwrap();
            (
                upstream.push_remote.as_str(),
                upstream.push_branch.as_deref(),
                upstream.tracking_name.as_deref(),
            )
        };
        assert_eq!(
            pushed("origin-0"),
            ("mirror", Some("origin-0"), Some("origin/origin-0"))
        );
        assert_eq!(
            pushed("origin-1"),
            ("origin", Some("pushed/origin-1"), Some("origin/origin-1"))
        );
        // `origin`, and `mirror` as `origin-0`'s push remote.
        assert!(lookups <= 2, "{lookups} remote lookups for 2 remotes");
    }

    #[test]
    fn the_branch_cleanup_looks_up_each_remote_once() {
        let (_dir, repo) = tracking_branches();

        let (lookups, cleanup) = lookups(|| crate::branch::branch_cleanup(&repo, None).unwrap());

        // Only the branches of `nowhere` have no tracking ref.
        assert_eq!(cleanup.gone.len(), 5, "{cleanup:?}");
        assert!(lookups <= 3, "{lookups} remote lookups for 3 remotes");
    }
}
