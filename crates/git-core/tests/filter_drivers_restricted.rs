//! VS Code's Restricted Mode (#1469, #1470): a filter driver runs a configured command, like a
//! hook, so none runs while the workspace is untrusted, not even one from the user's own config.
//! The file is then refused as one under a driver the repository's config sets is (#1063). Its
//! own test binary: the switch is process-wide.
mod common;

use common::{commit_all, init_repo, write_file};

#[test]
fn no_driver_runs_in_restricted_mode() {
    let home = tempfile::TempDir::new().unwrap();
    std::fs::write(
        home.path().join(".gitconfig"),
        "[filter \"rot\"]\n\tclean = tr A-Za-z N-ZA-Mn-za-m\n\tsmudge = tr A-Za-z N-ZA-Mn-za-m\n",
    )
    .unwrap();
    // SAFETY: this binary's only test sets the path before it opens a repository.
    unsafe {
        git2::opts::set_search_path(git2::ConfigLevel::Global, home.path()).unwrap();
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), ".gitattributes", "*.rot filter=rot\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "a.rot", "Hello\n");

    git_core::set_filter_drivers_allowed(false);
    let refused = git_core::stage::stage_file(&repo, "a.rot");
    git_core::set_filter_drivers_allowed(true);
    let staged = git_core::stage::stage_file(&repo, "a.rot");

    let message = refused.unwrap_err().to_string();
    assert!(
        message.contains("'a.rot'") && message.contains("'rot'"),
        "{message}"
    );
    staged.unwrap();
    let index = repo.index().unwrap();
    let entry = index.get_path(std::path::Path::new("a.rot"), 0).unwrap();
    assert_eq!(repo.find_blob(entry.id).unwrap().content(), b"Uryyb\n");
}
