use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use git_core::forge::ForgeProvider;
use git_core::remote::{
    CredentialProvider, RemoteAuthMode, CREDENTIAL_STORE_FAILURE_ERROR, MISSING_CREDENTIAL_ERROR,
};
use url::Url;

const SERVICE_NAME: &str = "com.browsitory.git";
// Deliberately a different service name than `SERVICE_NAME` above, and the account is further
// namespaced with a `forge:<provider>:` prefix: a saved Git HTTPS transport credential must
// never collide with, or be mistaken for, a forge (GitHub/Bitbucket) API token. See
// `docs/superpowers/specs/2026-08-15-browsitory-phase4-design.md`'s "Pull requests" section.
const FORGE_SERVICE_NAME: &str = "com.browsitory.forge";
const CREDENTIAL_LOOKUP_FAILURE_ERROR: &str = "credential lookup failed";

fn forge_provider_slug(provider: ForgeProvider) -> &'static str {
    match provider {
        ForgeProvider::GitHub => "github",
        ForgeProvider::Bitbucket => "bitbucket",
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CredentialKey {
    pub service: String,
    pub account: String,
}

impl CredentialKey {
    pub fn for_https(url: &str, username: &str) -> Result<Self, CredentialStoreError> {
        let parsed = Url::parse(url).map_err(|_| CredentialStoreError::InvalidHttpsUrl)?;
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(CredentialStoreError::InvalidHttpsUrl);
        }

        let host = parsed
            .host_str()
            .ok_or(CredentialStoreError::InvalidHttpsUrl)?;
        let port = match parsed.port() {
            Some(port) if port != 443 => format!(":{port}"),
            _ => String::new(),
        };

        Ok(Self {
            service: SERVICE_NAME.to_owned(),
            account: format!("https://{host}{port}/{username}"),
        })
    }

    pub fn for_forge(provider: ForgeProvider, account: &str) -> Self {
        Self {
            service: FORGE_SERVICE_NAME.to_owned(),
            account: format!("forge:{}:{account}", forge_provider_slug(provider)),
        }
    }
}

pub struct HttpsCredential {
    pub username: String,
    pub token: String,
}

#[derive(Debug)]
pub enum CredentialStoreError {
    InvalidHttpsUrl,
    Keychain(String),
}

impl fmt::Display for CredentialStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHttpsUrl => formatter.write_str("expected an HTTPS URL without user info"),
            Self::Keychain(diagnostic) => {
                write!(
                    formatter,
                    "the operating-system credential store is unavailable: {diagnostic}"
                )
            }
        }
    }
}

impl std::error::Error for CredentialStoreError {}

pub trait CredentialStore {
    fn get(&self, key: &CredentialKey) -> Result<Option<String>, CredentialStoreError>;
    fn set(&self, key: &CredentialKey, token: &str) -> Result<(), CredentialStoreError>;
    fn delete(&self, key: &CredentialKey) -> Result<(), CredentialStoreError>;
    /// Whether an entry is saved under `key`. The secret never leaves the store's
    /// implementation; a store that can tell without reading it should.
    fn exists(&self, key: &CredentialKey) -> Result<bool, CredentialStoreError> {
        self.get(key).map(|token| token.is_some())
    }
}

// Cfg-gated out (rather than merely unused) under `forge-fixture-override`: `Worker::spawn`
// never constructs this type in that build (see `worker.rs` and `InMemoryCredentialStore`'s doc
// comment below), so removing it from compilation entirely under the feature is a stronger,
// structural guarantee that the E2E binary can't touch the real OS keychain — not just "nothing
// currently calls it," but "the type doesn't exist in this binary" — and it also avoids an
// unused-code warning (which `-D warnings` in CI would turn into a hard failure) for a type that
// really is dead code in that build by design.
#[cfg(not(feature = "forge-fixture-override"))]
pub struct KeyringCredentialStore;

#[cfg(not(feature = "forge-fixture-override"))]
impl KeyringCredentialStore {
    fn entry(&self, key: &CredentialKey) -> Result<keyring::Entry, CredentialStoreError> {
        keyring::Entry::new(&key.service, &key.account)
            .map_err(|error| CredentialStoreError::Keychain(error.to_string()))
    }
}

#[cfg(not(feature = "forge-fixture-override"))]
impl CredentialStore for KeyringCredentialStore {
    fn get(&self, key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
        match self.entry(key)?.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(CredentialStoreError::Keychain(error.to_string())),
        }
    }

    fn set(&self, key: &CredentialKey, token: &str) -> Result<(), CredentialStoreError> {
        self.entry(key)?
            .set_password(token)
            .map_err(|error| CredentialStoreError::Keychain(error.to_string()))
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), CredentialStoreError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(CredentialStoreError::Keychain(error.to_string())),
        }
    }

    // Finds the entry without asking for its secret (the Secret Service sends none then).
    fn exists(&self, key: &CredentialKey) -> Result<bool, CredentialStoreError> {
        match self.entry(key)?.inner.get_credential() {
            Ok(_) | Err(keyring::Error::Ambiguous(_)) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(error) => Err(CredentialStoreError::Keychain(error.to_string())),
        }
    }
}

/// An in-memory `CredentialStore`, used only when this crate is built with the
/// `forge-fixture-override` Cargo feature (see `Cargo.toml`'s doc comment on that feature, and
/// `pull_requests.rs`'s API-base-URL override — this credential-store swap is the same
/// pattern's counterpart for the OS-keychain seam). `e2e/specs/pull-requests.spec.ts` drives
/// the real built binary through WebDriver, including clicking "Save token", and CI's `e2e` job
/// has no session D-Bus secrets service for the real `KeyringCredentialStore` to talk to (the
/// pre-existing `e2e/specs/remote-transfer.spec.ts` already has to tolerate this by asserting
/// an alternation between "credential store unavailable" and success). Swapping this store in
/// for the E2E build means the E2E binary never touches the real OS keychain at all: no CI
/// dependency on a live secrets service, and no risk of an E2E run writing a real token into a
/// developer's actual login keyring.
///
/// NOT enabled by default and must never ship in a release build — `Worker::spawn` (see
/// `worker.rs`) unconditionally constructs a real `KeyringCredentialStore` without this
/// feature, and without the feature this type doesn't exist in the compiled binary at all.
#[cfg(feature = "forge-fixture-override")]
#[derive(Default)]
pub struct InMemoryCredentialStore {
    tokens: std::sync::Mutex<std::collections::HashMap<CredentialKey, String>>,
}

#[cfg(feature = "forge-fixture-override")]
impl CredentialStore for InMemoryCredentialStore {
    fn get(&self, key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
        Ok(self
            .tokens
            .lock()
            .map_err(|error| CredentialStoreError::Keychain(error.to_string()))?
            .get(key)
            .cloned())
    }

    fn set(&self, key: &CredentialKey, token: &str) -> Result<(), CredentialStoreError> {
        self.tokens
            .lock()
            .map_err(|error| CredentialStoreError::Keychain(error.to_string()))?
            .insert(key.clone(), token.to_owned());
        Ok(())
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), CredentialStoreError> {
        self.tokens
            .lock()
            .map_err(|error| CredentialStoreError::Keychain(error.to_string()))?
            .remove(key);
        Ok(())
    }
}

/// What this app process learned about the HTTPS credential store this session, so a
/// background fetch ("Fetch automatically", #440) never makes the operating system ask the user
/// anything. Reading the OS store can prompt (a locked keyring, or macOS asking an unsigned
/// build on every access); a fetch the user started may prompt, a background one must not. So a
/// background fetch reads the store only once something the user did in this process has read
/// or written it successfully (`store_used`), and otherwise uses only the tokens held here from
/// those reads (`tokens`). Process-wide (`CredentialSession::process`): every repository's
/// worker shares it.
#[derive(Clone, Default)]
pub struct CredentialSession(Arc<SessionState>);

#[derive(Default)]
struct SessionState {
    store_used: AtomicBool,
    tokens: Mutex<HashMap<CredentialKey, String>>,
}

impl CredentialSession {
    /// The session every `CredentialService::new` shares in this process.
    pub fn process() -> Self {
        static PROCESS: OnceLock<CredentialSession> = OnceLock::new();
        PROCESS.get_or_init(CredentialSession::default).clone()
    }

    fn tokens(&self) -> std::sync::MutexGuard<'_, HashMap<CredentialKey, String>> {
        self.0
            .tokens
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn store_used(&self) -> bool {
        self.0.store_used.load(Ordering::SeqCst)
    }

    /// The store answered a read or a write: it is unlocked and this app may use it.
    fn record(&self, key: &CredentialKey, token: Option<&str>) {
        self.0.store_used.store(true, Ordering::SeqCst);
        match token {
            Some(token) => {
                self.tokens().insert(key.clone(), token.to_owned());
            }
            None => {
                self.tokens().remove(key);
            }
        }
    }
}

pub struct CredentialService<S: CredentialStore> {
    store: S,
    session: CredentialSession,
}

impl<S: CredentialStore> CredentialService<S> {
    pub fn new(store: S) -> Self {
        Self::with_session(store, CredentialSession::process())
    }

    /// `new` with its own session instead of the process's (tests).
    pub fn with_session(store: S, session: CredentialSession) -> Self {
        Self { store, session }
    }

    pub fn save_https(
        &self,
        url: &str,
        username: &str,
        token: &str,
    ) -> Result<(), CredentialStoreError> {
        let key = CredentialKey::for_https(url, username)?;
        self.store.set(&key, token)?;
        self.session.record(&key, Some(token));
        Ok(())
    }

    pub fn lookup_https(
        &self,
        url: &str,
        username: Option<&str>,
    ) -> Result<Option<HttpsCredential>, CredentialStoreError> {
        let Some(username) = username else {
            return Ok(None);
        };
        let key = CredentialKey::for_https(url, username)?;
        let token = self.store.get(&key)?;
        self.session.record(&key, token.as_deref());
        let Some(token) = token else {
            return Ok(None);
        };

        Ok(Some(HttpsCredential {
            username: username.to_owned(),
            token,
        }))
    }

    /// `lookup_https` for a background fetch: never the first access to the OS store in this
    /// process (see `CredentialSession`). Before anything the user did used the store, only a
    /// token held from such a use is returned, else `None` (the remote is skipped as needing a
    /// credential) without touching the store.
    pub fn lookup_https_without_prompt(
        &self,
        url: &str,
        username: Option<&str>,
    ) -> Result<Option<HttpsCredential>, CredentialStoreError> {
        let Some(username) = username else {
            return Ok(None);
        };
        let key = CredentialKey::for_https(url, username)?;
        if let Some(token) = self.session.tokens().get(&key).cloned() {
            return Ok(Some(HttpsCredential {
                username: username.to_owned(),
                token,
            }));
        }
        if !self.session.store_used() {
            return Ok(None);
        }
        self.lookup_https(url, Some(username))
    }

    /// Whether a token is saved for `url` and `username` (#1031), for the Credentials dialog:
    /// `None` when that can't be told without the OS store possibly asking to unlock it (nothing
    /// the user did used the store in this process yet, see `CredentialSession`) or when the
    /// store fails. A token held from this session answers without a store access; the store's
    /// answer is not held, and the token is never returned.
    pub fn has_https(&self, url: &str, username: &str) -> Option<bool> {
        let Ok(key) = CredentialKey::for_https(url, username) else {
            return Some(false);
        };
        if self.session.tokens().contains_key(&key) {
            return Some(true);
        }
        if !self.session.store_used() {
            return None;
        }
        self.store.exists(&key).ok()
    }

    pub fn forget_https(&self, url: &str, username: &str) -> Result<(), CredentialStoreError> {
        let key = CredentialKey::for_https(url, username)?;
        self.store.delete(&key)?;
        self.session.record(&key, None);
        Ok(())
    }

    /// Saves a forge (GitHub/Bitbucket) API token under its own keychain namespace, separate
    /// from any Git HTTPS transport credential. Never reads or reuses an HTTPS token: the user
    /// must explicitly save a provider token for PR operations.
    pub fn save_forge_token(
        &self,
        provider: ForgeProvider,
        account: &str,
        token: &str,
    ) -> Result<(), CredentialStoreError> {
        let key = CredentialKey::for_forge(provider, account);
        self.store.set(&key, token)
    }

    pub fn lookup_forge_token(
        &self,
        provider: ForgeProvider,
        account: &str,
    ) -> Result<Option<String>, CredentialStoreError> {
        let key = CredentialKey::for_forge(provider, account);
        self.store.get(&key)
    }

    pub fn forget_forge_token(
        &self,
        provider: ForgeProvider,
        account: &str,
    ) -> Result<(), CredentialStoreError> {
        let key = CredentialKey::for_forge(provider, account);
        self.store.delete(&key)
    }
}

pub(crate) trait SshAgent {
    fn credential(&self, username: &str) -> Result<git2::Cred, git2::Error>;
}

pub(crate) struct Libgit2SshAgent;

impl SshAgent for Libgit2SshAgent {
    fn credential(&self, username: &str) -> Result<git2::Cred, git2::Error> {
        git2::Cred::ssh_key_from_agent(username)
    }
}

impl<T: SshAgent + ?Sized> SshAgent for &T {
    fn credential(&self, username: &str) -> Result<git2::Cred, git2::Error> {
        (*self).credential(username)
    }
}

pub(crate) struct RemoteCredentialProvider<'a, S: CredentialStore, A = Libgit2SshAgent> {
    service: &'a CredentialService<S>,
    profile: Option<RemoteAuthMode>,
    ssh_agent: A,
    /// The built-in SSH transport's sign-in: the agent, then the identity files (#1467).
    ssh_keys: git_core::ssh_keys::SshKeys,
    /// A background fetch: HTTPS tokens come from `lookup_https_without_prompt`.
    without_prompt: bool,
}

impl<'a, S: CredentialStore> RemoteCredentialProvider<'a, S, Libgit2SshAgent> {
    pub(crate) fn new(service: &'a CredentialService<S>, profile: Option<RemoteAuthMode>) -> Self {
        Self {
            service,
            profile,
            ssh_agent: Libgit2SshAgent,
            ssh_keys: Default::default(),
            without_prompt: false,
        }
    }

    /// The provider of a background fetch: it never makes the OS credential store prompt (see
    /// `CredentialSession`). The SSH agent never prompts; it is used as for any fetch.
    pub(crate) fn without_prompt(
        service: &'a CredentialService<S>,
        profile: Option<RemoteAuthMode>,
    ) -> Self {
        Self {
            without_prompt: true,
            ..Self::new(service, profile)
        }
    }
}

impl<'a, S: CredentialStore, A: SshAgent> RemoteCredentialProvider<'a, S, A> {
    #[cfg(test)]
    fn with_ssh_agent(
        service: &'a CredentialService<S>,
        profile: Option<RemoteAuthMode>,
        ssh_agent: A,
    ) -> Self {
        Self {
            service,
            profile,
            ssh_agent,
            ssh_keys: Default::default(),
            without_prompt: false,
        }
    }
}

impl<S: CredentialStore, A: SshAgent> RemoteCredentialProvider<'_, S, A> {
    fn ssh_key(&mut self, url: &str, username: Option<&str>) -> Result<git2::Cred, git2::Error> {
        let agent = &self.ssh_agent;
        self.ssh_keys
            .credential(url, username.unwrap_or("git"), &|user| {
                agent.credential(user)
            })
    }
}

impl<S: CredentialStore, A: SshAgent> CredentialProvider for RemoteCredentialProvider<'_, S, A> {
    fn credential(
        &mut self,
        url: &str,
        username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        match &self.profile {
            Some(RemoteAuthMode::HttpsToken { username }) => {
                // libgit2 asks with the URL as configured, which can hold a user name (#1081).
                let url = &git_core::remote::url_without_user_info(url);
                let lookup = if self.without_prompt {
                    self.service
                        .lookup_https_without_prompt(url, Some(username))
                } else {
                    self.service.lookup_https(url, Some(username))
                };
                let credential = match lookup {
                    Ok(Some(credential)) => credential,
                    Ok(None) => return Err(git2::Error::from_str(MISSING_CREDENTIAL_ERROR)),
                    Err(CredentialStoreError::Keychain(_)) => {
                        return Err(git2::Error::from_str(CREDENTIAL_STORE_FAILURE_ERROR))
                    }
                    Err(_) => return Err(git2::Error::from_str(CREDENTIAL_LOOKUP_FAILURE_ERROR)),
                };
                git2::Cred::userpass_plaintext(&credential.username, &credential.token)
            }
            Some(RemoteAuthMode::SshAgent) => self.ssh_key(url, username),
            None if _allowed.is_ssh_key() => self.ssh_key(url, username),
            None if url.starts_with("https://") || url.starts_with("http://") => {
                Err(git2::Error::from_str(MISSING_CREDENTIAL_ERROR))
            }
            None => git2::Cred::default(),
        }
    }

    fn swap_profile(&mut self, profile: Option<RemoteAuthMode>) -> Option<RemoteAuthMode> {
        std::mem::replace(&mut self.profile, profile)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use git_core::forge::ForgeProvider;
    use git_core::remote::{CredentialProvider, RemoteAuthMode, SSH_AGENT_FAILURE_ERROR};

    use super::{
        CredentialKey, CredentialService, CredentialSession, CredentialStore, CredentialStoreError,
        RemoteCredentialProvider, CREDENTIAL_LOOKUP_FAILURE_ERROR, CREDENTIAL_STORE_FAILURE_ERROR,
        MISSING_CREDENTIAL_ERROR,
    };

    #[derive(Default)]
    struct MemoryCredentialStore {
        tokens: RefCell<HashMap<CredentialKey, String>>,
    }

    impl CredentialStore for MemoryCredentialStore {
        fn get(&self, key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
            Ok(self.tokens.borrow().get(key).cloned())
        }

        fn set(&self, key: &CredentialKey, token: &str) -> Result<(), CredentialStoreError> {
            self.tokens
                .borrow_mut()
                .insert(key.clone(), token.to_owned());
            Ok(())
        }

        fn delete(&self, key: &CredentialKey) -> Result<(), CredentialStoreError> {
            self.tokens.borrow_mut().remove(key);
            Ok(())
        }
    }

    #[derive(Default)]
    struct PanicOnGetStore;

    impl CredentialStore for PanicOnGetStore {
        fn get(&self, _key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
            panic!("SSH authentication must not query the credential store");
        }

        fn set(&self, _key: &CredentialKey, _token: &str) -> Result<(), CredentialStoreError> {
            unreachable!("test store is read-only")
        }

        fn delete(&self, _key: &CredentialKey) -> Result<(), CredentialStoreError> {
            unreachable!("test store is read-only")
        }
    }

    struct FailingCredentialStore;

    impl CredentialStore for FailingCredentialStore {
        fn get(&self, _key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
            Err(CredentialStoreError::Keychain(
                "test credential-store failure".to_owned(),
            ))
        }

        fn set(&self, _key: &CredentialKey, _token: &str) -> Result<(), CredentialStoreError> {
            unreachable!("test store is read-only")
        }

        fn delete(&self, _key: &CredentialKey) -> Result<(), CredentialStoreError> {
            unreachable!("test store is read-only")
        }
    }

    #[test]
    fn keychain_error_preserves_the_safe_backend_diagnostic() {
        let error =
            CredentialStoreError::Keychain("CredWrite failed with Windows error 1312".to_owned());

        assert_eq!(
            error.to_string(),
            "the operating-system credential store is unavailable: CredWrite failed with Windows error 1312"
        );
    }

    #[derive(Default)]
    struct RecordingSshAgent {
        usernames: RefCell<Vec<String>>,
    }

    impl super::SshAgent for RecordingSshAgent {
        fn credential(&self, username: &str) -> Result<git2::Cred, git2::Error> {
            self.usernames.borrow_mut().push(username.to_owned());
            Err(git2::Error::from_str("test SSH agent was invoked"))
        }
    }

    // Only compiled with the `forge-fixture-override` feature — without it, `InMemoryCredentialStore`
    // doesn't exist in the crate at all (see its doc comment). Proves the fixture store itself
    // implements the `CredentialStore` contract correctly (get/set/delete, and forge-token
    // namespacing is unaffected by which store backs it) — `Worker::spawn`'s choice of *which*
    // store to construct under this feature is covered separately in `worker.rs`.
    #[cfg(feature = "forge-fixture-override")]
    #[test]
    fn in_memory_credential_store_saves_reads_and_forgets_a_forge_token() {
        let store = super::InMemoryCredentialStore::default();
        let key = CredentialKey::for_forge(ForgeProvider::GitHub, "rene");

        assert!(store.get(&key).unwrap().is_none());
        store.set(&key, "gh-token-123").unwrap();
        assert_eq!(store.get(&key).unwrap().as_deref(), Some("gh-token-123"));
        store.delete(&key).unwrap();
        assert!(store.get(&key).unwrap().is_none());
    }

    #[test]
    fn saves_reads_and_forgets_an_https_token_using_a_non_secret_key() {
        let store = MemoryCredentialStore::default();
        let service = CredentialService::new(store);
        let remote_url = "https://git.example.test/org/repo.git";

        service.save_https(remote_url, "rene", "token-123").unwrap();

        let credential = service
            .lookup_https(remote_url, Some("rene"))
            .unwrap()
            .unwrap();
        assert_eq!(credential.username, "rene");
        assert_eq!(credential.token, "token-123");
        service.forget_https(remote_url, "rene").unwrap();
        assert!(service
            .lookup_https(remote_url, Some("rene"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn forge_token_key_uses_a_service_and_account_distinct_from_the_https_git_key() {
        let forge_key = CredentialKey::for_forge(ForgeProvider::GitHub, "rene");
        let https_key =
            CredentialKey::for_https("https://github.com/acme/widget.git", "rene").unwrap();

        assert_ne!(forge_key.service, https_key.service);
        assert_ne!(forge_key.account, https_key.account);
        assert_eq!(forge_key.service, "com.browsitory.forge");
        assert_eq!(forge_key.account, "forge:github:rene");
    }

    #[test]
    fn forge_token_keys_are_scoped_per_provider() {
        let github_key = CredentialKey::for_forge(ForgeProvider::GitHub, "rene");
        let bitbucket_key = CredentialKey::for_forge(ForgeProvider::Bitbucket, "rene");

        assert_ne!(github_key.account, bitbucket_key.account);
        assert_eq!(bitbucket_key.account, "forge:bitbucket:rene");
    }

    #[test]
    fn saves_reads_and_forgets_a_forge_token_using_the_dedicated_namespace() {
        let store = MemoryCredentialStore::default();
        let service = CredentialService::new(store);

        service
            .save_forge_token(ForgeProvider::GitHub, "rene", "gh-token-123")
            .unwrap();
        assert_eq!(
            service
                .lookup_forge_token(ForgeProvider::GitHub, "rene")
                .unwrap(),
            Some("gh-token-123".to_string())
        );

        service
            .forget_forge_token(ForgeProvider::GitHub, "rene")
            .unwrap();
        assert!(service
            .lookup_forge_token(ForgeProvider::GitHub, "rene")
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_saved_https_credential_is_never_returned_by_the_forge_token_lookup() {
        // A saved Git HTTPS token must never be implicitly reused for PR APIs — the two
        // keychain namespaces must stay fully separate even for the same account string.
        let store = MemoryCredentialStore::default();
        let service = CredentialService::new(store);
        service
            .save_https("https://github.com/acme/widget.git", "rene", "https-token")
            .unwrap();

        assert!(service
            .lookup_forge_token(ForgeProvider::GitHub, "rene")
            .unwrap()
            .is_none());
    }

    #[test]
    fn derives_a_key_without_the_default_https_port() {
        let key =
            CredentialKey::for_https("https://git.example.test:443/org/repo.git", "rene").unwrap();

        assert_eq!(key.service, "com.browsitory.git");
        assert_eq!(key.account, "https://git.example.test/rene");
    }

    #[test]
    fn derives_an_ipv6_key_without_the_default_https_port() {
        let key = CredentialKey::for_https("https://[::1]:443/org/repo.git", "rene").unwrap();

        assert_eq!(key.account, "https://[::1]/rene");
    }

    #[test]
    fn retains_brackets_once_for_an_ipv6_key_with_a_non_default_port() {
        let key =
            CredentialKey::for_https("https://[2001:db8::1]:8443/org/repo.git", "rene").unwrap();

        assert_eq!(key.account, "https://[2001:db8::1]:8443/rene");
    }

    #[test]
    fn retains_a_non_default_https_port_in_the_key() {
        let key =
            CredentialKey::for_https("https://git.example.test:8443/org/repo.git", "rene").unwrap();

        assert_eq!(key.account, "https://git.example.test:8443/rene");
    }

    /// libgit2 asks with the remote's URL, user information included; a remote cloned outside
    /// the app can have a user name in it (#1081). The saved token is still found.
    #[test]
    fn https_provider_finds_the_saved_token_for_a_url_with_user_info() {
        let store = MemoryCredentialStore::default();
        let service = CredentialService::new(store);
        service
            .save_https("https://git.example.test/owner/repo.git", "rene", "token-1")
            .unwrap();
        let mut provider = RemoteCredentialProvider::new(&service, https_profile());

        for url in [
            "https://alice@git.example.test/owner/repo.git",
            "https://alice:wrong@git.example.test/owner/repo.git",
        ] {
            let credential = provider
                .credential(
                    url,
                    Some("alice"),
                    git2::CredentialType::USER_PASS_PLAINTEXT,
                )
                .unwrap_or_else(|error| panic!("{url}: {}", error.message()));
            assert!(credential.has_username());
        }
    }

    #[test]
    fn https_provider_returns_a_plaintext_credential_only_when_the_store_has_a_token() {
        // Removing the lookup or passing a token through any configuration must fail this test.
        let store = MemoryCredentialStore::default();
        let service = CredentialService::new(store);
        let profile = RemoteAuthMode::HttpsToken {
            username: "rene".to_string(),
        };
        let mut provider = RemoteCredentialProvider::new(&service, Some(profile.clone()));

        let missing = match provider.credential(
            "https://git.example.test/owner/repo.git",
            Some("ignored-callback-user"),
            git2::CredentialType::USER_PASS_PLAINTEXT,
        ) {
            Ok(_) => panic!("missing token must reject authentication"),
            Err(error) => error,
        };
        assert_eq!(missing.message(), MISSING_CREDENTIAL_ERROR);

        service
            .save_https(
                "https://git.example.test/owner/repo.git",
                "rene",
                "token-123",
            )
            .unwrap();
        let credential = provider
            .credential(
                "https://git.example.test/owner/repo.git",
                Some("ignored-callback-user"),
                git2::CredentialType::USER_PASS_PLAINTEXT,
            )
            .expect("stored token supplies a libgit2 credential");
        assert!(credential.has_username());
    }

    /// A submodule's push uses its own remote's profile (#1442): the provider takes it for that
    /// push and gives back the superproject's, which it uses again afterwards.
    #[test]
    fn a_provider_uses_a_swapped_in_profile_until_it_is_swapped_back() {
        let service = CredentialService::new(MemoryCredentialStore::default());
        service.save_https(URL, "rene", "token-1").unwrap();
        let mut provider = RemoteCredentialProvider::new(&service, None);
        let ask = |provider: &mut dyn CredentialProvider| {
            provider.credential(URL, None, git2::CredentialType::USER_PASS_PLAINTEXT)
        };
        assert!(ask(&mut provider).is_err());

        let previous = provider.swap_profile(https_profile());
        assert_eq!(previous, None);
        assert!(ask(&mut provider).unwrap().has_username());

        let submodules = provider.swap_profile(previous);
        assert_eq!(submodules, https_profile());
        assert!(ask(&mut provider).is_err());
    }

    /// Counts store reads; `get` answers from `tokens`.
    #[derive(Default)]
    struct CountingStore {
        inner: MemoryCredentialStore,
        gets: std::cell::Cell<usize>,
    }

    impl CredentialStore for CountingStore {
        fn get(&self, key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
            self.gets.set(self.gets.get() + 1);
            self.inner.get(key)
        }

        fn set(&self, key: &CredentialKey, token: &str) -> Result<(), CredentialStoreError> {
            self.inner.set(key, token)
        }

        fn delete(&self, key: &CredentialKey) -> Result<(), CredentialStoreError> {
            self.inner.delete(key)
        }
    }

    const URL: &str = "https://git.example.test/owner/repo.git";

    fn https_profile() -> Option<RemoteAuthMode> {
        Some(RemoteAuthMode::HttpsToken {
            username: "rene".to_string(),
        })
    }

    #[test]
    fn a_background_fetch_skips_an_https_remote_without_touching_a_store_not_used_this_session() {
        // Any read would panic: the background provider must not be the first to ask the store.
        let service =
            CredentialService::with_session(PanicOnGetStore, CredentialSession::default());
        let mut provider = RemoteCredentialProvider::without_prompt(&service, https_profile());

        let error =
            match provider.credential(URL, Some("rene"), git2::CredentialType::USER_PASS_PLAINTEXT)
            {
                Ok(_) => panic!("a background fetch must skip the remote"),
                Err(error) => error,
            };
        assert_eq!(error.message(), MISSING_CREDENTIAL_ERROR);
    }

    #[test]
    fn a_background_fetch_uses_the_store_once_the_user_used_it_this_session() {
        let session = CredentialSession::default();
        let store = CountingStore::default();
        store
            .inner
            .set(&CredentialKey::for_https(URL, "rene").unwrap(), "token-123")
            .unwrap();
        let service = CredentialService::with_session(store, session.clone());

        // A manual fetch reads the store (and may prompt): unchanged.
        let mut manual = RemoteCredentialProvider::new(&service, https_profile());
        manual
            .credential(URL, Some("rene"), git2::CredentialType::USER_PASS_PLAINTEXT)
            .expect("the manual fetch reads the saved token");
        assert_eq!(service.store.gets.get(), 1);

        // The background fetch now uses the token held from that read, without a store access.
        let mut background = RemoteCredentialProvider::without_prompt(&service, https_profile());
        let credential = background
            .credential(URL, Some("rene"), git2::CredentialType::USER_PASS_PLAINTEXT)
            .expect("the background fetch reuses the token");
        assert!(credential.has_username());
        assert_eq!(service.store.gets.get(), 1);

        // Another remote's token isn't held, but the store is known to be unlocked: read it.
        let other = "https://other.example.test/repo.git";
        assert!(service
            .lookup_https_without_prompt(other, Some("rene"))
            .unwrap()
            .is_none());
        assert_eq!(service.store.gets.get(), 2);

        // Forgetting the token drops it from the session too.
        service.forget_https(URL, "rene").unwrap();
        assert!(service
            .lookup_https_without_prompt(URL, Some("rene"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_token_saved_in_the_credentials_dialog_serves_a_background_fetch() {
        let service =
            CredentialService::with_session(CountingStore::default(), CredentialSession::default());
        service.save_https(URL, "rene", "token-456").unwrap();

        let found = service
            .lookup_https_without_prompt(URL, Some("rene"))
            .unwrap()
            .expect("the saved token is held");
        assert_eq!(found.token, "token-456");
        assert_eq!(service.store.gets.get(), 0);
    }

    /// #1031: before anything the user did used the store this session, whether a credential
    /// is saved is unknown, and asking must not touch the store (it could ask to unlock it).
    #[test]
    fn whether_a_credential_is_saved_is_unknown_before_the_store_was_used() {
        let service =
            CredentialService::with_session(PanicOnGetStore, CredentialSession::default());

        assert_eq!(service.has_https(URL, "rene"), None);
    }

    #[test]
    fn a_credential_held_this_session_is_saved_without_a_store_access() {
        let service =
            CredentialService::with_session(CountingStore::default(), CredentialSession::default());
        service.save_https(URL, "rene", "token-456").unwrap();

        assert_eq!(service.has_https(URL, "rene"), Some(true));
        assert_eq!(service.store.gets.get(), 0);
    }

    #[test]
    fn once_the_store_was_used_it_says_whether_a_credential_is_saved() {
        let session = CredentialSession::default();
        let store = CountingStore::default();
        let key = CredentialKey::for_https(URL, "rene").unwrap();
        store.inner.set(&key, "token-123").unwrap();
        let service = CredentialService::with_session(store, session.clone());
        // Another remote's read, as a fetch the user started does: the store answered.
        let other = "https://other.example.test/repo.git";
        assert!(service.lookup_https(other, Some("rene")).unwrap().is_none());
        assert_eq!(service.store.gets.get(), 1);

        assert_eq!(service.has_https(URL, "rene"), Some(true));
        assert_eq!(service.store.gets.get(), 2);
        assert_eq!(service.has_https(URL, "someone-else"), Some(false));
        assert_eq!(service.has_https(other, "rene"), Some(false));
        // Asking keeps no token: the session holds none for it afterwards.
        assert!(!session.tokens().contains_key(&key));
    }

    #[test]
    fn a_forgotten_credential_is_no_longer_saved() {
        let service =
            CredentialService::with_session(CountingStore::default(), CredentialSession::default());
        service.save_https(URL, "rene", "token-456").unwrap();
        service.forget_https(URL, "rene").unwrap();

        assert_eq!(service.has_https(URL, "rene"), Some(false));
    }

    #[test]
    fn a_failing_store_leaves_whether_a_credential_is_saved_unknown() {
        let session = CredentialSession::default();
        session.record(&CredentialKey::for_https(URL, "other").unwrap(), None);
        let service = CredentialService::with_session(FailingCredentialStore, session);

        assert_eq!(service.has_https(URL, "rene"), None);
    }

    /// No credential can be saved for a URL the store has no key for (not HTTPS).
    #[test]
    fn no_credential_is_saved_for_a_url_that_is_not_https() {
        let service =
            CredentialService::with_session(PanicOnGetStore, CredentialSession::default());

        assert_eq!(
            service.has_https("git@example.test:owner/repo.git", "rene"),
            Some(false)
        );
        assert_eq!(
            service.has_https("http://example.test/owner/repo.git", "rene"),
            Some(false)
        );
    }

    #[test]
    fn https_provider_marks_only_an_absent_token_as_missing_credential() {
        let profile = RemoteAuthMode::HttpsToken {
            username: "rene".to_string(),
        };
        let failing_service = CredentialService::new(FailingCredentialStore);
        let mut failing_provider =
            RemoteCredentialProvider::new(&failing_service, Some(profile.clone()));
        let invalid_url_service = CredentialService::new(MemoryCredentialStore::default());
        let mut invalid_url_provider =
            RemoteCredentialProvider::new(&invalid_url_service, Some(profile));

        let store_error = match failing_provider.credential(
            "https://git.example.test/owner/repo.git",
            Some("rene"),
            git2::CredentialType::USER_PASS_PLAINTEXT,
        ) {
            Ok(_) => panic!("keychain failure must reject authentication"),
            Err(error) => error,
        };
        assert_eq!(store_error.message(), CREDENTIAL_STORE_FAILURE_ERROR);

        let invalid_url_error = match invalid_url_provider.credential(
            "http://git.example.test/owner/repo.git",
            Some("rene"),
            git2::CredentialType::USER_PASS_PLAINTEXT,
        ) {
            Ok(_) => panic!("an invalid HTTPS URL must reject authentication"),
            Err(error) => error,
        };
        assert_eq!(invalid_url_error.message(), CREDENTIAL_LOOKUP_FAILURE_ERROR);
    }

    #[test]
    fn provider_without_auth_metadata_marks_an_https_challenge_as_missing_credential() {
        let service = CredentialService::new(MemoryCredentialStore::default());
        let mut provider = RemoteCredentialProvider::new(&service, None);

        let error = match provider.credential(
            "https://git.example.test/owner/repo.git",
            Some("rene"),
            git2::CredentialType::USER_PASS_PLAINTEXT,
        ) {
            Ok(_) => panic!("fresh HTTPS remotes need credentials"),
            Err(error) => error,
        };
        assert_eq!(error.message(), MISSING_CREDENTIAL_ERROR);
    }

    #[test]
    fn provider_without_auth_metadata_allows_non_http_remotes_to_use_defaults() {
        let service = CredentialService::new(MemoryCredentialStore::default());
        let mut provider = RemoteCredentialProvider::new(&service, None);

        provider
            .credential(
                "file:///tmp/remote.git",
                None,
                git2::CredentialType::USER_PASS_PLAINTEXT,
            )
            .expect("local remotes do not need configured credentials");
    }

    #[test]
    fn ssh_provider_uses_the_callback_username_or_git_without_querying_the_store() {
        let store = PanicOnGetStore;
        let service = CredentialService::new(store);
        let profile = RemoteAuthMode::SshAgent;
        let agent = RecordingSshAgent::default();
        let mut provider =
            RemoteCredentialProvider::with_ssh_agent(&service, Some(profile), &agent);

        for username in [Some("alice"), None] {
            let error = match provider.credential(
                "ssh://example.test/owner/repo.git",
                username,
                git2::CredentialType::SSH_KEY,
            ) {
                Ok(_) => panic!("test agent always rejects after recording the username"),
                Err(error) => error,
            };
            assert_eq!(error.message(), SSH_AGENT_FAILURE_ERROR);
        }

        assert_eq!(agent.usernames.into_inner(), ["alice", "git"]);
    }
}
