//! git's `file` transport rule for submodules (git 2.38.1, CVE-2022-39253): a local path or a
//! `file://` URL is cloned or fetched for a submodule only when `protocol.file.allow` (else
//! `protocol.allow`) is `always`. git runs a submodule's clone and its update's fetch with
//! `GIT_PROTOCOL_FROM_USER=0`, so the default, `user`, refuses them; a fetch the user started
//! (`git fetch`/`git pull --recurse-submodules` in a checked-out submodule) passes `user`.
//!
//! Which config counts is the one the git process doing the transfer reads: a clone reads the
//! user's and the system's config only (never the superproject's), a fetch in a checked-out
//! submodule that submodule's own config.

/// Who a transfer for a submodule is for, as git's `GIT_PROTOCOL_FROM_USER` tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Requester {
    /// `git submodule update`/`add`, a clone's submodules: `user` refuses.
    Submodule,
    /// A fetch the user started that recurses into a submodule: `user` allows.
    User,
}

/// `protocol.<name>.allow` / `protocol.allow`, as git reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Policy {
    Always,
    Never,
    User,
}

/// Whether `config` lets `requester` clone or fetch from `url`: always for a URL that isn't
/// local (git's defaults for `https`, `ssh` and `git` are `always`, and libgit2 has no other).
pub(crate) fn allowed(config: &git2::Config, url: &str, requester: Requester) -> bool {
    if !crate::remote::is_local_url(url) {
        return true;
    }
    match policy(config) {
        Policy::Always => true,
        Policy::Never => false,
        Policy::User => requester == Requester::User,
    }
}

/// git's `get_protocol_config("file")`: `protocol.file.allow`, else `protocol.allow`, else
/// `user`. A value git doesn't know makes it stop with an error: refused here.
fn policy(config: &git2::Config) -> Policy {
    let value = config
        .get_string("protocol.file.allow")
        .or_else(|_| config.get_string("protocol.allow"));
    let Ok(value) = value else {
        return Policy::User;
    };
    // git compares the values without case.
    match value.to_ascii_lowercase().as_str() {
        "always" => Policy::Always,
        "user" => Policy::User,
        _ => Policy::Never,
    }
}
