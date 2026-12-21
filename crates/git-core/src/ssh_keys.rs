//! Identity files, passphrases and host-key confirmations for the built-in SSH transport
//! (#1467).
//!
//! `ssh_program`'s wrapper around libgit2's SSH subtransport marks the start of each connection
//! ([`begin_connection`]) with the host as `~/.ssh/config` resolves it. During that connection
//! [`SshKeys`] hands libgit2 one credential per call, in OpenSSH's order: the SSH agent (unless
//! `IdentitiesOnly`), then each identity file that exists and that this build's libssh2 can read.
//! An encrypted key without a passphrase is skipped; when nothing else worked the connection
//! fails with [`SSH_KEY_PASSPHRASE_ERROR`] and leaves a [`SshPrompt::Passphrase`]. A passphrase
//! given with [`give_passphrase`] serves one connection and is then forgotten: none is stored.
//!
//! The host key is checked by `network`'s certificate callback through [`check_host_key`]: an
//! unknown one leaves a [`SshPrompt::UnknownHostKey`] that [`accept_host_key`] turns into a
//! `known_hosts` line; a changed (or revoked) one leaves a [`SshPrompt::ChangedHostKey`], which
//! nothing here accepts. A background fetch leaves no prompt.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::remote::{SSH_AGENT_FAILURE_ERROR, SSH_KEY_PASSPHRASE_ERROR};
use crate::ssh_config::SshHost;
use crate::ssh_known_hosts::{self, HostKeyVerdict};

/// What a private key file is, as far as this build's libssh2 is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFile {
    /// The key type, as OpenSSH names it (`ssh-ed25519`, `ssh-rsa`, …), when the file says.
    pub kind: Option<String>,
    pub encrypted: bool,
    /// This build can sign in with it.
    pub usable: bool,
}

/// libssh2 1.11 reads DSA keys only when built with `LIBSSH2_DSA_ENABLE`, which libssh2-sys
/// never sets (`libssh2_build_options()` says `DSA:off`); OpenSSH 9.8 dropped them by default.
const DSA: &str = "ssh-dss";

/// `id-dsa` (1.2.840.10040.4.1) as DER, the algorithm of a PKCS#8 DSA key.
const DSA_OID: [u8; 9] = [0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01];

/// Reads the private key file at `path`; `None` when it is no private key.
pub fn inspect(path: &Path) -> Option<KeyFile> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 1 << 20 {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let (label, body) = pem_block(&text)?;
    match label {
        "OPENSSH PRIVATE KEY" => {
            let data: String = body
                .lines()
                .filter(|line| !line.contains(':'))
                .collect::<String>();
            let data = ssh_known_hosts::base64_decode(data.trim())?;
            let mut reader = data.strip_prefix(b"openssh-key-v1\0".as_slice())?;
            let cipher = read_string(&mut reader)?;
            let _kdf = read_string(&mut reader)?;
            let _kdf_options = read_string(&mut reader)?;
            let _count = read_u32(&mut reader)?;
            let public = read_string(&mut reader)?;
            let kind = ssh_known_hosts::blob_type(public).map(str::to_string);
            Some(KeyFile {
                usable: kind.as_deref() != Some(DSA),
                kind,
                encrypted: cipher != b"none",
            })
        }
        "RSA PRIVATE KEY" | "DSA PRIVATE KEY" | "EC PRIVATE KEY" => Some(KeyFile {
            kind: match label {
                "RSA PRIVATE KEY" => Some("ssh-rsa".to_string()),
                "DSA PRIVATE KEY" => Some(DSA.to_string()),
                _ => None,
            },
            encrypted: body.contains("Proc-Type: 4,ENCRYPTED"),
            usable: label != "DSA PRIVATE KEY",
        }),
        // An encrypted one hides its algorithm; libssh2 then fails to read a DSA key.
        "PRIVATE KEY" => {
            let dsa = ssh_known_hosts::base64_decode(&body.split_whitespace().collect::<String>())
                .is_some_and(|der| der.windows(DSA_OID.len()).any(|part| part == DSA_OID));
            Some(KeyFile {
                kind: dsa.then(|| DSA.to_string()),
                encrypted: false,
                usable: !dsa,
            })
        }
        "ENCRYPTED PRIVATE KEY" => Some(KeyFile {
            kind: None,
            encrypted: true,
            usable: true,
        }),
        _ => None,
    }
}

/// The label and body of the first `-----BEGIN <label>-----` block.
fn pem_block(text: &str) -> Option<(&str, &str)> {
    let start = text.find("-----BEGIN ")?;
    let rest = &text[start + "-----BEGIN ".len()..];
    let (label, rest) = rest.split_once("-----")?;
    let end = rest.find(&format!("-----END {label}-----"))?;
    Some((label, &rest[..end]))
}

fn read_u32(reader: &mut &[u8]) -> Option<u32> {
    let (head, tail) = reader.split_at_checked(4)?;
    *reader = tail;
    Some(u32::from_be_bytes(head.try_into().ok()?))
}

fn read_string<'a>(reader: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = read_u32(reader)? as usize;
    let (head, tail) = reader.split_at_checked(length)?;
    *reader = tail;
    Some(head)
}

/// Something the user must answer before the built-in SSH can connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshPrompt {
    UnknownHostKey {
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
    },
    ChangedHostKey {
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
        known_hosts: PathBuf,
        line: usize,
    },
    Passphrase {
        key: PathBuf,
        /// The passphrase given for it was wrong.
        again: bool,
    },
}

/// A prompt left behind, with the host key an unknown-host prompt confirms.
struct Pending {
    prompt: SshPrompt,
    key: Vec<u8>,
}

/// The prompts left by failed connections in this process, newest last; one per host and port
/// or per key file.
static PROMPTS: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

/// Passphrases given for the next connection that uses their key.
static PASSPHRASES: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

fn prompts() -> std::sync::MutexGuard<'static, Vec<Pending>> {
    PROMPTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn passphrases() -> std::sync::MutexGuard<'static, Vec<(PathBuf, String)>> {
    PASSPHRASES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn same_subject(a: &SshPrompt, b: &SshPrompt) -> bool {
    match (a, b) {
        (SshPrompt::Passphrase { key: a, .. }, SshPrompt::Passphrase { key: b, .. }) => a == b,
        (SshPrompt::Passphrase { .. }, _) | (_, SshPrompt::Passphrase { .. }) => false,
        _ => host_port(a) == host_port(b),
    }
}

fn host_port(prompt: &SshPrompt) -> Option<(&str, u16)> {
    match prompt {
        SshPrompt::UnknownHostKey { host, port, .. }
        | SshPrompt::ChangedHostKey { host, port, .. } => Some((host, *port)),
        SshPrompt::Passphrase { .. } => None,
    }
}

fn leave(prompt: SshPrompt, key: Vec<u8>) {
    if !crate::ssh_program::prompts_allowed() {
        return;
    }
    let mut prompts = prompts();
    prompts.retain(|pending| !same_subject(&pending.prompt, &prompt));
    prompts.push(Pending { prompt, key });
}

/// The prompt the last failed connection left, if any.
pub fn latest_prompt() -> Option<SshPrompt> {
    prompts().last().map(|pending| pending.prompt.clone())
}

/// The host-key prompt a failed connection to `host` and `port` left, if any.
pub fn host_key_prompt(host: &str, port: u16) -> Option<SshPrompt> {
    prompts()
        .iter()
        .rev()
        .find(|pending| host_port(&pending.prompt) == Some((host, port)))
        .map(|pending| pending.prompt.clone())
}

/// The passphrase prompt a failed connection left for `key`, if any.
pub fn passphrase_prompt(key: &Path) -> Option<SshPrompt> {
    prompts()
        .iter()
        .rev()
        .find(|pending| matches!(&pending.prompt, SshPrompt::Passphrase { key: k, .. } if k == key))
        .map(|pending| pending.prompt.clone())
}

/// Trusts the unknown host key of `host` and `port` a failed connection showed with
/// `fingerprint`: appends it to the user's `known_hosts` as OpenSSH does.
pub fn accept_host_key(host: &str, port: u16, fingerprint: &str) -> Result<(), String> {
    let mut prompts = prompts();
    let index = prompts
        .iter()
        .position(|pending| {
            matches!(
                &pending.prompt,
                SshPrompt::UnknownHostKey { host: h, port: p, fingerprint: f, .. }
                    if h == host && *p == port && f == fingerprint
            )
        })
        .ok_or_else(|| {
            format!("No unknown host key with fingerprint {fingerprint} is waiting for {host}.")
        })?;
    let key = prompts[index].key.clone();
    let home = crate::ssh_config::home().ok_or("Couldn't find your home folder.")?;
    let files = ssh_known_hosts::default_files(Some(&home));
    if ssh_known_hosts::verdict(&files, host, port, &key) != HostKeyVerdict::Unknown {
        prompts.remove(index);
        return Err(format!(
            "known_hosts changed since; connect to {host} again to check its host key."
        ));
    }
    let line = ssh_known_hosts::line_for(host, port, &key).ok_or("The host key is unreadable.")?;
    ssh_known_hosts::append_line(&files[0], &line)
        .map_err(|error| format!("Couldn't write {}: {error}", files[0].display()))?;
    prompts.remove(index);
    Ok(())
}

/// `passphrase` for `key`, for the next connection that uses it (once).
pub fn give_passphrase(key: &Path, passphrase: &str) {
    let mut passphrases = passphrases();
    passphrases.retain(|(path, _)| path != key);
    passphrases.push((key.to_path_buf(), passphrase.to_string()));
    drop(passphrases);
    prompts().retain(
        |pending| !matches!(&pending.prompt, SshPrompt::Passphrase { key: k, .. } if k == key),
    );
}

fn take_passphrase(key: &Path) -> Option<String> {
    let mut passphrases = passphrases();
    let index = passphrases.iter().position(|(path, _)| path == key)?;
    Some(passphrases.remove(index).1)
}

/// The built-in SSH connection running on this thread.
struct Connection {
    number: u64,
    alias: String,
    host: SshHost,
    port: u16,
    /// The key file last handed out with a passphrase.
    passphrase_tried: Option<PathBuf>,
    /// Why the certificate callback refused the host key.
    host_key_refused: Option<String>,
}

thread_local! {
    static CONNECTION: RefCell<Option<Connection>> = const { RefCell::new(None) };
    static COUNTER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Marks the start of a built-in SSH connection on this thread to `alias` (as the remote's URL
/// names the host), resolved to `host`, on `port`.
pub(crate) fn begin_connection(alias: &str, host: SshHost, port: u16) {
    let number = COUNTER.with(|counter| {
        counter.set(counter.get() + 1);
        counter.get()
    });
    CONNECTION.with(|slot| {
        *slot.borrow_mut() = Some(Connection {
            number,
            alias: alias.to_string(),
            host,
            port,
            passphrase_tried: None,
            host_key_refused: None,
        })
    });
}

/// How the current connection failed, for the message libgit2 reports: a refused host key, or
/// (`failure` reading like libssh2's) a wrong passphrase, which leaves a prompt.
pub(crate) enum Failure {
    HostKey(String),
    Passphrase,
    Other,
}

pub(crate) fn connection_failed(failure: &str) -> Failure {
    let (refused, tried) = CONNECTION.with(|slot| {
        let connection = slot.borrow();
        match connection.as_ref() {
            Some(connection) => (
                connection.host_key_refused.clone(),
                connection.passphrase_tried.clone(),
            ),
            None => (None, None),
        }
    });
    if let Some(message) = refused {
        return Failure::HostKey(message);
    }
    let lower = failure.to_ascii_lowercase();
    match tried {
        Some(key) if lower.contains("passphrase") || lower.contains("private key") => {
            leave(SshPrompt::Passphrase { key, again: true }, Vec::new());
            Failure::Passphrase
        }
        _ => Failure::Other,
    }
}

/// The certificate callback's answer for the host key `key` of `host` (as libgit2 connected to
/// it): `Ok` when `known_hosts` lists it; otherwise an error, leaving a prompt.
pub(crate) fn check_host_key(host: &str, key: &[u8]) -> Result<(), git2::Error> {
    let port = CONNECTION.with(|slot| slot.borrow().as_ref().map(|c| c.port));
    let port = port.unwrap_or(22);
    let home = crate::ssh_config::home();
    let files = ssh_known_hosts::default_files(home.as_deref());
    let verdict = ssh_known_hosts::verdict(&files, host, port, key);
    if verdict == HostKeyVerdict::Known {
        return Ok(());
    }
    let key_type = ssh_known_hosts::blob_type(key).unwrap_or("").to_string();
    let fingerprint = ssh_known_hosts::fingerprint(key);
    let (prompt, message) = match verdict {
        HostKeyVerdict::Changed { file, line } => {
            let message = format!(
                "The host key of {host} is not the one {} records (line {line}): this could \
                 be an attack. The connection was refused.",
                file.display()
            );
            (
                SshPrompt::ChangedHostKey {
                    host: host.to_string(),
                    port,
                    key_type,
                    fingerprint,
                    known_hosts: file,
                    line,
                },
                message,
            )
        }
        _ => (
            SshPrompt::UnknownHostKey {
                host: host.to_string(),
                port,
                key_type,
                fingerprint: fingerprint.clone(),
            },
            format!("The host key of {host} ({fingerprint}) is not in known_hosts."),
        ),
    };
    leave(prompt, key.to_vec());
    CONNECTION.with(|slot| {
        if let Some(connection) = slot.borrow_mut().as_mut() {
            connection.host_key_refused = Some(message.clone());
        }
    });
    Err(git2::Error::new(
        git2::ErrorCode::Certificate,
        git2::ErrorClass::Ssh,
        message,
    ))
}

/// One credential to try.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Attempt {
    Agent,
    File(PathBuf),
}

/// The credentials of one SSH sign-in, in OpenSSH's order: the agent, then the identity files.
#[derive(Default)]
pub struct SshKeys {
    connection: Option<u64>,
    attempts: Vec<Attempt>,
    locked: Option<PathBuf>,
    /// The key handed out with a given passphrase: libssh2 reports a wrong passphrase as a
    /// refused key, so a connection that then runs out of keys asks for it again.
    unlocked: Option<PathBuf>,
}

impl SshKeys {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next credential to try for `url` (the remote's, as libgit2 gives it) as `username`;
    /// `agent` makes the agent's. Fails once nothing is left to try. Outside a built-in SSH
    /// connection only the agent is asked.
    pub fn credential(
        &mut self,
        _url: &str,
        username: &str,
        agent: &dyn Fn(&str) -> Result<git2::Cred, git2::Error>,
    ) -> Result<git2::Cred, git2::Error> {
        let current = CONNECTION.with(|slot| {
            slot.borrow()
                .as_ref()
                .map(|c| (c.number, c.host.clone(), c.alias.clone()))
        });
        let Some((number, host, alias)) = current else {
            return agent(username).map_err(|_| git2::Error::from_str(SSH_AGENT_FAILURE_ERROR));
        };
        if self.connection != Some(number) {
            self.connection = Some(number);
            self.locked = None;
            self.unlocked = None;
            self.attempts = attempts(&host, &alias, username);
        }
        while !self.attempts.is_empty() {
            match self.attempts.remove(0) {
                Attempt::Agent => {
                    return agent(username)
                        .map_err(|_| git2::Error::from_str(SSH_AGENT_FAILURE_ERROR))
                }
                Attempt::File(path) => {
                    let Some(file) = inspect(&path).filter(|file| file.usable) else {
                        continue;
                    };
                    let public = path.with_file_name(format!(
                        "{}.pub",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    let public = public.is_file().then_some(public);
                    let passphrase = if file.encrypted {
                        match take_passphrase(&path) {
                            Some(passphrase) => {
                                CONNECTION.with(|slot| {
                                    if let Some(connection) = slot.borrow_mut().as_mut() {
                                        connection.passphrase_tried = Some(path.clone());
                                    }
                                });
                                self.unlocked = Some(path.clone());
                                Some(passphrase)
                            }
                            None => {
                                self.locked.get_or_insert(path);
                                continue;
                            }
                        }
                    } else {
                        None
                    };
                    return git2::Cred::ssh_key(
                        username,
                        public.as_deref(),
                        &path,
                        passphrase.as_deref(),
                    );
                }
            }
        }
        let prompt = match (self.unlocked.take(), self.locked.take()) {
            (Some(key), _) => SshPrompt::Passphrase { key, again: true },
            (None, Some(key)) => SshPrompt::Passphrase { key, again: false },
            (None, None) => return Err(git2::Error::from_str(SSH_AGENT_FAILURE_ERROR)),
        };
        leave(prompt, Vec::new());
        Err(git2::Error::from_str(SSH_KEY_PASSPHRASE_ERROR))
    }
}

/// What to try for `host`: the agent when one runs and `IdentitiesOnly` is off, then its
/// identity files.
fn attempts(host: &SshHost, alias: &str, username: &str) -> Vec<Attempt> {
    let mut attempts = Vec::new();
    if !host.identities_only && agent_running() {
        attempts.push(Attempt::Agent);
    }
    for path in crate::ssh_config::identity_paths(host, alias, username) {
        if !attempts.contains(&Attempt::File(path.clone())) {
            attempts.push(Attempt::File(path));
        }
    }
    attempts
}

/// Whether an agent may be reached. Asking one that isn't there only costs a refused attempt
/// (libgit2 reports a failed agent connection as a refused key).
fn agent_running() -> bool {
    if std::env::var_os("SSH_AUTH_SOCK").is_some_and(|socket| !socket.is_empty()) {
        return true;
    }
    cfg!(windows) && Path::new(r"\\.\pipe\openssh-ssh-agent").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pem_block_gives_its_label_and_body() {
        assert_eq!(
            pem_block("x\n-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\n"),
            Some(("RSA PRIVATE KEY", "\nabc\n"))
        );
        assert_eq!(pem_block("-----BEGIN X-----\nabc\n"), None);
    }

    #[test]
    fn prompts_for_other_keys_and_hosts_stay() {
        let key = PathBuf::from("/nowhere/stays-key");
        let other_key = PathBuf::from("/nowhere/stays-other-key");
        let host = |port: u16| SshPrompt::UnknownHostKey {
            host: "stays.example".into(),
            port,
            key_type: "ssh-ed25519".into(),
            fingerprint: "SHA256:x".into(),
        };
        leave(
            SshPrompt::Passphrase {
                key: key.clone(),
                again: false,
            },
            Vec::new(),
        );
        leave(host(1), Vec::new());
        leave(host(2), Vec::new());
        leave(
            SshPrompt::Passphrase {
                key: other_key.clone(),
                again: false,
            },
            Vec::new(),
        );

        // Other tests leave prompts too: the newest is one of theirs or this one.
        assert!(latest_prompt().is_some());
        assert!(passphrase_prompt(&key).is_some());
        assert!(passphrase_prompt(&other_key).is_some());
        assert_eq!(host_key_prompt("stays.example", 1), Some(host(1)));
        assert_eq!(host_key_prompt("stays.example", 2), Some(host(2)));
    }

    #[test]
    fn each_connection_tries_the_identity_files_afresh() {
        let dir = tempfile::TempDir::new().unwrap();
        let key = dir.path().join("key");
        std::fs::write(
            &key,
            "-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\n",
        )
        .unwrap();
        let host = SshHost {
            host_name: "h".into(),
            port: 22,
            identity_files: vec![key.to_string_lossy().into_owned()],
            identities_only: true,
            ..SshHost::default()
        };
        let no_agent = |_: &str| Err(git2::Error::from_str("no agent"));
        let mut keys = SshKeys::new();

        begin_connection("h", host.clone(), 22);
        assert!(keys.credential("ssh://h/r", "git", &no_agent).is_ok());
        assert!(keys.credential("ssh://h/r", "git", &no_agent).is_err());
        begin_connection("h", host, 22);
        assert!(keys.credential("ssh://h/r", "git", &no_agent).is_ok());
    }

    #[test]
    fn a_failure_naming_the_passphrase_or_private_key_after_one_was_given_asks_again() {
        let key = PathBuf::from("/nowhere/failed-key");
        let tried = || {
            begin_connection("h", SshHost::default(), 22);
            CONNECTION.with(|slot| {
                slot.borrow_mut().as_mut().unwrap().passphrase_tried = Some(key.clone());
            });
        };

        tried();
        assert!(matches!(
            connection_failed("Wrong passphrase"),
            Failure::Passphrase
        ));
        tried();
        assert!(matches!(
            connection_failed("Unable to extract public key from private key file"),
            Failure::Passphrase
        ));
        tried();
        assert!(matches!(
            connection_failed("Failed getting banner"),
            Failure::Other
        ));
    }

    #[test]
    fn a_given_passphrase_answers_its_key_s_prompt_only_and_serves_once() {
        let key = PathBuf::from("/nowhere/given-key");
        let other_key = PathBuf::from("/nowhere/given-other-key");
        for key in [&key, &other_key] {
            leave(
                SshPrompt::Passphrase {
                    key: key.clone(),
                    again: false,
                },
                Vec::new(),
            );
        }

        give_passphrase(&key, "secret");

        assert_eq!(passphrase_prompt(&key), None);
        assert!(passphrase_prompt(&other_key).is_some());
        assert_eq!(take_passphrase(&key).as_deref(), Some("secret"));
        assert_eq!(take_passphrase(&key), None);
    }

    #[test]
    fn pem_labels_name_the_key_and_whether_this_build_reads_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("key");
        let file = |label: &str, header: &str| {
            std::fs::write(
                &path,
                format!("-----BEGIN {label}-----\n{header}abc\n-----END {label}-----\n"),
            )
            .unwrap();
            inspect(&path)
        };
        let key = |kind: Option<&str>, encrypted: bool, usable: bool| {
            Some(KeyFile {
                kind: kind.map(str::to_string),
                encrypted,
                usable,
            })
        };

        assert_eq!(
            file("DSA PRIVATE KEY", ""),
            key(Some("ssh-dss"), false, false)
        );
        assert_eq!(
            file("EC PRIVATE KEY", "Proc-Type: 4,ENCRYPTED\n\n"),
            key(None, true, true)
        );
        assert_eq!(file("PRIVATE KEY", ""), key(None, false, true));
        assert_eq!(file("ENCRYPTED PRIVATE KEY", ""), key(None, true, true));
        assert_eq!(file("CERTIFICATE", ""), None);
    }

    fn ssh_string(bytes: &[u8]) -> Vec<u8> {
        let mut out = (bytes.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(bytes);
        out
    }

    /// An unencrypted OpenSSH-format key file whose public key is of type `kind`.
    fn openssh_key(kind: &str) -> String {
        let mut public = ssh_string(kind.as_bytes());
        public.extend(ssh_string(b"key material"));
        let mut data = b"openssh-key-v1\0".to_vec();
        data.extend(ssh_string(b"none"));
        data.extend(ssh_string(b"none"));
        data.extend(ssh_string(b""));
        data.extend(1u32.to_be_bytes());
        data.extend(ssh_string(&public));
        data.extend(ssh_string(b"private part"));
        format!(
            "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----\n",
            ssh_known_hosts::base64_encode(&data)
        )
    }

    /// An unencrypted PKCS#8 key file whose algorithm is the DER object identifier `oid`.
    fn pkcs8_key(oid: &[u8]) -> String {
        let mut algorithm = vec![0x06, oid.len() as u8];
        algorithm.extend_from_slice(oid);
        algorithm.extend_from_slice(&[0x05, 0x00]);
        let mut body = vec![0x02, 0x01, 0x00, 0x30, algorithm.len() as u8];
        body.extend(algorithm);
        body.extend_from_slice(&[0x04, 0x03, 0x02, 0x01, 0x05]);
        let mut der = vec![0x30, body.len() as u8];
        der.extend(body);
        format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            ssh_known_hosts::base64_encode(&der)
        )
    }

    /// 1.2.840.10040.4.1, `id-dsa`.
    const DSA_OID: [u8; 7] = [0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01];
    /// 1.2.840.113549.1.1.1, `rsaEncryption`.
    const RSA_OID: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

    #[test]
    fn a_dsa_key_in_any_format_is_not_usable_as_libssh2_is_built_without_dsa() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("key");
        let inspected = |text: String| {
            std::fs::write(&path, text).unwrap();
            inspect(&path)
        };

        assert_eq!(
            inspected(openssh_key("ssh-dss")),
            Some(KeyFile {
                kind: Some("ssh-dss".to_string()),
                encrypted: false,
                usable: false,
            })
        );
        assert_eq!(
            inspected(pkcs8_key(&DSA_OID)),
            Some(KeyFile {
                kind: Some("ssh-dss".to_string()),
                encrypted: false,
                usable: false,
            })
        );
    }

    #[test]
    fn keys_of_other_types_stay_usable() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("key");
        let inspected = |text: String| {
            std::fs::write(&path, text).unwrap();
            inspect(&path)
        };

        assert_eq!(
            inspected(openssh_key("ssh-ed25519")),
            Some(KeyFile {
                kind: Some("ssh-ed25519".to_string()),
                encrypted: false,
                usable: true,
            })
        );
        assert_eq!(
            inspected(pkcs8_key(&RSA_OID)),
            Some(KeyFile {
                kind: None,
                encrypted: false,
                usable: true,
            })
        );
    }

    #[test]
    fn a_key_file_over_a_mebibyte_is_not_read() {
        let dir = tempfile::TempDir::new().unwrap();
        let key = "-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\n";
        let padded = |size: usize| format!("{key}{}", "\n".repeat(size - key.len()));
        let path = dir.path().join("key");

        std::fs::write(&path, padded(1 << 20)).unwrap();
        assert_eq!(
            inspect(&path).and_then(|file| file.kind),
            Some("ssh-rsa".into())
        );

        std::fs::write(&path, padded((1 << 20) + 1)).unwrap();
        assert_eq!(inspect(&path), None);
        std::fs::write(&path, padded(2 << 20)).unwrap();
        assert_eq!(inspect(&path), None);
    }

    #[test]
    fn strings_read_with_their_length() {
        let mut reader: &[u8] = &[0, 0, 0, 2, b'a', b'b', 0, 0, 0, 5, b'c'];
        assert_eq!(read_string(&mut reader), Some(b"ab".as_slice()));
        assert_eq!(read_string(&mut reader), None);
    }

    #[test]
    fn prompts_replace_the_one_for_the_same_subject() {
        let key = PathBuf::from("/nowhere/prompt-test-key");
        leave(
            SshPrompt::Passphrase {
                key: key.clone(),
                again: false,
            },
            Vec::new(),
        );
        leave(
            SshPrompt::Passphrase {
                key: key.clone(),
                again: true,
            },
            Vec::new(),
        );
        let count = prompts()
            .iter()
            .filter(|p| matches!(&p.prompt, SshPrompt::Passphrase { key: k, .. } if *k == key))
            .count();
        assert_eq!(count, 1);
        assert_eq!(
            passphrase_prompt(&key),
            Some(SshPrompt::Passphrase { key, again: true })
        );
    }
}
