//! Bisect from the app (#1278). libgit2 has no bisect API.

use git2::Repository;
use thiserror::Error;

use crate::repo::BisectInfo;

/// What a commit is marked as, in the session's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BisectMark {
    Good,
    Bad,
    Skip,
}

#[derive(Debug, Error)]
pub enum BisectError {
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
    #[error("A bisect is already running. Reset it first.")]
    AlreadyBisecting,
    #[error("No bisect is running.")]
    NotBisecting,
    #[error("Bisect needs a work tree to check commits out in.")]
    NoWorkTree,
    #[error("There is no commit to bisect yet.")]
    NoCommits,
    #[error("Finish or abort the paused {0} first.")]
    OperationInProgress(&'static str),
    #[error("'{0}' is not a commit.")]
    NotACommit(String),
    #[error(
        "This bisect was started in a terminal with {0}, which Browsitory can't continue. \
         Continue it with git bisect in a terminal, or reset it."
    )]
    TerminalOnly(&'static str),
    #[error(
        "The merge base {base} is {term_bad}. This means the first '{term_good}' commit is \
         between {base} and [{goods}]."
    )]
    BadMergeBase {
        base: String,
        goods: String,
        term_bad: String,
        term_good: String,
    },
    #[error(
        "Some {term_good} commits are not ancestors of the {term_bad} commit, so bisect can't \
         work properly. Maybe you mistook {term_good} and {term_bad} commits?"
    )]
    GoodNotAncestor { term_bad: String, term_good: String },
    #[error("{commit} was both {term_good} and {term_bad}.")]
    BothGoodAndBad {
        commit: String,
        term_bad: String,
        term_good: String,
    },
    #[error(
        "Your local changes would be overwritten by checking out {0}. Commit or stash them first."
    )]
    LocalChanges(String),
    #[error(transparent)]
    Checkout(crate::branch::BranchError),
    #[error("The bisect started from '{0}', which can't be checked out any more.")]
    StartGone(String),
    #[error("could not write the bisect state: {0}")]
    Io(#[from] std::io::Error),
}

pub fn start(_repo: &Repository, _bad: &str, _good: Option<&str>) -> Result<(), BisectError> {
    Err(git2::Error::from_str("not implemented").into())
}

pub fn mark(_repo: &Repository, _mark: BisectMark, _commit: &str) -> Result<(), BisectError> {
    Err(git2::Error::from_str("not implemented").into())
}

pub fn reset(_repo: &Repository) -> Result<(), BisectError> {
    Err(git2::Error::from_str("not implemented").into())
}

pub(crate) fn info(repo: &Repository) -> Option<BisectInfo> {
    if !repo.path().join("BISECT_LOG").exists() {
        return None;
    }
    let started_from = std::fs::read_to_string(repo.path().join("BISECT_START"))
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    Some(BisectInfo {
        started_from,
        term_bad: String::new(),
        term_good: String::new(),
        bad: None,
        good: Vec::new(),
        skipped: Vec::new(),
        first_bad: None,
        possible_first_bad: Vec::new(),
        progress: None,
        terminal_only: false,
    })
}
