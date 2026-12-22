//! Commit and tag signing (OpenPGP via gpg, SSH via ssh-keygen) and signature verification. See
//! `docs/superpowers/specs/2026-10-19-parity-batch3c-design.md`; tags since #1298.
//!
//! The signing programs (`gpg.program`, `gpg.openpgp.program`, `gpg.ssh.program`) and
//! `gpg.ssh.allowedSignersFile` are read from the user's own config levels only (system, XDG,
//! global), as `tools` reads diff and merge tools (#1121). A repository's own `.git/config`
//! arrives with the folder (an archive, a shared drive), and the verifier runs as soon as a
//! signed commit is selected: a program it names never runs, and a signers file it names never
//! vouches for its own commits. A file `includeIf "hasconfig:remote.*.url:…"` includes counts at
//! the level of the file holding the include, as in git (#1358).

use std::io::Write;
use std::process::Command;
use std::time::Duration;

use git2::{Commit, ErrorCode, ObjectType, Oid, Repository, Signature, Tree};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureFormat {
    OpenPgp,
    Ssh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigningConfig {
    pub format: SignatureFormat,
    pub program: String,
    pub key: Option<String>,
}

#[derive(Debug, Error)]
pub enum SignError {
    #[error("Signing is configured with gpg.format={0}, which Browsitory does not support.")]
    UnsupportedFormat(String),
    #[error("Signing with SSH needs user.signingKey to be set.")]
    MissingSshKey,
    #[error("Signing program '{0}' was not found.")]
    SignerNotFound(String),
    #[error("Signing failed: {0}")]
    SignerFailed(String),
    #[error("The signing program did not finish within {seconds} s. If it is waiting for a passphrase, unlock your key and try again.")]
    TimedOut { seconds: u64 },
    #[error("Signing was cancelled.")]
    Cancelled,
    #[error("{setting} is set to \"{program}\" only in this repository's git config. Browsitory ignores signing programs from a repository's own config, so a repository can't make it run commands. Set it in your global git config instead, for example: git config --global {setting} {program}")]
    RepositoryProgramIgnored { setting: String, program: String },
    // Not `transparent`, which would leave libgit2's error out of the `source()` chain that
    // `held_lock` and the error kinds read.
    #[error("{0}")]
    Git(#[from] git2::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// How long a signer may take: long enough for a pinentry passphrase prompt (gpg-agent's own
/// default is about a minute), short enough that a hung signer does not block the repository.
pub const SIGN_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a verifier may take; the history view shows an error status after that.
pub const VERIFY_TIMEOUT: Duration = Duration::from_secs(30);
/// A signature larger than this is an error, never silently truncated.
const SIGNATURE_LIMIT: usize = 1 << 20;
const STDERR_LIMIT: usize = 64 << 10;

fn never_cancelled() -> bool {
    false
}

/// Bounds for running the signing program.
pub struct SignOptions<'a> {
    /// Checked while the signer runs; `true` kills it (`SignError::Cancelled`).
    pub cancel: &'a dyn Fn() -> bool,
    pub timeout: Duration,
}

impl Default for SignOptions<'_> {
    fn default() -> Self {
        Self {
            cancel: &never_cancelled,
            timeout: SIGN_TIMEOUT,
        }
    }
}

fn config_string(config: &git2::Config, key: &str) -> Option<String> {
    config
        .get_string(key)
        .ok()
        .filter(|value| !value.is_empty())
}

/// The program that signs/verifies `format`, with git's precedence among the user's own config
/// levels. A program set only in the repository's config is `RepositoryProgramIgnored`.
fn program_for(config: &git2::Config, format: SignatureFormat) -> Result<String, SignError> {
    let (settings, default): (&[&str], &str) = match format {
        SignatureFormat::OpenPgp => (&["gpg.openpgp.program", "gpg.program"], "gpg"),
        SignatureFormat::Ssh => (&["gpg.ssh.program"], "ssh-keygen"),
    };
    for setting in settings {
        if let Some((program, _)) = crate::tools::trusted_string(config, setting)? {
            return Ok(program);
        }
    }
    for setting in settings {
        if let Some((program, _)) = crate::tools::untrusted_string(config, setting)? {
            return Err(SignError::RepositoryProgramIgnored {
                setting: setting.to_string(),
                program,
            });
        }
    }
    Ok(default.to_string())
}

const ALLOWED_SIGNERS: &str = "gpg.ssh.allowedSignersFile";

const ALLOWED_SIGNERS_IGNORED: &str = "gpg.ssh.allowedSignersFile is set only in this \
     repository's git config. Browsitory ignores it there, so a repository can't vouch for its \
     own signers. Set it in your global git config instead.";

/// `Ok(None)` when `commit.gpgSign` is false or unset.
pub fn signing_config(repo: &Repository) -> Result<Option<SigningConfig>, SignError> {
    let config = crate::remote_url_includes::config(repo)?;
    if !config.get_bool("commit.gpgSign").unwrap_or(false) {
        return Ok(None);
    }
    signer_config(&config).map(Some)
}

/// How an annotated tag is signed, as `git tag -m` signs it: when `tag.gpgSign` or
/// `tag.forceSignAnnotated` is set (#1298); `Ok(None)` otherwise. `commit.gpgSign` plays no part.
pub fn tag_signing_config(repo: &Repository) -> Result<Option<SigningConfig>, SignError> {
    let config = crate::remote_url_includes::config(repo)?;
    let sign = ["tag.gpgSign", "tag.forceSignAnnotated"]
        .iter()
        .any(|key| config.get_bool(key).unwrap_or(false));
    if !sign {
        return Ok(None);
    }
    signer_config(&config).map(Some)
}

/// The signer `gpg.format`, `user.signingKey` and the program settings name.
fn signer_config(config: &git2::Config) -> Result<SigningConfig, SignError> {
    let format = match config_string(config, "gpg.format").as_deref() {
        None | Some("openpgp") => SignatureFormat::OpenPgp,
        Some("ssh") => SignatureFormat::Ssh,
        Some(other) => return Err(SignError::UnsupportedFormat(other.to_string())),
    };
    let key = config_string(config, "user.signingKey");
    if format == SignatureFormat::Ssh && key.is_none() {
        return Err(SignError::MissingSshKey);
    }
    Ok(SigningConfig {
        format,
        program: program_for(config, format)?,
        key,
    })
}

pub(crate) struct ProgramOutput {
    pub status_success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `program args…` with `stdin` piped in and stdout/stderr captured apart; no TTY, no
/// console window on Windows. Bounded by `opts`: on timeout or cancel the program (and on Unix
/// its process group) is killed. Stdout larger than `SIGNATURE_LIMIT` is an error, never a
/// truncated result.
pub(crate) fn run_program(
    program: &str,
    args: &[&str],
    stdin: &[u8],
    opts: &SignOptions<'_>,
) -> Result<ProgramOutput, SignError> {
    let mut command = Command::new(program);
    command.args(args);
    let captured = crate::process::run_captured_split(
        command,
        Some(stdin),
        opts.cancel,
        opts.timeout,
        SIGNATURE_LIMIT,
        STDERR_LIMIT,
    )
    .map_err(|error| match error {
        crate::process::RunError::Spawn(error) if error.kind() == std::io::ErrorKind::NotFound => {
            SignError::SignerNotFound(program.to_string())
        }
        crate::process::RunError::Spawn(error) | crate::process::RunError::Wait(error) => {
            SignError::Io(error)
        }
        crate::process::RunError::Cancelled => SignError::Cancelled,
    })?;
    if captured.timed_out {
        return Err(SignError::TimedOut {
            seconds: opts.timeout.as_secs(),
        });
    }
    if !captured.drained {
        return Err(SignError::SignerFailed(
            "the signing program's output did not finish.".to_string(),
        ));
    }
    if captured.stdout_overflowed {
        return Err(SignError::SignerFailed(format!(
            "the signature was larger than {SIGNATURE_LIMIT} bytes."
        )));
    }
    Ok(ProgramOutput {
        status_success: captured.success,
        stdout: String::from_utf8_lossy(&captured.stdout).into_owned(),
        stderr: captured.stderr,
    })
}

/// Last few non-empty stderr lines, without gpg's `[GNUPG:]` status lines.
fn stderr_tail(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("[GNUPG:]"))
        .collect();
    let start = lines.len().saturating_sub(3);
    let tail = lines[start..].join("\n");
    if tail.is_empty() {
        "the signing program exited with an error".to_string()
    } else {
        tail
    }
}

fn is_literal_ssh_key(key: &str) -> Option<&str> {
    if let Some(rest) = key.strip_prefix("key::") {
        Some(rest)
    } else if key.starts_with("ssh-") {
        Some(key)
    } else {
        None
    }
}

pub(crate) fn expand_tilde(path: &str) -> std::path::PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        if let Some(home) = home {
            return std::path::PathBuf::from(home).join(rest);
        }
    }
    std::path::PathBuf::from(path)
}

/// Detached, ASCII-armored signature over `buffer`. `committer` supplies gpg's default key
/// (`Name <email>`) when `user.signingKey` is unset, as git does. Bounded by `SIGN_TIMEOUT`.
pub fn sign_buffer(
    config: &SigningConfig,
    committer: &Signature<'_>,
    buffer: &[u8],
) -> Result<String, SignError> {
    sign_buffer_with(config, committer, buffer, &SignOptions::default())
}

/// `sign_buffer` with an explicit timeout and cancel check.
pub fn sign_buffer_with(
    config: &SigningConfig,
    committer: &Signature<'_>,
    buffer: &[u8],
    opts: &SignOptions<'_>,
) -> Result<String, SignError> {
    match config.format {
        SignatureFormat::OpenPgp => {
            let key = config.key.clone().unwrap_or_else(|| {
                format!(
                    "{} <{}>",
                    committer.name().unwrap_or_default(),
                    committer.email().unwrap_or_default()
                )
            });
            let output = run_program(
                &config.program,
                &["--status-fd=2", "-bsau", &key],
                buffer,
                opts,
            )?;
            if !output.status_success || !output.stderr.contains("[GNUPG:] SIG_CREATED ") {
                return Err(SignError::SignerFailed(stderr_tail(&output.stderr)));
            }
            Ok(output.stdout)
        }
        SignatureFormat::Ssh => {
            let key = config.key.as_deref().ok_or(SignError::MissingSshKey)?;
            // A literal public key is written to a temp file; ssh-keygen then signs with the
            // matching private key from the agent (`-U`), exactly like git.
            let mut _literal_file: Option<tempfile::NamedTempFile> = None;
            let (key_path, use_agent) = match is_literal_ssh_key(key) {
                Some(literal) => {
                    let mut file = tempfile::NamedTempFile::new()?;
                    writeln!(file, "{literal}")?;
                    let path = file.path().to_path_buf();
                    _literal_file = Some(file);
                    (path, true)
                }
                None => (expand_tilde(key), false),
            };
            let key_arg = key_path.to_string_lossy().into_owned();
            let mut args = vec!["-Y", "sign", "-n", "git", "-f", key_arg.as_str()];
            if use_agent {
                args.push("-U");
            }
            let output = run_program(&config.program, &args, buffer, opts)?;
            if !output.status_success || !output.stdout.contains("-----BEGIN SSH SIGNATURE-----") {
                return Err(SignError::SignerFailed(stderr_tail(&output.stderr)));
            }
            Ok(output.stdout)
        }
    }
}

/// How `create_commit` moves HEAD after writing the commit object.
pub struct HeadUpdate<'a> {
    /// The commit HEAD must currently point at; `None` = HEAD's branch is unborn.
    pub expected: Option<Oid>,
    /// `"commit"` or `"commit (amend)"`; the reflog message is built from it like libgit2 does.
    pub reflog_operation: &'a str,
}

/// libgit2's `git_reference__update_for_commit` message: `<op><type>: <subject>`, where type is
/// ` (initial)` for a parentless commit and ` (merge)` for one with two or more parents. The
/// subject is the message's first line, as git writes it (#1414).
fn reflog_message(operation: &str, commit: &Commit<'_>) -> String {
    let kind = match commit.parent_count() {
        0 => " (initial)",
        1 => "",
        _ => " (merge)",
    };
    format!(
        "{operation}{kind}: {}",
        crate::message_text::first_line(commit)
    )
}

fn move_head(repo: &Repository, oid: Oid, update: &HeadUpdate<'_>) -> Result<(), SignError> {
    let commit = repo.find_commit(oid)?;
    let message = reflog_message(update.reflog_operation, &commit);
    let head = repo.find_reference("HEAD")?;
    // Attached HEAD: move its branch (libgit2 appends HEAD's reflog too). Detached: move HEAD.
    let target_name = match head.symbolic_target() {
        Ok(Some(branch)) => branch.to_string(),
        _ => "HEAD".to_string(),
    };
    match update.expected {
        Some(expected) => {
            repo.reference_matching(&target_name, oid, true, expected, &message)?;
        }
        None => {
            repo.reference(&target_name, oid, false, &message)?;
        }
    }
    Ok(())
}

/// The single entry point for every commit `git-core` creates for the user. Writes the commit
/// object (signed when `commit.gpgSign` asks for it), then, when `head_update` is set, moves HEAD.
/// The signer runs before any ref moves, so a signing failure changes nothing.
/// The signer is bounded by `SIGN_TIMEOUT` and never cancelled; see `create_commit_with`.
#[allow(clippy::too_many_arguments)]
pub fn create_commit(
    repo: &Repository,
    head_update: Option<HeadUpdate<'_>>,
    author: &Signature<'_>,
    committer: &Signature<'_>,
    message: &str,
    tree: &Tree<'_>,
    parents: &[&Commit<'_>],
) -> Result<Oid, SignError> {
    create_commit_with(
        repo,
        head_update,
        author,
        committer,
        message,
        tree,
        parents,
        &SignOptions::default(),
    )
}

/// `create_commit` with an explicit signer timeout and cancel check.
#[allow(clippy::too_many_arguments)]
pub fn create_commit_with(
    repo: &Repository,
    head_update: Option<HeadUpdate<'_>>,
    author: &Signature<'_>,
    committer: &Signature<'_>,
    message: &str,
    tree: &Tree<'_>,
    parents: &[&Commit<'_>],
    opts: &SignOptions<'_>,
) -> Result<Oid, SignError> {
    let oid = match signing_config(repo)? {
        None => repo.commit(None, author, committer, message, tree, parents)?,
        Some(config) => {
            let buffer = repo.commit_create_buffer(author, committer, message, tree, parents)?;
            let signature = sign_buffer_with(&config, committer, &buffer, opts)?;
            let content = std::str::from_utf8(&buffer).map_err(|_| {
                SignError::Git(git2::Error::from_str("commit buffer is not valid UTF-8"))
            })?;
            repo.commit_signed(content, &signature, None)?
        }
    };
    if let Some(update) = head_update {
        move_head(repo, oid, &update)?;
    }
    Ok(oid)
}

/// Writes the annotated tag `name` for `target` with `message`, signed when
/// `tag_signing_config` asks (the signature follows the message, as `git tag -s` writes it), and
/// points `refs/tags/<name>` at it, never over an existing tag. The signer runs before any ref
/// is written, so a signing failure leaves no tag.
pub fn create_tag_with(
    repo: &Repository,
    name: &str,
    target: &git2::Object<'_>,
    tagger: &Signature<'_>,
    message: &str,
    opts: &SignOptions<'_>,
) -> Result<Oid, SignError> {
    let Some(config) = tag_signing_config(repo)? else {
        return Ok(repo.tag(name, target, tagger, message, false)?);
    };
    let kind = target
        .kind()
        .ok_or_else(|| git2::Error::from_str("tag target has no object type"))?;
    let when = tagger.when();
    let offset = when.offset_minutes().abs();
    let mut buffer = format!(
        "object {}\ntype {}\ntag {name}\ntagger {} <{}> {} {}{:02}{:02}\n\n{message}",
        target.id(),
        kind.str(),
        tagger.name().unwrap_or_default(),
        tagger.email().unwrap_or_default(),
        when.seconds(),
        when.sign(),
        offset / 60,
        offset % 60,
    );
    // The signature must start a line of its own for git to find it.
    if !buffer.ends_with('\n') {
        buffer.push('\n');
    }
    let signature = sign_buffer_with(&config, tagger, buffer.as_bytes(), opts)?;
    buffer.push_str(&signature);
    let oid = repo.odb()?.write(ObjectType::Tag, buffer.as_bytes())?;
    repo.reference(&format!("refs/tags/{name}"), oid, false, "tag")?;
    Ok(oid)
}

/// Where a signature starts in a signed tag's text: the last line that opens one, as git's
/// `parse_signed_buffer` finds it; `None` when no line does.
fn signature_start(data: &[u8]) -> Option<usize> {
    const OPENINGS: [&[u8]; 4] = [
        b"-----BEGIN PGP SIGNATURE-----",
        b"-----BEGIN PGP MESSAGE-----",
        b"-----BEGIN SSH SIGNATURE-----",
        b"-----BEGIN SIGNED MESSAGE-----",
    ];
    let mut start = None;
    let mut offset = 0;
    for line in data.split_inclusive(|&byte| byte == b'\n') {
        if OPENINGS.iter().any(|opening| line.starts_with(opening)) {
            start = Some(offset);
        }
        offset += line.len();
    }
    start
}

/// A tag's message without the signature libgit2 keeps at its end.
pub(crate) fn tag_message_without_signature(message: &str) -> &str {
    match signature_start(message.as_bytes()) {
        Some(start) => &message[..start],
        None => message,
    }
}

/// Signature status of the tag `name` (#1298), as `git tag -v` checks it: a lightweight tag
/// or an annotated one without a signature is `Unsigned`. Errors and timeouts as for
/// `verify_commit`.
pub fn verify_tag(repo: &Repository, name: &str) -> Result<CommitSignature, SignError> {
    verify_tag_with(repo, name, VERIFY_TIMEOUT)
}

/// `verify_tag` with an explicit verifier timeout.
pub fn verify_tag_with(
    repo: &Repository,
    name: &str,
    timeout: Duration,
) -> Result<CommitSignature, SignError> {
    let opts = SignOptions {
        timeout,
        ..SignOptions::default()
    };
    let target = repo
        .find_reference(&format!("refs/tags/{name}"))?
        .resolve()?
        .target()
        .ok_or_else(|| git2::Error::from_str("tag reference has no target"))?;
    let odb = repo.odb()?;
    let object = odb.read(target)?;
    let data = object.data();
    let start = match (object.kind(), signature_start(data)) {
        (ObjectType::Tag, Some(start)) => start,
        _ => return Ok(CommitSignature::new(SignatureStatus::Unsigned, None)),
    };
    let signature = String::from_utf8_lossy(&data[start..]).into_owned();
    verify_payload(repo, &signature, &data[..start], &opts)
}

/// A merge's tip commit refused under `merge.verifySignatures` (#1440), with git's message.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct UnverifiedCommit(pub String);

/// git's `verify_merge_signature`: `commit` passes with a good signature from a trusted key
/// (`SignatureStatus::Good`, as the commit details show it), else it is refused with git's
/// message. An SSH signature without `gpg.ssh.allowedSignersFile` can't be checked, which git
/// treats as no signature. Where git says "allegedly by (null)" (it knows no signer), the
/// message leaves the signer out; a bad SSH signature names the allowed signer whose key made it.
pub(crate) fn refuse_unverified_merge(
    repo: &Repository,
    commit: Oid,
) -> Result<(), UnverifiedCommit> {
    let short = repo
        .find_object(commit, None)
        .and_then(|object| object.short_id())
        .ok()
        .and_then(|short| short.as_str().ok().map(str::to_string))
        .unwrap_or_else(|| commit.to_string());
    let none = || format!("Commit {short} does not have a GPG signature.");
    let signer = |signature: &CommitSignature, verb: &str| match &signature.signer {
        Some(signer) => format!("Commit {short} has {verb} allegedly by {signer}."),
        None => format!("Commit {short} has {verb}."),
    };
    let message = match verify_commit(repo, &commit.to_string()) {
        Ok(signature) => match signature.status {
            SignatureStatus::Good => return Ok(()),
            SignatureStatus::GoodUntrusted
                if signature.format == Some(SignatureFormat::Ssh)
                    && !allowed_signers_configured(repo) =>
            {
                none()
            }
            SignatureStatus::GoodUntrusted => {
                signer(&signature, "an untrusted GPG signature,").replace(",.", ".")
            }
            SignatureStatus::Bad => signer(&signature, "a bad GPG signature"),
            _ => none(),
        },
        Err(_) => none(),
    };
    Err(UnverifiedCommit(message))
}

/// Whether the user's config names an allowed signers file (one in the repository's own config
/// isn't read, #1121).
fn allowed_signers_configured(repo: &Repository) -> bool {
    crate::remote_url_includes::config(repo)
        .ok()
        .and_then(|config| crate::tools::trusted_string(&config, ALLOWED_SIGNERS).ok())
        .flatten()
        .is_some()
}

fn is_not_found(error: &git2::Error) -> bool {
    error.code() == ErrorCode::NotFound
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureStatus {
    Unsigned,
    Good,
    GoodUntrusted,
    Bad,
    UnknownKey,
    Expired,
    ExpiredKey,
    RevokedKey,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSignature {
    pub status: SignatureStatus,
    pub format: Option<SignatureFormat>,
    pub signer: Option<String>,
    pub key: Option<String>,
    pub detail: Option<String>,
}

impl CommitSignature {
    fn new(status: SignatureStatus, format: Option<SignatureFormat>) -> Self {
        Self {
            status,
            format,
            signer: None,
            key: None,
            detail: None,
        }
    }

    fn error(format: Option<SignatureFormat>, detail: impl Into<String>) -> Self {
        Self {
            detail: Some(detail.into()),
            ..Self::new(SignatureStatus::Error, format)
        }
    }
}

/// Signature status of `commit_id`. Only repository-level failures (bad id, unreadable object)
/// are `Err`; a missing, failing or hung verifier program is an `Error` status (the verifier is
/// stopped after `VERIFY_TIMEOUT`).
pub fn verify_commit(repo: &Repository, commit_id: &str) -> Result<CommitSignature, SignError> {
    verify_commit_with(repo, commit_id, VERIFY_TIMEOUT)
}

/// `verify_commit` with an explicit verifier timeout (for tests and callers needing a shorter
/// bound).
pub fn verify_commit_with(
    repo: &Repository,
    commit_id: &str,
    timeout: Duration,
) -> Result<CommitSignature, SignError> {
    let opts = SignOptions {
        timeout,
        ..SignOptions::default()
    };
    let oid = Oid::from_str(commit_id)?;
    repo.find_commit(oid)?;
    let (signature, data) = match repo.extract_signature(&oid, None) {
        Ok(pair) => pair,
        Err(error) if is_not_found(&error) => {
            return Ok(CommitSignature::new(SignatureStatus::Unsigned, None))
        }
        Err(error) => return Err(error.into()),
    };
    let signature = String::from_utf8_lossy(&signature).into_owned();
    verify_payload(repo, &signature, &data, &opts)
}

/// Checks `signature` over `data` with the verifier its kind needs (a commit's or a tag's).
fn verify_payload(
    repo: &Repository,
    signature: &str,
    data: &[u8],
    opts: &SignOptions<'_>,
) -> Result<CommitSignature, SignError> {
    let config = crate::remote_url_includes::config(repo)?;
    let format = if signature.starts_with("-----BEGIN PGP SIGNATURE-----") {
        SignatureFormat::OpenPgp
    } else if signature.starts_with("-----BEGIN SSH SIGNATURE-----") {
        SignatureFormat::Ssh
    } else {
        return Ok(CommitSignature::error(None, "unsupported signature type"));
    };
    let program = match program_for(&config, format) {
        Ok(program) => program,
        Err(error @ SignError::RepositoryProgramIgnored { .. }) => {
            return Ok(CommitSignature::error(Some(format), error.to_string()))
        }
        Err(error) => return Err(error),
    };
    let mut sig_file = tempfile::NamedTempFile::new()?;
    sig_file.write_all(signature.as_bytes())?;
    sig_file.flush()?;
    let sig_path = sig_file.path().to_string_lossy().into_owned();
    let result = match format {
        SignatureFormat::OpenPgp => verify_gpg(&program, &sig_path, data, opts),
        SignatureFormat::Ssh => {
            let allowed = crate::tools::trusted_string(&config, ALLOWED_SIGNERS)?
                .map(|(path, _)| expand_tilde(&path).to_string_lossy().into_owned());
            let ignored = allowed.is_none()
                && crate::tools::untrusted_string(&config, ALLOWED_SIGNERS)?.is_some();
            verify_ssh(&program, &sig_path, allowed.as_deref(), data, opts).map(|mut result| {
                if ignored && result.status == SignatureStatus::GoodUntrusted {
                    result.detail = Some(ALLOWED_SIGNERS_IGNORED.to_string());
                }
                result
            })
        }
    };
    match result {
        Ok(signature) => Ok(signature),
        Err(SignError::SignerNotFound(program)) => Ok(CommitSignature::error(
            Some(format),
            format!("{program} was not found"),
        )),
        Err(SignError::Io(error)) => Ok(CommitSignature::error(Some(format), error.to_string())),
        Err(SignError::TimedOut { .. }) => Ok(CommitSignature::error(
            Some(format),
            format!("{program} timed out"),
        )),
        Err(SignError::SignerFailed(detail)) => Ok(CommitSignature::error(Some(format), detail)),
        Err(other) => Err(other),
    }
}

fn verify_gpg(
    program: &str,
    sig_path: &str,
    data: &[u8],
    opts: &SignOptions<'_>,
) -> Result<CommitSignature, SignError> {
    let output = run_program(
        program,
        &["--status-fd=1", "--verify", sig_path, "-"],
        data,
        opts,
    )?;
    Ok(parse_gpg_status(&output.stdout, &output.stderr))
}

/// Maps gpg `--status-fd` lines to a status, like git's `parse_gpg_output`.
pub(crate) fn parse_gpg_status(status: &str, stderr: &str) -> CommitSignature {
    let mut result = CommitSignature::new(SignatureStatus::Error, Some(SignatureFormat::OpenPgp));
    let mut trusted = false;
    let mut decided = false;
    for line in status.lines() {
        let Some(rest) = line.strip_prefix("[GNUPG:] ") else {
            continue;
        };
        let mut parts = rest.splitn(3, ' ');
        let keyword = parts.next().unwrap_or_default();
        let first = parts.next().map(str::to_string);
        let remainder = parts.next().map(str::to_string);
        let set = |result: &mut CommitSignature, status: SignatureStatus| {
            result.status = status;
            result.key = result.key.clone().or(first.clone());
            result.signer = remainder.clone();
        };
        match keyword {
            "GOODSIG" => {
                set(&mut result, SignatureStatus::Good);
                decided = true;
            }
            "BADSIG" => {
                set(&mut result, SignatureStatus::Bad);
                decided = true;
            }
            "EXPSIG" => {
                set(&mut result, SignatureStatus::Expired);
                decided = true;
            }
            "EXPKEYSIG" => {
                set(&mut result, SignatureStatus::ExpiredKey);
                decided = true;
            }
            "REVKEYSIG" => {
                set(&mut result, SignatureStatus::RevokedKey);
                decided = true;
            }
            "ERRSIG" if !decided => {
                result.key = first.clone();
            }
            "NO_PUBKEY" if !decided => {
                result.status = SignatureStatus::UnknownKey;
                result.key = result.key.clone().or(first.clone());
                decided = true;
            }
            // VALIDSIG <fingerprint> …: the full fingerprint beats GOODSIG's long key id.
            "VALIDSIG" => result.key = first.clone(),
            "TRUST_FULLY" | "TRUST_ULTIMATE" => trusted = true,
            _ => {}
        }
    }
    if result.status == SignatureStatus::Good && !trusted {
        result.status = SignatureStatus::GoodUntrusted;
        result.detail = Some("the signing key is not trusted in your keyring".to_string());
    }
    if !decided {
        result.detail = Some(stderr_tail(stderr));
    }
    result
}

fn ssh_fingerprint(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|word| word.starts_with("SHA256:"))
        .map(str::to_string)
}

/// A non-zero ssh-keygen exit is `Bad` only when it says the signature itself is wrong; any other
/// failure (old ssh-keygen without `-Y`, unreadable files, restricted entries) is `Error`.
fn ssh_failure(output: &str, stderr: &str, format: Option<SignatureFormat>) -> CommitSignature {
    if output.contains("Signature verification failed") || output.contains("incorrect signature") {
        CommitSignature::new(SignatureStatus::Bad, format)
    } else {
        CommitSignature::error(format, stderr_tail(stderr))
    }
}

fn verify_ssh(
    program: &str,
    sig_path: &str,
    allowed: Option<&str>,
    data: &[u8],
    opts: &SignOptions<'_>,
) -> Result<CommitSignature, SignError> {
    let format = Some(SignatureFormat::Ssh);
    if let Some(allowed) = allowed {
        let found = run_program(
            program,
            &["-Y", "find-principals", "-f", allowed, "-s", sig_path],
            &[],
            opts,
        )?;
        let principal = found
            .stdout
            .lines()
            .next()
            .map(str::trim)
            .unwrap_or_default();
        if found.status_success && !principal.is_empty() {
            let verified = run_program(
                program,
                &[
                    "-Y", "verify", "-n", "git", "-f", allowed, "-I", principal, "-s", sig_path,
                ],
                data,
                opts,
            )?;
            let text = format!("{}\n{}", verified.stdout, verified.stderr);
            let mut result = if verified.status_success {
                CommitSignature::new(SignatureStatus::Good, format)
            } else {
                ssh_failure(&text, &verified.stderr, format)
            };
            result.signer = Some(principal.to_string());
            result.key = ssh_fingerprint(&text);
            return Ok(result);
        }
    }
    let checked = run_program(
        program,
        &["-Y", "check-novalidate", "-n", "git", "-s", sig_path],
        data,
        opts,
    )?;
    let text = format!("{}\n{}", checked.stdout, checked.stderr);
    let mut result = if checked.status_success {
        CommitSignature {
            detail: Some("signer is not in gpg.ssh.allowedSignersFile".to_string()),
            ..CommitSignature::new(SignatureStatus::GoodUntrusted, format)
        }
    } else {
        ssh_failure(&text, &checked.stderr, format)
    };
    result.key = ssh_fingerprint(&text);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpg_status_mapping() {
        let good = "[GNUPG:] GOODSIG AAAA Test User <t@e>\n[GNUPG:] VALIDSIG FPR123 2026-10-20\n[GNUPG:] TRUST_ULTIMATE 0 pgp\n";
        let parsed = parse_gpg_status(good, "");
        assert_eq!(parsed.status, SignatureStatus::Good);
        assert_eq!(parsed.signer.as_deref(), Some("Test User <t@e>"));
        assert_eq!(parsed.key.as_deref(), Some("FPR123"));

        let untrusted = "[GNUPG:] GOODSIG AAAA U <u@e>\n[GNUPG:] TRUST_UNDEFINED 0 pgp\n";
        assert_eq!(
            parse_gpg_status(untrusted, "").status,
            SignatureStatus::GoodUntrusted
        );

        let unknown = "[GNUPG:] ERRSIG BBBB 22 10 00 1700000000 9 -\n[GNUPG:] NO_PUBKEY BBBB\n";
        let parsed = parse_gpg_status(unknown, "");
        assert_eq!(parsed.status, SignatureStatus::UnknownKey);
        assert_eq!(parsed.key.as_deref(), Some("BBBB"));

        for (line, status) in [
            ("[GNUPG:] BADSIG A U <u@e>", SignatureStatus::Bad),
            ("[GNUPG:] EXPSIG A U <u@e>", SignatureStatus::Expired),
            ("[GNUPG:] EXPKEYSIG A U <u@e>", SignatureStatus::ExpiredKey),
            ("[GNUPG:] REVKEYSIG A U <u@e>", SignatureStatus::RevokedKey),
        ] {
            assert_eq!(parse_gpg_status(line, "").status, status, "{line}");
        }

        let nothing = parse_gpg_status("", "gpg: no valid OpenPGP data found.\n");
        assert_eq!(nothing.status, SignatureStatus::Error);
        assert_eq!(
            nothing.detail.as_deref(),
            Some("gpg: no valid OpenPGP data found.")
        );
    }
}
