//! The author and committer identity of the commits, tags and sign-offs Browsitory writes, as
//! git's `ident.c` finds it (#1324). Per field: the `GIT_AUTHOR_*` / `GIT_COMMITTER_*`
//! variable (even when empty), then `author.*` / `committer.*`, then `user.*` (a setting with
//! an empty value counts as unset). An email from none of them is empty when any `*.email`
//! setting exists, else `EMAIL` (unless `user.useConfigOnly`). git would guess a missing name or
//! email from the system, and writes an empty email as `<>`; Browsitory refuses both instead
//! (`ErrorCode::NotFound`, which commits show as `MissingIdentity`, #689): libgit2 can't write
//! an empty email. `GIT_AUTHOR_DATE` / `GIT_COMMITTER_DATE` date the identity as git reads them
//! (`parse_date`, #1337), an empty one meaning now; one git can't read is refused, as git refuses
//! it ("invalid date format"). The settings are read with the files that
//! `includeIf "hasconfig:remote.*.url:…"` includes, which libgit2 skips (`remote_url_includes`,
//! #1358).

use git2::{Config, ErrorClass, ErrorCode, Repository, Signature, Time};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Author,
    Committer,
}

impl Role {
    fn variables(self) -> (&'static str, &'static str) {
        match self {
            Role::Author => ("GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL"),
            Role::Committer => ("GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"),
        }
    }

    fn date_variable(self) -> &'static str {
        match self {
            Role::Author => "GIT_AUTHOR_DATE",
            Role::Committer => "GIT_COMMITTER_DATE",
        }
    }

    fn settings(self) -> (&'static str, &'static str) {
        match self {
            Role::Author => ("author.name", "author.email"),
            Role::Committer => ("committer.name", "committer.email"),
        }
    }
}

/// The identity `repo` writes for `role`, timed by its date variable, else now.
pub fn signature(repo: &Repository, role: Role) -> Result<Signature<'static>, git2::Error> {
    let config = crate::remote_url_includes::config(repo)?.snapshot()?;
    let env = |name: &str| std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
    let (name, email) = name_and_email(&config, role, &env)?;
    match env(role.date_variable()).filter(|date| !date.is_empty()) {
        Some(date) => {
            let (seconds, offset) = crate::git_date::parse(&date).ok_or_else(|| {
                git2::Error::new(
                    ErrorCode::Invalid,
                    ErrorClass::Invalid,
                    format!("invalid date format: {date}"),
                )
            })?;
            Signature::new(&name, &email, &Time::new(seconds, offset))
        }
        None => Signature::now(&name, &email),
    }
}

pub fn author(repo: &Repository) -> Result<Signature<'static>, git2::Error> {
    signature(repo, Role::Author)
}

pub fn committer(repo: &Repository) -> Result<Signature<'static>, git2::Error> {
    signature(repo, Role::Committer)
}

/// Whether both identities can be found: what `git commit` checks before any hook runs.
pub(crate) fn check(repo: &Repository) -> Result<(), git2::Error> {
    author(repo)?;
    committer(repo)?;
    Ok(())
}

fn name_and_email(
    config: &Config,
    role: Role,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(String, String), git2::Error> {
    let (name_variable, email_variable) = role.variables();
    let (name_setting, email_setting) = role.settings();
    let setting = |key: &str| -> Result<Option<String>, git2::Error> {
        match config.get_string(key) {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    };
    let non_empty = |value: Option<String>| value.filter(|value| !value.is_empty());

    let name = match env(name_variable) {
        Some(name) => name,
        None => match non_empty(setting(name_setting)?).or(non_empty(setting("user.name")?)) {
            Some(name) => name,
            None => return Err(missing("name")),
        },
    };
    if name.is_empty() {
        return Err(missing("name"));
    }
    let email = match env(email_variable) {
        Some(email) => email,
        None => match non_empty(setting(email_setting)?).or(non_empty(setting("user.email")?)) {
            Some(email) => email,
            None => default_email(config, &setting, env)?,
        },
    };
    // git drops them; libgit2 refused them, and Browsitory still does.
    if [&name, &email]
        .iter()
        .any(|value| value.contains(['<', '>']))
    {
        return Err(invalid("contains < or >"));
    }
    let name = without_crud(&name);
    if name.is_empty() {
        return Err(invalid("consists only of characters git leaves out"));
    }
    let email = without_crud(&email);
    if email.is_empty() {
        return Err(missing("email"));
    }
    Ok((name, email))
}

/// git's `ident_default_email` without the guess: empty when any email setting exists, else
/// `EMAIL` unless `user.useConfigOnly`.
fn default_email(
    config: &Config,
    setting: &dyn Fn(&str) -> Result<Option<String>, git2::Error>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, git2::Error> {
    for key in ["user.email", "author.email", "committer.email"] {
        if setting(key)?.is_some() {
            return Ok(String::new());
        }
    }
    let config_only = match config.get_bool("user.useConfigOnly") {
        Ok(value) => value,
        Err(error) if error.code() == ErrorCode::NotFound => false,
        Err(error) => return Err(error),
    };
    if !config_only {
        if let Some(email) = env("EMAIL").filter(|email| !email.is_empty()) {
            return Ok(email);
        }
    }
    Err(missing("email"))
}

fn missing(what: &str) -> git2::Error {
    git2::Error::new(
        ErrorCode::NotFound,
        ErrorClass::Config,
        format!("no {what} is set for git (user.{what})"),
    )
}

fn invalid(why: &str) -> git2::Error {
    git2::Error::new(
        ErrorCode::Invalid,
        ErrorClass::Invalid,
        format!("the git identity {why}"),
    )
}

/// git's `strbuf_addstr_without_crud` for a value without `<` and `>`: leading and trailing
/// "crud" go, and so does every newline in between.
fn without_crud(value: &str) -> String {
    let crud = |c: char| c <= ' ' || matches!(c, ',' | ':' | ';' | '"' | '\\' | '\'');
    value.trim_matches(crud).replace('\n', "")
}
