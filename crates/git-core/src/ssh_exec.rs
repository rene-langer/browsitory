//! One command on an SSH server over the built-in transport (#1470), for Git LFS's
//! `git-lfs-authenticate`: libgit2's SSH subtransport runs only `git-upload-pack` and
//! `git-receive-pack` and reads git's protocol back, so this talks to libssh2 itself, the
//! library libgit2 is built with (its functions are declared here, as `ssh_program` declares
//! libgit2's own).
//!
//! It signs in as libgit2's transport does for a fetch (#1467): the host, port and user as
//! `~/.ssh/config` resolves them (`ssh_config`), the host key checked by
//! `ssh_keys::check_host_key` against the `known_hosts` files OpenSSH reads (preferring the key
//! types they record for the host, as libgit2 does), then each credential the transfer's
//! provider hands out (`ssh_keys::SshKeys`: the agent, then the identity files) until one is
//! accepted. Output is capped at 1 MiB.

use std::ffi::{c_char, c_int, c_long, c_uint, c_void, CString};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::remote::CredentialProvider;

#[repr(C)]
struct Session {
    _private: [u8; 0],
}
#[repr(C)]
struct Channel {
    _private: [u8; 0],
}
#[repr(C)]
struct Agent {
    _private: [u8; 0],
}
#[repr(C)]
struct AgentPublicKey {
    magic: c_uint,
    node: *mut c_void,
    blob: *mut u8,
    blob_len: usize,
    comment: *mut c_char,
}

#[cfg(unix)]
type Socket = c_int;
#[cfg(all(windows, target_pointer_width = "64"))]
type Socket = u64;
#[cfg(all(windows, target_pointer_width = "32"))]
type Socket = u32;

extern "C" {
    fn libssh2_session_init_ex(
        alloc: *const c_void,
        free: *const c_void,
        realloc: *const c_void,
        abstrakt: *mut c_void,
    ) -> *mut Session;
    fn libssh2_session_free(session: *mut Session) -> c_int;
    fn libssh2_session_set_timeout(session: *mut Session, timeout: c_long);
    fn libssh2_session_method_pref(
        session: *mut Session,
        method_type: c_int,
        prefs: *const c_char,
    ) -> c_int;
    fn libssh2_session_handshake(session: *mut Session, socket: Socket) -> c_int;
    fn libssh2_session_hostkey(
        session: *mut Session,
        len: *mut usize,
        kind: *mut c_int,
    ) -> *const c_char;
    fn libssh2_session_last_error(
        session: *mut Session,
        message: *mut *mut c_char,
        len: *mut c_int,
        want_buf: c_int,
    ) -> c_int;
    fn libssh2_session_disconnect_ex(
        session: *mut Session,
        reason: c_int,
        description: *const c_char,
        lang: *const c_char,
    ) -> c_int;
    fn libssh2_userauth_list(
        session: *mut Session,
        username: *const c_char,
        username_len: c_uint,
    ) -> *mut c_char;
    fn libssh2_userauth_authenticated(session: *mut Session) -> c_int;
    fn libssh2_userauth_publickey_fromfile_ex(
        session: *mut Session,
        username: *const c_char,
        username_len: c_uint,
        public_key: *const c_char,
        private_key: *const c_char,
        passphrase: *const c_char,
    ) -> c_int;
    fn libssh2_agent_init(session: *mut Session) -> *mut Agent;
    fn libssh2_agent_connect(agent: *mut Agent) -> c_int;
    fn libssh2_agent_list_identities(agent: *mut Agent) -> c_int;
    fn libssh2_agent_get_identity(
        agent: *mut Agent,
        store: *mut *mut AgentPublicKey,
        prev: *mut AgentPublicKey,
    ) -> c_int;
    fn libssh2_agent_userauth(
        agent: *mut Agent,
        username: *const c_char,
        identity: *mut AgentPublicKey,
    ) -> c_int;
    fn libssh2_agent_disconnect(agent: *mut Agent) -> c_int;
    fn libssh2_agent_free(agent: *mut Agent);
    fn libssh2_channel_open_ex(
        session: *mut Session,
        channel_type: *const c_char,
        channel_type_len: c_uint,
        window_size: c_uint,
        packet_size: c_uint,
        message: *const c_char,
        message_len: c_uint,
    ) -> *mut Channel;
    fn libssh2_channel_process_startup(
        channel: *mut Channel,
        request: *const c_char,
        request_len: c_uint,
        message: *const c_char,
        message_len: c_uint,
    ) -> c_int;
    fn libssh2_channel_read_ex(
        channel: *mut Channel,
        stream_id: c_int,
        buf: *mut c_char,
        buflen: usize,
    ) -> isize;
    fn libssh2_channel_close(channel: *mut Channel) -> c_int;
    fn libssh2_channel_wait_closed(channel: *mut Channel) -> c_int;
    fn libssh2_channel_get_exit_status(channel: *mut Channel) -> c_int;
    fn libssh2_channel_free(channel: *mut Channel) -> c_int;
}

const METHOD_HOSTKEY: c_int = 1;
const WINDOW_DEFAULT: c_uint = 2 * 1024 * 1024;
const PACKET_DEFAULT: c_uint = 32768;
const DISCONNECT_BY_APPLICATION: c_int = 11;
const OUTPUT_LIMIT: usize = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(60);
/// More attempts than any provider hands out: a provider that keeps answering the same
/// credential can't loop forever.
const MAX_ATTEMPTS: usize = 32;

/// The `user@host:port` and path of the SSH remote `url`, as libgit2's transport connects.
struct Target {
    alias: String,
    host: crate::ssh_config::SshHost,
    port: u16,
    user: String,
}

/// Runs `command` on the server of the SSH remote `url`; its standard output when it exits 0.
pub(crate) fn run(
    url: &str,
    command: &str,
    credentials: &mut dyn CredentialProvider,
) -> Result<Vec<u8>, String> {
    let parsed = crate::ssh_program::parse_target(url)?;
    if parsed.host.is_empty() {
        return Err("The SSH remote's URL names no host.".to_string());
    }
    let host = crate::ssh_config::resolve(&parsed.host);
    let port = parsed.port.unwrap_or(host.port);
    let user = parsed
        .user
        .clone()
        .or_else(|| host.user.clone())
        .unwrap_or_else(|| "git".to_string());
    let target = Target {
        alias: parsed.host.clone(),
        host,
        port,
        user,
    };
    libgit2_sys::init();
    let stream = connect(&target.host.host_name, target.port)?;
    let session = SessionGuard::new()?;
    session.run(&stream, &target, url, command, credentials)
}

fn connect(host: &str, port: u16) -> Result<TcpStream, String> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|error| format!("Couldn't resolve {host}: {error}"))?;
    let mut last = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = Some(error),
        }
    }
    Err(match last {
        Some(error) => format!("Couldn't connect to {host}:{port}: {error}"),
        None => format!("Couldn't resolve {host}"),
    })
}

#[cfg(unix)]
fn socket_of(stream: &TcpStream) -> Socket {
    use std::os::unix::io::AsRawFd;
    stream.as_raw_fd()
}

#[cfg(windows)]
fn socket_of(stream: &TcpStream) -> Socket {
    use std::os::windows::io::AsRawSocket;
    stream.as_raw_socket() as Socket
}

/// A libssh2 session, freed (after a disconnect, once it is connected) when dropped.
struct SessionGuard {
    raw: *mut Session,
    connected: bool,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        // SAFETY: `raw` is the session `new` made, freed only here.
        unsafe {
            if self.connected {
                libssh2_session_disconnect_ex(
                    self.raw,
                    DISCONNECT_BY_APPLICATION,
                    c"done".as_ptr(),
                    c"".as_ptr(),
                );
            }
            libssh2_session_free(self.raw);
        }
    }
}

/// A channel, closed and freed when dropped.
struct ChannelGuard(*mut Channel);

impl Drop for ChannelGuard {
    fn drop(&mut self) {
        // SAFETY: a channel `libssh2_channel_open_ex` made, freed only here.
        unsafe {
            libssh2_channel_free(self.0);
        }
    }
}

impl SessionGuard {
    fn new() -> Result<Self, String> {
        // SAFETY: libssh2 with its default allocator; checked for null.
        let raw = unsafe {
            libssh2_session_init_ex(
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        if raw.is_null() {
            return Err("Couldn't start an SSH session.".to_string());
        }
        Ok(Self {
            raw,
            connected: false,
        })
    }

    fn error(&self, what: &str) -> String {
        let mut message: *mut c_char = std::ptr::null_mut();
        let mut len: c_int = 0;
        // SAFETY: libssh2 points `message` at its own buffer (`want_buf` 0), valid until the
        // next call on this session; copied out at once.
        let text = unsafe {
            libssh2_session_last_error(self.raw, &mut message, &mut len, 0);
            if message.is_null() || len <= 0 {
                String::new()
            } else {
                let bytes = std::slice::from_raw_parts(message.cast::<u8>(), len as usize);
                String::from_utf8_lossy(bytes).into_owned()
            }
        };
        if text.is_empty() {
            what.to_string()
        } else {
            format!("{what}: {text}")
        }
    }

    fn run(
        mut self,
        stream: &TcpStream,
        target: &Target,
        url: &str,
        command: &str,
        credentials: &mut dyn CredentialProvider,
    ) -> Result<Vec<u8>, String> {
        crate::ssh_keys::begin_connection(&target.alias, target.host.clone(), target.port);
        // SAFETY: a live session; the strings live through each call.
        unsafe {
            libssh2_session_set_timeout(self.raw, TIMEOUT.as_millis() as c_long);
            if let Some(prefs) = host_key_preference(&target.host.host_name, target.port) {
                // A preference libssh2 can't take leaves its default order, as without one.
                libssh2_session_method_pref(self.raw, METHOD_HOSTKEY, prefs.as_ptr());
            }
            if libssh2_session_handshake(self.raw, socket_of(stream)) != 0 {
                return Err(self.error("Couldn't start the SSH session"));
            }
        }
        self.connected = true;
        self.check_host_key(&target.host.host_name)?;
        self.sign_in(&target.user, url, credentials)?;
        self.exec(command)
    }

    fn check_host_key(&self, host: &str) -> Result<(), String> {
        let mut len = 0usize;
        let mut kind: c_int = 0;
        // SAFETY: libssh2's own copy of the server's key, valid while the session is.
        let key = unsafe {
            let raw = libssh2_session_hostkey(self.raw, &mut len, &mut kind);
            if raw.is_null() {
                return Err(self.error("The SSH server sent no host key"));
            }
            std::slice::from_raw_parts(raw.cast::<u8>(), len).to_vec()
        };
        crate::ssh_keys::check_host_key(host, &key).map_err(|error| error.message().to_string())
    }

    fn sign_in(
        &self,
        user: &str,
        url: &str,
        credentials: &mut dyn CredentialProvider,
    ) -> Result<(), String> {
        let name = CString::new(user).map_err(|_| "The SSH user name holds a NUL.".to_string())?;
        // SAFETY: a live, connected session; `name` outlives the call. Asking for the methods
        // also tries the "none" method, which a server may accept.
        unsafe {
            libssh2_userauth_list(self.raw, name.as_ptr(), user.len() as c_uint);
            if libssh2_userauth_authenticated(self.raw) != 0 {
                return Ok(());
            }
        }
        for _ in 0..MAX_ATTEMPTS {
            let credential = credentials
                .credential(url, Some(user), git2::CredentialType::SSH_KEY)
                .map_err(|error| error.message().to_string())?;
            let Some(key) = ssh_key(&credential) else {
                return Err("No SSH key to sign in with.".to_string());
            };
            let username = key.username.clone().unwrap_or_else(|| user.to_string());
            let accepted = match &key.private_key {
                Some(private) => self.sign_in_with_file(
                    &username,
                    key.public_key.as_deref(),
                    private,
                    key.passphrase.as_deref(),
                ),
                None => self.sign_in_with_agent(&username),
            };
            if accepted {
                credentials.accepted();
                return Ok(());
            }
        }
        Err(self.error("The SSH server refused every key"))
    }

    fn sign_in_with_file(
        &self,
        user: &str,
        public: Option<&str>,
        private: &str,
        passphrase: Option<&str>,
    ) -> bool {
        let (Ok(name), Ok(private)) = (CString::new(user), CString::new(private)) else {
            return false;
        };
        let public = public.and_then(|public| CString::new(public).ok());
        let passphrase = passphrase.and_then(|passphrase| CString::new(passphrase).ok());
        // SAFETY: a live session; every string outlives the call, null where absent.
        unsafe {
            libssh2_userauth_publickey_fromfile_ex(
                self.raw,
                name.as_ptr(),
                user.len() as c_uint,
                public.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
                private.as_ptr(),
                passphrase.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
            ) == 0
        }
    }

    /// Each identity of the SSH agent in turn, as libgit2's `ssh_agent_auth`.
    fn sign_in_with_agent(&self, user: &str) -> bool {
        let Ok(name) = CString::new(user) else {
            return false;
        };
        // SAFETY: a live session; the agent is freed before returning, and the identities it
        // lists live as long as it.
        unsafe {
            let agent = libssh2_agent_init(self.raw);
            if agent.is_null() {
                return false;
            }
            let mut accepted = false;
            if libssh2_agent_connect(agent) == 0 && libssh2_agent_list_identities(agent) == 0 {
                let mut previous: *mut AgentPublicKey = std::ptr::null_mut();
                loop {
                    let mut current: *mut AgentPublicKey = std::ptr::null_mut();
                    if libssh2_agent_get_identity(agent, &mut current, previous) != 0 {
                        break;
                    }
                    if libssh2_agent_userauth(agent, name.as_ptr(), current) == 0 {
                        accepted = true;
                        break;
                    }
                    previous = current;
                }
            }
            libssh2_agent_disconnect(agent);
            libssh2_agent_free(agent);
            accepted
        }
    }

    fn exec(&self, command: &str) -> Result<Vec<u8>, String> {
        let request =
            CString::new(command).map_err(|_| "The SSH command holds a NUL.".to_string())?;
        // SAFETY: a live, signed-in session; the channel is freed by its guard.
        let channel = unsafe {
            let raw = libssh2_channel_open_ex(
                self.raw,
                c"session".as_ptr(),
                7,
                WINDOW_DEFAULT,
                PACKET_DEFAULT,
                std::ptr::null(),
                0,
            );
            if raw.is_null() {
                return Err(self.error("Couldn't open an SSH channel"));
            }
            ChannelGuard(raw)
        };
        // SAFETY: the channel is live; `request` outlives the call.
        unsafe {
            if libssh2_channel_process_startup(
                channel.0,
                c"exec".as_ptr(),
                4,
                request.as_ptr(),
                command.len() as c_uint,
            ) != 0
            {
                return Err(self.error("The SSH server didn't run the command"));
            }
        }
        let output = self.read_stream(&channel, 0)?;
        let errors = self.read_stream(&channel, 1).unwrap_or_default();
        // SAFETY: the channel is live until its guard drops.
        let status = unsafe {
            libssh2_channel_close(channel.0);
            libssh2_channel_wait_closed(channel.0);
            libssh2_channel_get_exit_status(channel.0)
        };
        if status != 0 {
            let errors = String::from_utf8_lossy(&errors);
            return Err(format!(
                "'{command}' failed on the SSH server (exit code {status}): {}",
                errors.trim()
            ));
        }
        Ok(output)
    }

    fn read_stream(&self, channel: &ChannelGuard, stream: c_int) -> Result<Vec<u8>, String> {
        let mut output = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            // SAFETY: the channel is live; libssh2 writes at most `buffer.len()` bytes.
            let read = unsafe {
                libssh2_channel_read_ex(channel.0, stream, buffer.as_mut_ptr().cast(), buffer.len())
            };
            if read < 0 {
                return Err(self.error("Couldn't read from the SSH server"));
            }
            if read == 0 {
                return Ok(output);
            }
            output.extend_from_slice(&buffer[..read as usize]);
            if output.len() > OUTPUT_LIMIT {
                return Err("The SSH command's output is too long.".to_string());
            }
        }
    }
}

/// The host key types `known_hosts` records for `host` on `port`, best first, as libgit2's
/// `find_hostkey_preference` orders them; `None` when it records none.
fn host_key_preference(host: &str, port: u16) -> Option<CString> {
    let home = crate::ssh_config::home();
    let files = crate::ssh_known_hosts::default_files(home.as_deref());
    let recorded = crate::ssh_known_hosts::recorded_types(&files, host, port);
    let mut prefs: Vec<&str> = Vec::new();
    for (recorded_type, names) in [
        ("ssh-ed25519", &["ssh-ed25519"][..]),
        ("ecdsa-sha2-nistp256", &["ecdsa-sha2-nistp256"][..]),
        ("ecdsa-sha2-nistp384", &["ecdsa-sha2-nistp384"][..]),
        ("ecdsa-sha2-nistp521", &["ecdsa-sha2-nistp521"][..]),
        ("ssh-rsa", &["rsa-sha2-512", "rsa-sha2-256", "ssh-rsa"][..]),
    ] {
        if recorded.iter().any(|kind| kind == recorded_type) {
            prefs.extend_from_slice(names);
        }
    }
    (!prefs.is_empty())
        .then(|| CString::new(prefs.join(",")).ok())
        .flatten()
}

/// What an SSH key credential holds (libgit2's `git_credential_ssh_key`): no private key file
/// means the agent.
#[derive(Debug, PartialEq, Eq)]
struct SshKey {
    username: Option<String>,
    public_key: Option<String>,
    private_key: Option<String>,
    passphrase: Option<String>,
}

#[repr(C)]
struct RawSshKey {
    parent: libgit2_sys::git_cred,
    username: *mut c_char,
    public_key: *mut c_char,
    private_key: *mut c_char,
    passphrase: *mut c_char,
}

fn ssh_key(credential: &git2::Cred) -> Option<SshKey> {
    use git2::Binding;
    if credential.credtype() != libgit2_sys::GIT_CREDTYPE_SSH_KEY {
        return None;
    }
    let text = |raw: *mut c_char| {
        (!raw.is_null()).then(|| {
            // SAFETY: a NUL-terminated string libgit2 copied into the credential.
            unsafe { std::ffi::CStr::from_ptr(raw) }
                .to_string_lossy()
                .into_owned()
        })
    };
    // SAFETY: a credential of type `GIT_CREDTYPE_SSH_KEY` is a `git_credential_ssh_key`
    // (`git2/sys/credential.h`), alive as long as `credential`.
    let raw = unsafe { &*credential.raw().cast::<RawSshKey>() };
    Some(SshKey {
        username: text(raw.username),
        public_key: text(raw.public_key),
        private_key: text(raw.private_key),
        passphrase: text(raw.passphrase),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_file_credential_names_its_files_and_passphrase() {
        let credential = git2::Cred::ssh_key(
            "git",
            Some(std::path::Path::new("/k.pub")),
            std::path::Path::new("/k"),
            Some("secret"),
        )
        .unwrap();

        assert_eq!(
            ssh_key(&credential),
            Some(SshKey {
                username: Some("git".to_string()),
                public_key: Some("/k.pub".to_string()),
                private_key: Some("/k".to_string()),
                passphrase: Some("secret".to_string()),
            })
        );
    }

    #[test]
    fn an_agent_credential_has_no_private_key_file() {
        let credential = git2::Cred::ssh_key_from_agent("git").unwrap();

        let key = ssh_key(&credential).unwrap();

        assert_eq!(key.username.as_deref(), Some("git"));
        assert_eq!(key.private_key, None);
    }

    fn known_hosts_line(host: &str, kind: &str) -> String {
        let mut blob = (kind.len() as u32).to_be_bytes().to_vec();
        blob.extend_from_slice(kind.as_bytes());
        blob.extend_from_slice(&[0, 0, 0, 1, 7]);
        format!(
            "{host} {kind} {}\n",
            crate::ssh_known_hosts::base64_encode(&blob)
        )
    }

    fn preference_with(known_hosts: Option<&str>) -> Option<String> {
        let home = tempfile::TempDir::new().unwrap();
        if let Some(text) = known_hosts {
            std::fs::create_dir(home.path().join(".ssh")).unwrap();
            std::fs::write(home.path().join(".ssh/known_hosts"), text).unwrap();
        }
        crate::ssh_config::with_home(home.path(), || {
            host_key_preference("127.0.0.1", 2222).map(|prefs| prefs.into_string().unwrap())
        })
    }

    #[test]
    fn the_host_key_types_known_hosts_records_come_first_in_libgit2_s_order() {
        let text = known_hosts_line("[127.0.0.1]:2222", "ssh-rsa")
            + &known_hosts_line("[127.0.0.1]:2222", "ssh-ed25519");

        assert_eq!(
            preference_with(Some(&text)).as_deref(),
            Some("ssh-ed25519,rsa-sha2-512,rsa-sha2-256,ssh-rsa")
        );
    }

    #[test]
    fn without_a_recorded_key_libssh2_s_own_order_stays() {
        let other = known_hosts_line("[127.0.0.1]:2223", "ssh-rsa");

        assert_eq!(preference_with(None), None);
        assert_eq!(preference_with(Some(&other)), None);
    }

    struct NoCredentials;

    impl CredentialProvider for NoCredentials {
        fn credential(
            &mut self,
            _url: &str,
            _username: Option<&str>,
            _allowed: git2::CredentialType,
        ) -> Result<git2::Cred, git2::Error> {
            Err(git2::Error::from_str("no credentials"))
        }
    }

    #[test]
    fn a_server_that_isn_t_ssh_fails_with_libssh2_s_reason() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                use std::io::Write;
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            }
        });
        let home = tempfile::TempDir::new().unwrap();

        let error = crate::ssh_config::with_home(home.path(), || {
            run(
                &format!("ssh://git@127.0.0.1:{port}/repo.git"),
                "git-lfs-authenticate repo.git download",
                &mut NoCredentials,
            )
        })
        .unwrap_err();

        let reason = error
            .strip_prefix("Couldn't start the SSH session: ")
            .unwrap_or_else(|| panic!("{error}"));
        assert!(!reason.is_empty(), "{error}");
    }

    #[test]
    fn a_password_credential_is_no_ssh_key() {
        let credential = git2::Cred::userpass_plaintext("user", "password").unwrap();

        assert_eq!(ssh_key(&credential), None);
    }
}
