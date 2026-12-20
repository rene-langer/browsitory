//! Partial clones (#1472, `git clone --filter=blob:none`): git leaves objects out and downloads
//! them from the promisor remote when a command needs one. libgit2 has no promisor support, so
//! such an object reads as "object not found". The app opens a partial clone, says it is one,
//! and turns that error into what happened and how to get the object with git.

use std::error::Error;

use git2::Repository;

/// The text a request in a partial clone fails with when an object it needs isn't there,
/// before libgit2's own.
pub const NOT_DOWNLOADED: &str = "This partial clone hasn't downloaded an object this needs, and \
                                  Browsitory can't download it. Run the same action with git in \
                                  a terminal, which downloads what it needs, or download the \
                                  missing files with git backfill (Git 2.49 or newer).";

/// Whether `repo` is a partial clone, as git tells one: `extensions.partialClone` names a
/// remote, or a remote has `remote.<name>.promisor` set to true.
pub fn is_partial_clone(repo: &Repository) -> bool {
    let Ok(config) = repo.config().and_then(|mut config| config.snapshot()) else {
        return false;
    };
    if config
        .get_string("extensions.partialclone")
        .is_ok_and(|remote| !remote.is_empty())
    {
        return true;
    }
    let Ok(mut entries) = config.entries(Some("^remote\\..+\\.promisor$")) else {
        return false;
    };
    let mut names = Vec::new();
    while let Some(Ok(entry)) = entries.next() {
        names.extend(entry.name().map(str::to_string));
    }
    // The last value of each wins, as in git.
    names
        .iter()
        .any(|name| config.get_bool(name).unwrap_or(false))
}

/// Whether `error`, anywhere along its `source()` chain, is libgit2's answer for an object that
/// isn't in the repository.
pub fn is_missing_object(error: &(dyn Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(error) = current {
        if error.downcast_ref::<git2::Error>().is_some_and(|error| {
            error.code() == git2::ErrorCode::NotFound && error.class() == git2::ErrorClass::Odb
        }) {
            return true;
        }
        current = error.source();
    }
    false
}

/// The message for a missing object in a partial clone: [`NOT_DOWNLOADED`], then `original`.
pub fn missing_object_message(original: &str) -> String {
    format!("{NOT_DOWNLOADED} ({original})")
}

#[cfg(test)]
mod tests {
    use super::{is_missing_object, missing_object_message};
    use git2::{ErrorClass, ErrorCode};

    #[test]
    fn the_message_says_what_happened_then_libgit2s_text() {
        assert_eq!(
            missing_object_message("object not found - no match for id (5626abf)"),
            "This partial clone hasn't downloaded an object this needs, and Browsitory can't \
             download it. Run the same action with git in a terminal, which downloads what it \
             needs, or download the missing files with git backfill (Git 2.49 or newer). (object \
             not found - no match for id (5626abf))"
        );
    }

    fn error(code: ErrorCode, class: ErrorClass) -> git2::Error {
        git2::Error::new(code, class, "message")
    }

    #[test]
    fn only_an_object_database_not_found_is_a_missing_object() {
        assert!(is_missing_object(&error(
            ErrorCode::NotFound,
            ErrorClass::Odb
        )));
        assert!(!is_missing_object(&error(
            ErrorCode::NotFound,
            ErrorClass::Reference
        )));
        assert!(!is_missing_object(&error(
            ErrorCode::GenericError,
            ErrorClass::Odb
        )));
    }

    #[test]
    fn a_missing_object_counts_along_the_source_chain() {
        let wrapped = crate::diff::DiffError::Diff(error(ErrorCode::NotFound, ErrorClass::Odb));
        assert!(is_missing_object(&wrapped));
        assert!(!is_missing_object(&crate::diff::DiffError::UnbornHead));
    }
}
