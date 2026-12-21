//! Git LFS transfers (#1470), as git-lfs makes them, over its batch API with the `basic`
//! transfer adapter: a checkout that writes a Git LFS file whose object isn't in the repository's
//! LFS store downloads it (`fetch_for_checkout`, from `filter_driver`'s smudge), and a push
//! uploads the objects of the commits it sends (`upload_for_push`, from the push's negotiation,
//! where git runs git-lfs's `pre-push`). Within [`batch_checkouts`] (the app's commands, pulls
//! and clones) a checkout's downloads wait for its end and go out together, one batch request
//! per hundred objects, as git-lfs's delayed smudge sends them (#1529).
//!
//! The endpoint is git-lfs's: `lfs.pushurl` (uploads), `lfs.url`, `remote.<name>.lfspushurl`
//! (uploads), `remote.<name>.lfsurl`, each from git's config, then from the work tree's
//! `.lfsconfig`; else the remote's URL (its push URL for uploads) with `.git/info/lfs` (or
//! `/info/lfs` after a `.git`). Like the remote's URL, these decide where the repository's
//! transfers go, so the repository's own config counts. An SSH remote runs
//! `git-lfs-authenticate <path> <operation>` on its server (`ssh_program::run_command`: the SSH
//! program, or the built-in transport with the transfer's SSH credentials), whose answer names
//! the endpoint and its headers; without one, `https://<host>/<path>` is used.
//!
//! The requests go through the thread's [`LfsHost`] (repo-service's reqwest client), each with
//! the proxy and TLS settings of the user's config and git's environment (`network`, never the
//! repository's), and the API requests with `http.extraHeader`. A server that answers `401` gets
//! the remote's credentials: a token saved in Browsitory, else git's credential helpers from the
//! user's config (`credential_helper`, #1464), told `store` once the server took them and `erase`
//! when it refuses them. They are kept for the process for five minutes, as git-lfs asks once per
//! run. A thread without a host transfers nothing (the smudge then writes the pointer).
//!
//! A download is kept only with the pointer's size and SHA-256. Only `basic` transfers and
//! SHA-256 objects; no locking API, no `lfs.storage`, no partial transfers.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use git2::{CredentialType, Oid, Repository};
use serde::{Deserialize, Serialize};

use crate::remote::{CredentialProvider, RemoteAuthMode, RemoteError, MISSING_CREDENTIAL_ERROR};

/// What an HTTP request sends after its headers.
#[derive(Debug)]
pub enum HttpBody {
    Empty,
    Bytes(Vec<u8>),
    /// The `size` bytes of the file at `path`.
    File {
        path: PathBuf,
        size: u64,
    },
}

/// How a request checks the server's certificate: `http.sslVerify`, `http.sslCAInfo` and
/// `http.sslCAPath` from the user's config and git's environment variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpTls {
    pub verify: bool,
    pub ca_file: Option<PathBuf>,
    pub ca_path: Option<PathBuf>,
}

/// One HTTP request of a transfer, with the proxy and TLS settings that apply to its URL.
#[derive(Debug)]
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: HttpBody,
    /// The proxy URL, `None` for none.
    pub proxy: Option<String>,
    pub tls: HttpTls,
    /// How long a read may wait for data before the request fails (`lfs.activitytimeout`);
    /// `None` waits for ever.
    pub activity_timeout: Option<Duration>,
}

/// The status and body of an answer.
pub struct HttpResponse {
    pub status: u16,
    pub body: Box<dyn Read + Send>,
}

/// What a host gives Git LFS transfers: an HTTP client, and the credentials of a remote.
pub trait LfsHost {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, String>;
    /// The provider a fetch of a remote with the sign-in `profile` would get.
    fn credentials(&self, profile: Option<RemoteAuthMode>) -> Box<dyn CredentialProvider + '_>;
}

thread_local! {
    static HOST: RefCell<Option<Arc<dyn LfsHost>>> = const { RefCell::new(None) };
}

/// Makes `host` the one this thread's transfers use; returns the one before.
pub fn set_thread_host(host: Option<Arc<dyn LfsHost>>) -> Option<Arc<dyn LfsHost>> {
    HOST.with(|slot| slot.replace(host))
}

fn thread_host() -> Option<Arc<dyn LfsHost>> {
    HOST.with(|slot| slot.borrow().clone())
}

/// libgit2's `git_credential_userpass_plaintext` (`git2/sys/credential.h`).
#[repr(C)]
struct RawUserPass {
    parent: libgit2_sys::git_cred,
    username: *mut std::ffi::c_char,
    password: *mut std::ffi::c_char,
}

/// The user name and password of a plain-text credential; `None` for another kind.
pub fn user_and_password(credential: &git2::Cred) -> Option<(String, String)> {
    use git2::Binding;
    if credential.credtype() != libgit2_sys::GIT_CREDTYPE_USERPASS_PLAINTEXT {
        return None;
    }
    // SAFETY: a credential of this type is a `git_credential_userpass_plaintext`, alive as long
    // as `credential`; libgit2 copied both strings into it.
    let raw = unsafe { &*credential.raw().cast::<RawUserPass>() };
    let text = |pointer: *mut std::ffi::c_char| {
        if pointer.is_null() {
            String::new()
        } else {
            // SAFETY: a NUL-terminated string owned by the credential.
            unsafe { std::ffi::CStr::from_ptr(pointer) }
                .to_string_lossy()
                .into_owned()
        }
    };
    Some((text(raw.username), text(raw.password)))
}

const MEDIA_TYPE: &str = "application/vnd.git-lfs+json";
/// How long credentials the server took, and an SSH server's answer without an expiry, are kept.
const KEEP: Duration = Duration::from_secs(300);
/// A batch request asks for this many objects at most, as git-lfs's `lfs.transfer.batchSize`.
const BATCH_SIZE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operation {
    Download,
    Upload,
}

impl Operation {
    fn word(self) -> &'static str {
        match self {
            Self::Download => "download",
            Self::Upload => "upload",
        }
    }
}

/// Why a transfer failed: the remote's credentials (the caller may ask the user for them), or
/// anything else.
#[derive(Debug)]
enum Failure {
    Credential(git2::Error),
    Other(String),
}

impl Failure {
    fn message(&self) -> String {
        match self {
            Self::Credential(error) => error.message().to_string(),
            Self::Other(message) => message.clone(),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

/// Where the API of a remote is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Endpoint {
    /// The API's URL, without a trailing `/`.
    url: String,
    /// The SSH remote whose server answers `git-lfs-authenticate`.
    ssh: Option<String>,
}

/// A config value from git's config, else from the work tree's `.lfsconfig`.
fn setting(config: &git2::Config, lfsconfig: Option<&git2::Config>, key: &str) -> Option<String> {
    let read = |config: &git2::Config| {
        config
            .get_string(key)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    read(config).or_else(|| lfsconfig.and_then(read))
}

/// Whether `url` is an SSH remote URL: `ssh://` (and its aliases) or scp-like `[user@]host:path`.
fn is_ssh(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if ["ssh://", "ssh+git://", "git+ssh://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return true;
    }
    if url.contains("://") {
        return false;
    }
    match url.split_once(':') {
        Some((host, _)) => {
            let host = host.rsplit('@').next().unwrap_or(host);
            // `C:\…` is a Windows path, not a host called `C`.
            !host.is_empty() && !host.contains('/') && !host.contains('\\') && host.len() > 1
        }
        None => false,
    }
}

/// git-lfs's endpoint for the clone URL `url`.
fn endpoint_of_url(url: &str, explicit: bool) -> Result<Endpoint, String> {
    let with_suffix = |base: &str| {
        let base = base.trim_end_matches('/');
        if explicit {
            base.to_string()
        } else if base.ends_with(".git") {
            format!("{base}/info/lfs")
        } else {
            format!("{base}.git/info/lfs")
        }
    };
    if is_ssh(url) {
        let target = crate::ssh_program::parse_target(url)?;
        let path = target.path.trim_start_matches('/');
        return Ok(Endpoint {
            url: with_suffix(&format!("https://{}/{path}", target.host)),
            ssh: Some(url.to_string()),
        });
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Ok(Endpoint {
            url: with_suffix(url),
            ssh: None,
        });
    }
    Err(format!(
        "Browsitory doesn't transfer Git LFS files of the remote at '{}': only HTTP(S) and SSH \
         remotes have a Git LFS server.",
        crate::remote::url_without_user_info(url)
    ))
}

/// The endpoint for `operation` on `remote_name` (see the module docs).
fn endpoint(
    repo: &Repository,
    remote_name: &str,
    operation: Operation,
) -> Result<Endpoint, String> {
    let config = crate::remote_url_includes::config(repo).map_err(|error| error.to_string())?;
    let lfsconfig = repo
        .workdir()
        .map(|workdir| workdir.join(".lfsconfig"))
        .filter(|path| path.is_file())
        .and_then(|path| git2::Config::open(&path).ok());
    let mut keys: Vec<String> = Vec::new();
    if operation == Operation::Upload {
        keys.push("lfs.pushurl".to_string());
    }
    keys.push("lfs.url".to_string());
    if operation == Operation::Upload {
        keys.push(format!("remote.{remote_name}.lfspushurl"));
    }
    keys.push(format!("remote.{remote_name}.lfsurl"));
    for key in &keys {
        if let Some(url) = setting(&config, lfsconfig.as_ref(), key) {
            return endpoint_of_url(&url, true);
        }
    }
    let remote = crate::remote_url_includes::find_remote(repo, remote_name)
        .map_err(|error| error.to_string())?;
    let url = match operation {
        Operation::Upload => remote.pushurl().ok().flatten().or(remote.url().ok()),
        Operation::Download => remote.url().ok(),
    }
    .ok_or_else(|| format!("The remote '{remote_name}' has no URL."))?
    .to_string();
    endpoint_of_url(&url, false)
}

/// The remote downloads come from: `remote.lfsdefault`, else the current branch's upstream
/// remote, else `origin`, else the only remote.
fn download_remote(repo: &Repository, config: &git2::Config) -> Option<String> {
    if let Ok(name) = config.get_string("remote.lfsdefault") {
        return Some(name);
    }
    let branch = repo.head().ok().filter(git2::Reference::is_branch);
    if let Some(name) = branch.as_ref().and_then(|head| head.shorthand().ok()) {
        if let Ok(remote) = config.get_string(&format!("branch.{name}.remote")) {
            if remote != "." {
                return Some(remote);
            }
        }
    }
    let remotes = repo.remotes().ok()?;
    let names: Vec<&str> = remotes
        .iter()
        .filter_map(|name| name.ok().flatten())
        .collect();
    if names.contains(&"origin") {
        return Some("origin".to_string());
    }
    match names.as_slice() {
        [only] => Some(only.to_string()),
        _ => None,
    }
}

#[derive(Serialize)]
struct ObjectRef<'a> {
    oid: &'a str,
    size: u64,
}

#[derive(Serialize)]
struct BatchRequest<'a> {
    operation: &'a str,
    transfers: [&'a str; 1],
    objects: Vec<ObjectRef<'a>>,
    hash_algo: &'a str,
}

#[derive(Deserialize)]
struct BatchResponse {
    #[serde(default)]
    transfer: Option<String>,
    #[serde(default)]
    objects: Vec<BatchObject>,
}

#[derive(Deserialize)]
struct BatchObject {
    oid: String,
    #[serde(default)]
    actions: Option<Actions>,
    #[serde(default)]
    error: Option<ObjectError>,
}

#[derive(Deserialize, Default)]
struct Actions {
    download: Option<Action>,
    upload: Option<Action>,
    verify: Option<Action>,
}

#[derive(Deserialize)]
struct Action {
    href: String,
    #[serde(default)]
    header: HashMap<String, String>,
}

#[derive(Deserialize)]
struct ObjectError {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct ServerMessage {
    message: String,
}

#[derive(Deserialize)]
struct SshAnswer {
    #[serde(default)]
    href: Option<String>,
    #[serde(default)]
    header: HashMap<String, String>,
    #[serde(default)]
    expires_in: Option<i64>,
}

/// An SSH server's answer: the API's URL and headers, until `until`.
#[derive(Clone)]
struct SshAuth {
    href: Option<String>,
    headers: Vec<(String, String)>,
    until: Instant,
}

/// The SSH servers' answers, per remote URL and operation.
fn ssh_answers() -> std::sync::MutexGuard<'static, Vec<((String, Operation), SshAuth)>> {
    static ANSWERS: Mutex<Vec<((String, Operation), SshAuth)>> = Mutex::new(Vec::new());
    ANSWERS.lock().unwrap_or_else(|error| error.into_inner())
}

/// An API URL, the user name and password its server took, and until when they are kept.
type Taken = (String, (String, String), Instant);

/// The user names and passwords servers took.
fn taken_credentials() -> std::sync::MutexGuard<'static, Vec<Taken>> {
    static TAKEN: Mutex<Vec<Taken>> = Mutex::new(Vec::new());
    TAKEN.lock().unwrap_or_else(|error| error.into_inner())
}

/// One object to transfer, and the file it was found at (for messages).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pointer {
    oid: String,
    size: u64,
    path: String,
}

/// One transfer with a remote's LFS server.
struct Transfer<'a> {
    host: &'a dyn LfsHost,
    /// The repository's config, for the user's proxy, TLS settings and `http.extraHeader`.
    config: git2::Config,
    remote: String,
    operation: Operation,
    api: String,
    headers: Vec<(String, String)>,
    basic: Option<(String, String)>,
    credentials: &'a mut dyn CredentialProvider,
}

fn status_failure(what: &str, status: u16, body: &[u8]) -> Failure {
    let message = serde_json::from_slice::<ServerMessage>(body)
        .map(|answer| answer.message)
        .unwrap_or_default();
    Failure::Other(if message.is_empty() {
        format!("Git LFS: {what} failed: the server answered {status}.")
    } else {
        format!("Git LFS: {what} failed: the server answered {status}: {message}")
    })
}

fn basic_header(user: &str, password: &str) -> (String, String) {
    (
        "Authorization".to_string(),
        format!(
            "Basic {}",
            crate::ssh_known_hosts::base64_encode(format!("{user}:{password}").as_bytes())
        ),
    )
}

fn same_host(first: &str, second: &str) -> bool {
    match (url::Url::parse(first), url::Url::parse(second)) {
        (Ok(first), Ok(second)) => {
            first.scheme() == second.scheme()
                && first.host_str() == second.host_str()
                && first.port_or_known_default() == second.port_or_known_default()
        }
        _ => false,
    }
}

impl<'a> Transfer<'a> {
    fn start(
        host: &'a dyn LfsHost,
        repo: &Repository,
        remote: &str,
        operation: Operation,
        credentials: &'a mut dyn CredentialProvider,
    ) -> Result<Self, Failure> {
        let config = crate::remote_url_includes::config(repo)
            .and_then(|mut config| config.snapshot())
            .map_err(|error| error.to_string())?;
        let endpoint = endpoint(repo, remote, operation)?;
        let mut transfer = Self {
            host,
            config,
            remote: remote.to_string(),
            operation,
            api: endpoint.url.clone(),
            headers: Vec::new(),
            basic: None,
            credentials,
        };
        if let Some(ssh) = &endpoint.ssh {
            match transfer.ssh_auth(ssh) {
                Ok(auth) => {
                    if let Some(href) = auth.href {
                        transfer.api = href.trim_end_matches('/').to_string();
                    }
                    transfer.headers = auth.headers;
                }
                Err(message) => log::warn!(
                    "Git LFS: git-lfs-authenticate failed on the SSH server ({message}); \
                     trying {} instead",
                    endpoint.url
                ),
            }
        }
        Ok(transfer)
    }

    fn ssh_auth(&mut self, ssh: &str) -> Result<SshAuth, String> {
        let key = (ssh.to_string(), self.operation);
        let now = Instant::now();
        if let Some((_, auth)) = ssh_answers()
            .iter()
            .find(|(known, auth)| *known == key && auth.until > now)
        {
            return Ok(auth.clone());
        }
        let output = crate::ssh_program::run_command(
            ssh,
            crate::ssh_program::RemoteService::LfsAuthenticate(self.operation.word()),
            self.credentials,
        )?;
        let answer: SshAnswer = serde_json::from_slice(&output)
            .map_err(|error| format!("its answer isn't Git LFS's: {error}"))?;
        let keep = answer
            .expires_in
            .filter(|seconds| *seconds > 5)
            .map_or(KEEP, |seconds| Duration::from_secs(seconds as u64 - 5));
        let auth = SshAuth {
            href: answer.href.filter(|href| !href.is_empty()),
            headers: answer.header.into_iter().collect(),
            until: now + keep,
        };
        let mut answers = ssh_answers();
        answers.retain(|(known, _)| *known != key);
        answers.push((key, auth.clone()));
        Ok(auth)
    }

    fn request(
        &self,
        method: &'static str,
        url: &str,
        headers: Vec<(String, String)>,
        body: HttpBody,
    ) -> HttpRequest {
        let tls = crate::network::TlsSettings::read(&self.config);
        HttpRequest {
            method,
            url: url.to_string(),
            headers,
            body,
            proxy: crate::network::proxy_for(&self.config, Some(&self.remote), url),
            tls: HttpTls {
                verify: tls.verify,
                ca_file: tls.ca_file,
                ca_path: tls.ca_path,
            },
            activity_timeout: crate::network::lfs_activity_timeout(&self.config, url),
        }
    }

    fn send(&self, request: HttpRequest) -> Result<(u16, Vec<u8>), Failure> {
        let url = request.url.clone();
        let response = self
            .host
            .send(request)
            .map_err(|error| Failure::Other(format!("Git LFS: couldn't reach {url}: {error}")))?;
        let mut body = Vec::new();
        response
            .body
            .take(16 << 20)
            .read_to_end(&mut body)
            .map_err(|error| {
                Failure::Other(format!("Git LFS: couldn't read from {url}: {error}"))
            })?;
        Ok((response.status, body))
    }

    /// The credentials to try next for the API, after the server refused `self.basic` (or asked
    /// for some): those it took within `KEEP`, else the provider's.
    fn next_basic(&mut self) -> Result<(String, String), Failure> {
        let now = Instant::now();
        if self.basic.is_none() {
            let mut taken = taken_credentials();
            taken.retain(|(_, _, until)| *until > now);
            if let Some((_, credential, _)) = taken.iter().find(|(api, _, _)| *api == self.api) {
                return Ok(credential.clone());
            }
        } else {
            taken_credentials().retain(|(api, _, _)| *api != self.api);
        }
        let parsed = url::Url::parse(&self.api).ok();
        let username = parsed
            .as_ref()
            .map(|url| url.username().to_string())
            .filter(|name| !name.is_empty());
        let url = crate::remote::url_without_user_info(&self.api);
        let credential = self
            .credentials
            .credential(
                &url,
                username.as_deref(),
                CredentialType::USER_PASS_PLAINTEXT,
            )
            .map_err(Failure::Credential)?;
        user_and_password(&credential)
            .ok_or_else(|| Failure::Credential(git2::Error::from_str(MISSING_CREDENTIAL_ERROR)))
    }

    /// One batch request for `objects`.
    fn batch(&mut self, objects: &[Pointer]) -> Result<BatchResponse, Failure> {
        let body = serde_json::to_vec(&BatchRequest {
            operation: self.operation.word(),
            transfers: ["basic"],
            objects: objects
                .iter()
                .map(|object| ObjectRef {
                    oid: &object.oid,
                    size: object.size,
                })
                .collect(),
            hash_algo: "sha256",
        })
        .map_err(|error| error.to_string())?;
        let url = format!("{}/objects/batch", self.api);
        let api_url = crate::remote::url_without_user_info(&url);
        // Asked once without credentials, then with each the provider hands out until the
        // server takes one or the provider has none left.
        for _ in 0..4 {
            let mut headers = vec![
                ("Accept".to_string(), MEDIA_TYPE.to_string()),
                ("Content-Type".to_string(), MEDIA_TYPE.to_string()),
            ];
            for header in crate::network::extra_headers(&self.config, &api_url) {
                if let Some((name, value)) = header.split_once(':') {
                    headers.push((name.trim().to_string(), value.trim().to_string()));
                }
            }
            headers.extend(self.headers.iter().cloned());
            if let Some((user, password)) = &self.basic {
                headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
                headers.push(basic_header(user, password));
            }
            let request = self.request("POST", &api_url, headers, HttpBody::Bytes(body.clone()));
            let (status, answer) = self.send(request)?;
            if status == 401 || (status == 403 && self.basic.is_none()) {
                let next = self.next_basic()?;
                self.basic = Some(next);
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(status_failure("the batch request", status, &answer));
            }
            if let Some(basic) = &self.basic {
                let mut taken = taken_credentials();
                taken.retain(|(api, _, _)| *api != self.api);
                taken.push((self.api.clone(), basic.clone(), Instant::now() + KEEP));
                drop(taken);
                self.credentials.accepted();
            }
            let response: BatchResponse = serde_json::from_slice(&answer).map_err(|error| {
                format!("Git LFS: the server's answer to the batch request isn't valid: {error}")
            })?;
            if let Some(transfer) = &response.transfer {
                if transfer != "basic" {
                    return Err(Failure::Other(format!(
                        "Git LFS: the server chose the '{transfer}' transfer, which Browsitory \
                         doesn't support."
                    )));
                }
            }
            return Ok(response);
        }
        Err(Failure::Credential(git2::Error::from_str(
            MISSING_CREDENTIAL_ERROR,
        )))
    }

    /// Sends one action's request; a `401` from the API's own host is asked again with the
    /// API's credentials, unless the action names its own.
    fn action(
        &self,
        method: &'static str,
        action: &Action,
        extra: &[(String, String)],
        body: impl Fn() -> HttpBody,
    ) -> Result<(u16, Box<dyn Read + Send>), Failure> {
        let mut headers: Vec<(String, String)> = action
            .header
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        headers.extend(extra.iter().cloned());
        let own_authorization = headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("authorization"));
        let send = |headers: Vec<(String, String)>| {
            let request = self.request(method, &action.href, headers, body());
            self.host.send(request).map_err(|error| {
                Failure::Other(format!("Git LFS: couldn't reach {}: {error}", action.href))
            })
        };
        let response = send(headers.clone())?;
        if response.status == 401 && !own_authorization && same_host(&action.href, &self.api) {
            if let Some((user, password)) = &self.basic {
                headers.push(basic_header(user, password));
                let response = send(headers)?;
                return Ok((response.status, response.body));
            }
        }
        Ok((response.status, response.body))
    }

    /// Downloads `objects` into `store` (`<commondir>/lfs`), one batch request per
    /// [`BATCH_SIZE`] of them; each object that failed, with why, as git-lfs carries on past
    /// one. Once `cancel` says so, no further object is asked for or fetched. A failed batch
    /// request fails them all.
    fn download(
        &mut self,
        store: &Path,
        objects: &[Pointer],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<(Pointer, Failure)>, Failure> {
        let mut failed = Vec::new();
        for chunk in objects.chunks(BATCH_SIZE) {
            if cancel() {
                break;
            }
            let response = self.batch(chunk)?;
            for object in chunk {
                if cancel() {
                    break;
                }
                if let Err(failure) = self.download_one(store, object, &response) {
                    failed.push((object.clone(), failure));
                }
            }
        }
        Ok(failed)
    }

    fn download_one(
        &self,
        store: &Path,
        object: &Pointer,
        response: &BatchResponse,
    ) -> Result<(), Failure> {
        let answer = response
            .objects
            .iter()
            .find(|answer| answer.oid == object.oid);
        let action = match answer {
            Some(BatchObject {
                error: Some(error), ..
            }) => {
                return Err(Failure::Other(format!(
                    "Git LFS: the server has no {} ({}): {} ({})",
                    object.path, object.oid, error.message, error.code
                )))
            }
            Some(BatchObject {
                actions:
                    Some(Actions {
                        download: Some(action),
                        ..
                    }),
                ..
            }) => action,
            _ => {
                return Err(Failure::Other(format!(
                    "Git LFS: the server offered no download of {} ({}).",
                    object.path, object.oid
                )))
            }
        };
        let (status, body) = self.action("GET", action, &[], || HttpBody::Empty)?;
        if !(200..300).contains(&status) {
            let mut text = Vec::new();
            let _ = body.take(64 << 10).read_to_end(&mut text);
            return Err(status_failure(
                &format!("downloading {}", object.path),
                status,
                &text,
            ));
        }
        keep_object(store, object, body)?;
        Ok(())
    }

    /// Uploads the objects of `objects` the server doesn't have, from `store`.
    fn upload(&mut self, store: &Path, objects: &[Pointer]) -> Result<(), Failure> {
        for chunk in objects.chunks(BATCH_SIZE) {
            let response = self.batch(chunk)?;
            for object in chunk {
                let Some(answer) = response
                    .objects
                    .iter()
                    .find(|answer| answer.oid == object.oid)
                else {
                    continue;
                };
                if let Some(error) = &answer.error {
                    return Err(Failure::Other(format!(
                        "Git LFS: the server refused {} ({}): {} ({})",
                        object.path, object.oid, error.message, error.code
                    )));
                }
                let Some(actions) = &answer.actions else {
                    continue;
                };
                let Some(upload) = &actions.upload else {
                    continue;
                };
                let path = object_path(store, &object.oid);
                let size = object.size;
                let content_type = [(
                    "Content-Type".to_string(),
                    "application/octet-stream".to_string(),
                )];
                let (status, body) =
                    self.action("PUT", upload, &content_type, || HttpBody::File {
                        path: path.clone(),
                        size,
                    })?;
                if !(200..300).contains(&status) {
                    let mut text = Vec::new();
                    let _ = body.take(64 << 10).read_to_end(&mut text);
                    return Err(status_failure(
                        &format!("uploading {}", object.path),
                        status,
                        &text,
                    ));
                }
                if let Some(verify) = &actions.verify {
                    let json = serde_json::to_vec(&ObjectRef {
                        oid: &object.oid,
                        size,
                    })
                    .map_err(|error| error.to_string())?;
                    let media = [
                        ("Accept".to_string(), MEDIA_TYPE.to_string()),
                        ("Content-Type".to_string(), MEDIA_TYPE.to_string()),
                    ];
                    let (status, body) =
                        self.action("POST", verify, &media, || HttpBody::Bytes(json.clone()))?;
                    if !(200..300).contains(&status) {
                        let mut text = Vec::new();
                        let _ = body.take(64 << 10).read_to_end(&mut text);
                        return Err(status_failure(
                            &format!("verifying {}", object.path),
                            status,
                            &text,
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

fn object_path(store: &Path, oid: &str) -> PathBuf {
    store
        .join("objects")
        .join(&oid[..2])
        .join(&oid[2..4])
        .join(oid)
}

/// Writes `body` to `store` as `object` when it has the pointer's size and SHA-256.
fn keep_object(
    store: &Path,
    object: &Pointer,
    mut body: Box<dyn Read + Send>,
) -> Result<(), String> {
    let temporary = store.join("tmp");
    std::fs::create_dir_all(&temporary)
        .map_err(|error| format!("Git LFS: couldn't create {}: {error}", temporary.display()))?;
    let mut file = tempfile::NamedTempFile::new_in(&temporary).map_err(|error| {
        format!(
            "Git LFS: couldn't write in {}: {error}",
            temporary.display()
        )
    })?;
    let mut hash = <sha2::Sha256 as sha2::Digest>::new();
    let mut written: u64 = 0;
    let mut buffer = vec![0u8; 64 << 10];
    loop {
        let read = body
            .read(&mut buffer)
            .map_err(|error| format!("Git LFS: downloading {} failed: {error}", object.path))?;
        if read == 0 {
            break;
        }
        written += read as u64;
        if written > object.size {
            break;
        }
        sha2::Digest::update(&mut hash, &buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|error| format!("Git LFS: couldn't write {}: {error}", object.path))?;
    }
    let digest: String = sha2::Digest::finalize(hash)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if written != object.size || digest != object.oid {
        return Err(format!(
            "Git LFS: the server sent other content for {} than its pointer names ({}).",
            object.path, object.oid
        ));
    }
    let path = object_path(store, &object.oid);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Git LFS: couldn't create {}: {error}", parent.display()))?;
    }
    file.persist(&path).map_err(|error| {
        format!(
            "Git LFS: couldn't write {}: {}",
            path.display(),
            error.error
        )
    })?;
    Ok(())
}

/// Downloads `objects` into `repo`'s LFS store from its download remote through `host`; each
/// object that failed, with why.
fn download_into_store(
    host: &dyn LfsHost,
    repo: &Repository,
    objects: &[Pointer],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<(Pointer, Failure)>, Failure> {
    let config = crate::remote_url_includes::config(repo).map_err(|error| error.to_string())?;
    let remote = download_remote(repo, &config)
        .ok_or_else(|| "Git LFS: the repository has no remote to download from.".to_string())?;
    let profile = crate::remote::remote_auth_profile(repo, &remote)
        .ok()
        .flatten();
    let mut provider = host.credentials(profile);
    let mut helped = crate::credential_helper::WithHelpers::new(&mut *provider, &config, cancel);
    let mut transfer = Transfer::start(host, repo, &remote, Operation::Download, &mut helped)?;
    transfer.download(&repo.commondir().join("lfs"), objects, cancel)
}

fn log_left_as_pointer(failure: &Failure, path: &str) {
    log::warn!(
        "{}; '{path}' is checked out as its Git LFS pointer",
        failure.message()
    );
}

/// A Git LFS file a checkout within [`batch_checkouts`] wrote as its pointer, its object to be
/// downloaded afterwards.
struct Deferred {
    workdir: PathBuf,
    pointer: Pointer,
    /// The pointer file as the checkout wrote it.
    written: Vec<u8>,
}

thread_local! {
    /// The files the checkouts of this thread's running [`batch_checkouts`] deferred; `None`
    /// outside one.
    static DEFERRED: RefCell<Option<Vec<Deferred>>> = const { RefCell::new(None) };
}

/// Downloads the object `oid` of `size` bytes for `path` into `repo`'s LFS store, from its
/// download remote, through this thread's host; `false` (the reason logged) when it isn't there
/// afterwards. Called by the smudge for an object the store lacks, which wrote `pointer`
/// otherwise. Within [`batch_checkouts`] the download waits for the batch's end (`false`).
pub(crate) fn fetch_for_checkout(
    repo: &Repository,
    oid: &str,
    size: u64,
    path: &str,
    pointer: &[u8],
) -> bool {
    let Some(host) = thread_host() else {
        return false;
    };
    let object = Pointer {
        oid: oid.to_string(),
        size,
        path: path.to_string(),
    };
    let deferred = DEFERRED.with(|slot| match slot.borrow_mut().as_mut() {
        Some(files) => {
            if let Some(workdir) = repo.workdir() {
                files.push(Deferred {
                    workdir: workdir.to_path_buf(),
                    pointer: object.clone(),
                    written: pointer.to_vec(),
                });
            }
            true
        }
        None => false,
    });
    if deferred {
        return false;
    }
    let outcome = download_into_store(&*host, repo, std::slice::from_ref(&object), &|| false)
        .and_then(|failed| match failed.into_iter().next() {
            Some((_, failure)) => Err(failure),
            None => Ok(()),
        });
    match outcome {
        Ok(()) => true,
        Err(failure) => {
            log_left_as_pointer(&failure, path);
            false
        }
    }
}

/// Runs `f` with the Git LFS downloads of its checkouts deferred, as git-lfs's smudge delays
/// them (git's `delay` capability): each file whose object the store lacks is written as its
/// pointer, and once `f` returns the objects are asked for together, one batch request per
/// [`BATCH_SIZE`] objects and repository, and each file still holding the pointer it got is
/// checked out again. `cancel` stops the downloads (the files keep their pointers). Within
/// another `batch_checkouts`, `f` just runs: the outer one downloads.
pub fn batch_checkouts<T>(cancel: &dyn Fn() -> bool, f: impl FnOnce() -> T) -> T {
    let outer = DEFERRED.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_some() {
            return false;
        }
        *slot = Some(Vec::new());
        true
    });
    if !outer {
        return f();
    }
    /// Ends the batch even when `f` panics.
    struct End;
    impl Drop for End {
        fn drop(&mut self) {
            DEFERRED.with(|slot| slot.borrow_mut().take());
        }
    }
    let end = End;
    let value = f();
    let deferred = DEFERRED.with(|slot| slot.borrow_mut().take().unwrap_or_default());
    drop(end);
    complete_deferred(deferred, cancel);
    value
}

fn complete_deferred(deferred: Vec<Deferred>, cancel: &dyn Fn() -> bool) {
    if deferred.is_empty() {
        return;
    }
    let Some(host) = thread_host() else {
        return;
    };
    let mut workdirs: Vec<&Path> = Vec::new();
    for file in &deferred {
        if !workdirs.contains(&file.workdir.as_path()) {
            workdirs.push(&file.workdir);
        }
    }
    for workdir in workdirs {
        if cancel() {
            return;
        }
        // The last pointer a checkout wrote to a path is the one the file may still hold.
        let mut files: Vec<&Deferred> = Vec::new();
        for file in deferred.iter().rev().filter(|file| file.workdir == workdir) {
            if !files
                .iter()
                .any(|known| known.pointer.path == file.pointer.path)
            {
                files.push(file);
            }
        }
        files.reverse();
        complete_in(&*host, workdir, &files, cancel);
    }
}

/// Whether `store` holds a file of `pointer`'s size for its object.
fn in_store(store: &Path, pointer: &Pointer) -> bool {
    std::fs::metadata(object_path(store, &pointer.oid))
        .is_ok_and(|meta| meta.is_file() && meta.len() == pointer.size)
}

/// Downloads the objects of the deferred `files` of the work tree `workdir`, then writes them.
fn complete_in(host: &dyn LfsHost, workdir: &Path, files: &[&Deferred], cancel: &dyn Fn() -> bool) {
    let repo = match Repository::open(workdir) {
        Ok(repo) => repo,
        Err(error) => {
            let failure = Failure::Other(format!("Git LFS: couldn't open the repository: {error}"));
            for file in files {
                log_left_as_pointer(&failure, &file.pointer.path);
            }
            return;
        }
    };
    let store = repo.commondir().join("lfs");
    let mut wanted: Vec<Pointer> = Vec::new();
    for file in files {
        if !in_store(&store, &file.pointer)
            && !wanted.iter().any(|known| known.oid == file.pointer.oid)
        {
            wanted.push(file.pointer.clone());
        }
    }
    if !wanted.is_empty() {
        match download_into_store(host, &repo, &wanted, cancel) {
            Ok(failed) => {
                for (object, failure) in &failed {
                    for file in files.iter().filter(|file| file.pointer.oid == object.oid) {
                        log_left_as_pointer(failure, &file.pointer.path);
                    }
                }
            }
            Err(failure) => {
                for file in files {
                    log_left_as_pointer(&failure, &file.pointer.path);
                }
                return;
            }
        }
    }
    if cancel() {
        return;
    }
    let ready: Vec<&Deferred> = files
        .iter()
        .copied()
        .filter(|file| in_store(&store, &file.pointer))
        .filter(|file| holds(&workdir.join(&file.pointer.path), &file.written))
        .collect();
    check_out_again(&repo, &ready);
}

/// Whether `path` is a file holding exactly `content`.
fn holds(path: &Path, content: &[u8]) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    meta.is_file()
        && meta.len() == content.len() as u64
        && std::fs::read(path).is_ok_and(|found| found == content)
}

/// Writes `files`, which hold the pointers the checkout wrote and whose objects are now in the
/// store, from the store. An index entry that records the file as that pointer gets the new
/// file's size and stat data, as the checkout would have recorded them; where they differ from
/// what libgit2 or git read, the next status hashes the file once (through the clean filter) and
/// refreshes them.
fn check_out_again(repo: &Repository, files: &[&Deferred]) {
    let Some(workdir) = repo.workdir() else {
        return;
    };
    let store = repo.commondir().join("lfs");
    let mut index = repo.index().ok();
    let mut changed = false;
    for file in files {
        if let Err(message) = write_from_store(&store, workdir, file) {
            log::warn!(
                "{message}; '{}' is checked out as its Git LFS pointer",
                file.pointer.path
            );
            continue;
        }
        let Some(index) = index.as_mut() else {
            continue;
        };
        let Some(mut entry) = index.get_path(Path::new(&file.pointer.path), 0) else {
            continue;
        };
        let pointer_id = Oid::hash_object(git2::ObjectType::Blob, &file.written).ok();
        if Some(entry.id) != pointer_id || entry.file_size as usize != file.written.len() {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(workdir.join(&file.pointer.path)) else {
            continue;
        };
        record_stat(&mut entry, &meta);
        changed |= index.add(&entry).is_ok();
    }
    if let Some(mut index) = index.filter(|_| changed) {
        if let Err(error) = index.write() {
            log::warn!("Git LFS: couldn't record the downloaded files in the index: {error}");
        }
    }
}

/// `meta`'s stat data in `entry`, as libgit2's `git_index_entry__init_from_stat` takes it.
fn record_stat(entry: &mut git2::IndexEntry, meta: &std::fs::Metadata) {
    let time = |time: Option<std::time::SystemTime>| {
        let since = time
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .unwrap_or_default();
        git2::IndexTime::new(since.as_secs() as i32, since.subsec_nanos())
    };
    entry.file_size = meta.len() as u32;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        entry.mtime = git2::IndexTime::new(meta.mtime() as i32, meta.mtime_nsec() as u32);
        entry.ctime = git2::IndexTime::new(meta.ctime() as i32, meta.ctime_nsec() as u32);
        entry.dev = meta.rdev() as u32;
        entry.ino = meta.ino() as u32;
        entry.uid = meta.uid();
        entry.gid = meta.gid();
    }
    #[cfg(not(unix))]
    {
        entry.mtime = time(meta.modified().ok());
        entry.ctime = time(meta.created().ok());
        entry.dev = 0;
        entry.ino = 0;
        entry.uid = 0;
        entry.gid = 0;
    }
    let _ = time;
}

/// Replaces the pointer file of `file` with its object from `store`, when the object has the
/// pointer's size and SHA-256; the file keeps its permissions.
fn write_from_store(store: &Path, workdir: &Path, file: &Deferred) -> Result<(), String> {
    let target = workdir.join(&file.pointer.path);
    let folder = target
        .parent()
        .ok_or_else(|| format!("Git LFS: {} has no folder", target.display()))?;
    let mut object = std::fs::File::open(object_path(store, &file.pointer.oid))
        .map_err(|error| format!("Git LFS: couldn't read {}: {error}", file.pointer.oid))?;
    let mut copy = tempfile::NamedTempFile::new_in(folder)
        .map_err(|error| format!("Git LFS: couldn't write in {}: {error}", folder.display()))?;
    let mut hash = <sha2::Sha256 as sha2::Digest>::new();
    let mut written: u64 = 0;
    let mut buffer = vec![0u8; 64 << 10];
    loop {
        let read = object
            .read(&mut buffer)
            .map_err(|error| format!("Git LFS: couldn't read {}: {error}", file.pointer.oid))?;
        if read == 0 {
            break;
        }
        written += read as u64;
        sha2::Digest::update(&mut hash, &buffer[..read]);
        copy.write_all(&buffer[..read])
            .map_err(|error| format!("Git LFS: couldn't write {}: {error}", target.display()))?;
    }
    let digest: String = sha2::Digest::finalize(hash)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if written != file.pointer.size || digest != file.pointer.oid {
        return Err(format!(
            "Git LFS: the stored copy of {} doesn't match its pointer",
            file.pointer.oid
        ));
    }
    if let Ok(meta) = std::fs::metadata(&target) {
        let _ = std::fs::set_permissions(copy.path(), meta.permissions());
    }
    copy.persist(&target).map_err(|error| {
        format!(
            "Git LFS: couldn't write {}: {}",
            target.display(),
            error.error
        )
    })?;
    Ok(())
}

/// Whether `config` runs Git LFS's driver from the user's config (as `git lfs install` sets it
/// up), so the repository's LFS files are cleaned into pointers and git-lfs's `pre-push` would
/// upload them.
fn uses_git_lfs(config: &git2::Config) -> bool {
    crate::external_filter::runnable(config, b"lfs").is_some_and(|driver| {
        driver
            .process
            .as_deref()
            .or(driver.clean.as_deref())
            .is_some_and(|command| crate::external_filter::is_git_lfs(command.as_bytes()))
    })
}

/// The Git LFS pointers in the commits `tips` reach that `hidden` (the remote's refs as the push
/// found them, and its remote-tracking refs) don't: the blobs each such commit adds or changes
/// against its first parent.
fn pushed_pointers(
    repo: &Repository,
    tips: &[Oid],
    hidden: &[Oid],
) -> Result<Vec<Pointer>, git2::Error> {
    let mut walk = repo.revwalk()?;
    for tip in tips {
        walk.push(*tip)?;
    }
    for id in hidden {
        if repo.find_commit(*id).is_ok() {
            walk.hide(*id)?;
        }
    }
    let mut pointers: Vec<Pointer> = Vec::new();
    for id in walk {
        let commit = repo.find_commit(id?)?;
        let tree = commit.tree()?;
        let parent = commit
            .parents()
            .next()
            .map(|parent| parent.tree())
            .transpose()?;
        let diff = repo.diff_tree_to_tree(parent.as_ref(), Some(&tree), None)?;
        for delta in diff.deltas() {
            let file = delta.new_file();
            if file.id().is_zero()
                || file.mode() != git2::FileMode::Blob
                    && file.mode() != git2::FileMode::BlobExecutable
            {
                continue;
            }
            let Ok(blob) = repo.find_blob(file.id()) else {
                continue;
            };
            if blob.size() > crate::external_filter::MAX_POINTER_LEN {
                continue;
            }
            let Some((oid, size)) = crate::external_filter::canonical_pointer(blob.content())
            else {
                continue;
            };
            if pointers.iter().any(|known| known.oid == oid) {
                continue;
            }
            pointers.push(Pointer {
                oid,
                size,
                path: file
                    .path()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            });
        }
    }
    Ok(pointers)
}

/// Uploads the Git LFS objects of what the push `updates` (the remote's current tip and the new
/// one per ref) sends to `remote_name`, as git-lfs's `pre-push` does, when the user's config runs
/// Git LFS and this thread has a host. An object missing from the store refuses the push, as
/// git-lfs does.
pub(crate) fn upload_for_push(
    repo: &Repository,
    remote_name: &str,
    updates: &[(Oid, Oid)],
    credentials: &mut dyn CredentialProvider,
) -> Result<(), RemoteError> {
    let Some(host) = thread_host() else {
        return Ok(());
    };
    let config = crate::remote_url_includes::config(repo)?;
    if !uses_git_lfs(&config) {
        return Ok(());
    }
    let tips: Vec<Oid> = updates
        .iter()
        .map(|(_, new)| *new)
        .filter(|id| !id.is_zero())
        .collect();
    if tips.is_empty() {
        return Ok(());
    }
    let mut hidden: Vec<Oid> = updates
        .iter()
        .map(|(old, _)| *old)
        .filter(|id| !id.is_zero())
        .collect();
    for reference in repo
        .references_glob(&format!("refs/remotes/{remote_name}/*"))?
        .flatten()
    {
        if let Some(id) = reference.target() {
            hidden.push(id);
        }
    }
    let pointers = pushed_pointers(repo, &tips, &hidden)?;
    if pointers.is_empty() {
        return Ok(());
    }
    let store = repo.commondir().join("lfs");
    if let Some(missing) = pointers.iter().find(|pointer| {
        !std::fs::metadata(object_path(&store, &pointer.oid))
            .is_ok_and(|meta| meta.is_file() && meta.len() == pointer.size)
    }) {
        return Err(RemoteError::Lfs(format!(
            "Git LFS: the file of '{}' ({}) isn't in this repository's LFS store, so it can't \
             be uploaded. Nothing was pushed. Download it with 'git lfs fetch --all', or push \
             with git.",
            missing.path, missing.oid
        )));
    }
    let mut transfer = Transfer::start(&*host, repo, remote_name, Operation::Upload, credentials)
        .map_err(failure_to_remote)?;
    transfer
        .upload(&store, &pointers)
        .map_err(failure_to_remote)
}

fn failure_to_remote(failure: Failure) -> RemoteError {
    match failure {
        Failure::Credential(error) => RemoteError::Git(error),
        Failure::Other(message) => RemoteError::Lfs(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_url_gets_git_lfs_s_suffix() {
        assert_eq!(
            endpoint_of_url("https://host/org/repo.git", false)
                .unwrap()
                .url,
            "https://host/org/repo.git/info/lfs"
        );
        assert_eq!(
            endpoint_of_url("https://host/org/repo/", false)
                .unwrap()
                .url,
            "https://host/org/repo.git/info/lfs"
        );
        assert_eq!(
            endpoint_of_url("https://host/custom/lfs/", true)
                .unwrap()
                .url,
            "https://host/custom/lfs"
        );
    }

    #[test]
    fn an_ssh_url_gets_an_https_endpoint_and_its_server_to_ask() {
        assert_eq!(
            endpoint_of_url("git@host.example:org/repo.git", false).unwrap(),
            Endpoint {
                url: "https://host.example/org/repo.git/info/lfs".to_string(),
                ssh: Some("git@host.example:org/repo.git".to_string()),
            }
        );
        assert_eq!(
            endpoint_of_url("ssh://git@host.example:2222/org/repo", false).unwrap(),
            Endpoint {
                url: "https://host.example/org/repo.git/info/lfs".to_string(),
                ssh: Some("ssh://git@host.example:2222/org/repo".to_string()),
            }
        );
    }

    #[test]
    fn a_local_remote_has_no_lfs_server() {
        assert!(endpoint_of_url("/srv/repo.git", false).is_err());
        assert!(endpoint_of_url("file:///srv/repo.git", false).is_err());
        assert!(endpoint_of_url("C:\\repos\\repo.git", false).is_err());
    }

    #[test]
    fn scp_like_urls_are_ssh_and_windows_paths_are_not() {
        assert!(is_ssh("host:repo.git"));
        assert!(is_ssh("user@host:repo.git"));
        assert!(is_ssh("ssh://host/repo.git"));
        assert!(is_ssh("git+ssh://host/repo.git"));
        assert!(!is_ssh("C:/repo.git"));
        assert!(!is_ssh("/srv/repo.git"));
        assert!(!is_ssh("https://host/repo.git"));
        assert!(!is_ssh("./a:b"));
    }

    #[test]
    fn a_plain_text_credential_gives_its_user_and_password() {
        let credential = git2::Cred::userpass_plaintext("user", "secret").unwrap();
        assert_eq!(
            user_and_password(&credential),
            Some(("user".to_string(), "secret".to_string()))
        );
        let agent = git2::Cred::ssh_key_from_agent("git").unwrap();
        assert_eq!(user_and_password(&agent), None);
    }

    #[test]
    fn a_batch_request_is_git_lfs_s() {
        let body = serde_json::to_string(&BatchRequest {
            operation: "download",
            transfers: ["basic"],
            objects: vec![ObjectRef { oid: "ab", size: 3 }],
            hash_algo: "sha256",
        })
        .unwrap();
        assert_eq!(
            body,
            "{\"operation\":\"download\",\"transfers\":[\"basic\"],\"objects\":[{\"oid\":\
             \"ab\",\"size\":3}],\"hash_algo\":\"sha256\"}"
        );
    }

    #[test]
    fn the_same_host_needs_the_same_scheme_host_and_port() {
        assert!(same_host("https://a/x", "https://a:443/y"));
        assert!(!same_host("https://a/x", "http://a/x"));
        assert!(!same_host("https://a/x", "https://b/x"));
        assert!(!same_host("https://a:1/x", "https://a:2/x"));
    }
}
