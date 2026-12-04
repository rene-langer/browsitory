use crate::clone::{https_origin, HttpsCredentialInput, OneShotHttps};
use crate::credentials::{CredentialService, CredentialStore, RemoteCredentialProvider};
use crate::wire::ErrorDto;
use git_core::remote::{url_without_user_info, CredentialProvider, RemoteAuthMode};
use std::cell::{Cell, RefCell};
use std::sync::mpsc::Sender;

use git_core::submodule::{AddSubmoduleOptions, SubmoduleInfo};

use super::{Command, ReadHandle, WorkerHandle};

pub(super) fn list(repo: &git2::Repository, reply: Sender<Result<Vec<SubmoduleInfo>, ErrorDto>>) {
    let result = git_core::submodule::list_submodules(repo).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn init(repo: &git2::Repository, path: String, reply: Sender<Result<(), ErrorDto>>) {
    let result = git_core::submodule::init_submodule(repo, &path).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn update<S: CredentialStore>(
    repo: &git2::Repository,
    credentials: &CredentialService<S>,
    path: String,
    recursive: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let mut provider = SubmoduleCredentials::new(repo, credentials);
    let result = git_core::submodule::update_submodule_with_credentials(
        repo,
        &path,
        recursive,
        &mut provider,
    )
    .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

/// What Add submodule clones and where, and the token typed for it.
pub(super) struct AddRequest {
    pub(super) url: String,
    pub(super) path: String,
    pub(super) branch: Option<String>,
    pub(super) https: Option<HttpsCredentialInput>,
}

/// Replies whether the typed token couldn't be saved once the submodule was added.
pub(super) fn add<S: CredentialStore>(
    repo: &git2::Repository,
    credentials: &CredentialService<S>,
    request: AddRequest,
    reply: Sender<Result<bool, ErrorDto>>,
) {
    let AddRequest {
        url,
        path,
        branch,
        https,
    } = request;
    let options = AddSubmoduleOptions { url, path, branch };
    // The URL the clone fetches from, and whether the server took the typed token.
    let resolved = RefCell::new(String::new());
    let offered = Cell::new(false);
    let result = git_core::submodule::add_submodule(repo, &options, &mut |url| {
        *resolved.borrow_mut() = url.to_string();
        match &https {
            // As Clone with a typed token: offered once, to the URL's own host only.
            Some(input) => Box::new(Offering {
                inner: OneShotHttps::new(input, url),
                offered: &offered,
            }),
            None => Box::new(SubmoduleCredentials::new(repo, credentials)),
        }
    })
    .map(|()| {
        save_offered_token(https.as_ref(), offered.get(), |input| {
            persist_https(repo, credentials, &options.path, &resolved.borrow(), input)
        })
    })
    .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

/// Saves the typed token with `save` only when the server took it (a public repository never
/// asks, so a mistyped token is never saved); whether saving failed.
fn save_offered_token(
    https: Option<&HttpsCredentialInput>,
    offered: bool,
    save: impl FnOnce(&HttpsCredentialInput) -> Result<(), String>,
) -> bool {
    match https {
        Some(input) if offered => save(input).is_err(),
        _ => false,
    }
}

/// [`OneShotHttps`], telling `offered` once it gave the token.
struct Offering<'a> {
    inner: OneShotHttps<'a>,
    offered: &'a Cell<bool>,
}

impl CredentialProvider for Offering<'_> {
    fn credential(
        &mut self,
        url: &str,
        username: Option<&str>,
        allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        let result = self.inner.credential(url, username, allowed);
        self.offered.set(self.inner.offered);
        result
    }
}

/// Submodule fetches authenticate as the remotes on the same host do (#1287): an https URL
/// with the token saved for its scheme, host and port under the user name of a remote there
/// with a token profile (a checked-out submodule's `origin` first, then the superproject's
/// remotes); anything else as a remote without a profile (the SSH agent for SSH).
pub(crate) struct SubmoduleCredentials<'a, S: CredentialStore> {
    service: &'a CredentialService<S>,
    users: Vec<(url::Origin, String)>,
}

impl<'a, S: CredentialStore> SubmoduleCredentials<'a, S> {
    pub(crate) fn new(repo: &git2::Repository, service: &'a CredentialService<S>) -> Self {
        let mut users = Vec::new();
        let submodules = git_core::submodule::list_submodules(repo).unwrap_or_default();
        for workdir in submodules
            .into_iter()
            .filter_map(|submodule| submodule.workdir)
        {
            if let Ok(sub) = git2::Repository::open(workdir) {
                users.extend(https_users(&sub));
            }
        }
        users.extend(https_users(repo));
        Self { service, users }
    }
}

/// The origin of each of `repo`'s remotes with an HTTPS token profile, and its user name.
fn https_users(repo: &git2::Repository) -> Vec<(url::Origin, String)> {
    let remotes = git_core::remote::list_remotes(repo).unwrap_or_default();
    remotes
        .into_iter()
        .filter_map(|remote| {
            let profile = git_core::remote::remote_auth_profile(repo, &remote.name).ok()??;
            let RemoteAuthMode::HttpsToken { username } = profile else {
                return None;
            };
            Some((
                https_origin(&url_without_user_info(&remote.fetch_url))?,
                username,
            ))
        })
        .collect()
}

impl<S: CredentialStore> CredentialProvider for SubmoduleCredentials<'_, S> {
    fn credential(
        &mut self,
        url: &str,
        username: Option<&str>,
        allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        let profile = https_origin(&url_without_user_info(url))
            .and_then(|origin| self.users.iter().find(|(host, _)| *host == origin))
            .map(|(_, username)| RemoteAuthMode::HttpsToken {
                username: username.clone(),
            });
        RemoteCredentialProvider::new(self.service, profile).credential(url, username, allowed)
    }
}

/// The token typed in Add submodule, saved once the submodule at `path` was added and its
/// server took the token, as Clone saves one: the submodule's `origin` gets the HTTPS profile
/// first, so a failure there leaves no keychain entry behind.
pub(crate) fn persist_https<S: CredentialStore>(
    repo: &git2::Repository,
    service: &CredentialService<S>,
    path: &str,
    url: &str,
    input: &HttpsCredentialInput,
) -> Result<(), String> {
    let workdir = repo
        .workdir()
        .ok_or_else(|| "a bare repository has no work tree".to_string())?;
    let sub =
        git2::Repository::open(workdir.join(path.trim())).map_err(|error| error.to_string())?;
    git_core::remote::set_remote_auth_profile(
        &sub,
        "origin",
        RemoteAuthMode::HttpsToken {
            username: input.username.clone(),
        },
    )
    .map_err(|error| error.to_string())?;
    service
        .save_https(&url_without_user_info(url), &input.username, &input.token)
        .map_err(|error| error.to_string())
}

pub(super) fn sync(repo: &git2::Repository, recursive: bool, reply: Sender<Result<(), ErrorDto>>) {
    let result =
        git_core::submodule::sync_submodules(repo, recursive).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn init_all(
    repo: &git2::Repository,
    recursive: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result =
        git_core::submodule::init_all_submodules(repo, recursive).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn update_all<S: CredentialStore>(
    repo: &git2::Repository,
    credentials: &CredentialService<S>,
    recursive: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let mut provider = SubmoduleCredentials::new(repo, credentials);
    let result =
        git_core::submodule::update_all_submodules_with_credentials(repo, recursive, &mut provider)
            .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

impl WorkerHandle {
    pub fn init_submodule(&self, path: String) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::InitSubmodule {
            path,
            reply: reply_tx,
        })
    }

    pub fn update_submodule(&self, path: String, recursive: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::UpdateSubmodule {
            path,
            recursive,
            reply: reply_tx,
        })
    }

    /// Add submodule without a typed token: the SSH agent, or a token saved for the host.
    pub fn add_submodule(
        &self,
        url: String,
        path: String,
        branch: Option<String>,
    ) -> Result<(), ErrorDto> {
        self.add_submodule_with_https(url, path, branch, None)
            .map(|_| ())
    }

    /// Add submodule with the token typed for it (#1287), saved for the submodule's `origin`
    /// once it is added and the server took it; whether saving it failed.
    pub fn add_submodule_with_https(
        &self,
        url: String,
        path: String,
        branch: Option<String>,
        https: Option<HttpsCredentialInput>,
    ) -> Result<bool, ErrorDto> {
        self.request(|reply_tx| Command::AddSubmodule {
            url,
            path,
            branch,
            https,
            reply: reply_tx,
        })
    }

    pub fn sync_submodules(&self, recursive: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::SyncSubmodules {
            recursive,
            reply: reply_tx,
        })
    }

    pub fn init_all_submodules(&self, recursive: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::InitAllSubmodules {
            recursive,
            reply: reply_tx,
        })
    }

    pub fn update_all_submodules(&self, recursive: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::UpdateAllSubmodules {
            recursive,
            reply: reply_tx,
        })
    }
}

impl ReadHandle {
    pub fn list_submodules(&self) -> Result<Vec<SubmoduleInfo>, ErrorDto> {
        self.read(|reply_tx| Command::ListSubmodules { reply: reply_tx })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use git_core::remote::{
        remote_auth_profile, set_remote_auth_profile, CredentialProvider, RemoteAuthMode,
        MISSING_CREDENTIAL_ERROR,
    };

    use super::{persist_https, SubmoduleCredentials};
    use crate::clone::HttpsCredentialInput;
    use crate::credentials::{
        CredentialKey, CredentialService, CredentialSession, CredentialStore, CredentialStoreError,
        RemoteCredentialProvider,
    };

    #[derive(Clone, Default)]
    struct Store(Arc<Mutex<HashMap<CredentialKey, String>>>);

    impl CredentialStore for Store {
        fn get(&self, key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
            Ok(self.0.lock().unwrap().get(key).cloned())
        }
        fn set(&self, key: &CredentialKey, token: &str) -> Result<(), CredentialStoreError> {
            self.0.lock().unwrap().insert(key.clone(), token.to_owned());
            Ok(())
        }
        fn delete(&self, key: &CredentialKey) -> Result<(), CredentialStoreError> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }

    fn service(store: &Store) -> CredentialService<Store> {
        CredentialService::with_session(store.clone(), CredentialSession::default())
    }

    fn sig() -> git2::Signature<'static> {
        git2::Signature::now("T", "t@example.com").unwrap()
    }

    fn repo_with_commit(path: &std::path::Path) -> git2::Repository {
        let repo = git2::Repository::init(path).unwrap();
        std::fs::write(path.join("a.txt"), "a\n").unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(std::path::Path::new("a.txt")).unwrap();
        let tree_id = index.write_tree().unwrap();
        {
            let tree = repo.find_tree(tree_id).unwrap();
            repo.commit(Some("HEAD"), &sig(), &sig(), "a", &tree, &[])
                .unwrap();
        }
        repo
    }

    /// A repository whose `origin` is `url`, with an HTTPS token profile for `username`.
    fn with_origin(dir: &std::path::Path, url: &str, username: &str) -> git2::Repository {
        let repo = repo_with_commit(dir);
        repo.remote("origin", url).unwrap();
        let profile = RemoteAuthMode::HttpsToken {
            username: username.to_string(),
        };
        set_remote_auth_profile(&repo, "origin", profile).unwrap();
        repo
    }

    /// `dir` with a commit and `source` (a repository with a commit) added as the submodule
    /// at `path`.
    fn with_submodule(
        dir: &std::path::Path,
        source: &std::path::Path,
        path: &str,
    ) -> git2::Repository {
        repo_with_commit(source);
        let repo = repo_with_commit(dir);
        let options = git_core::submodule::AddSubmoduleOptions {
            url: source.to_string_lossy().replace('\\', "/"),
            path: path.into(),
            branch: None,
        };
        let none = service(&Store::default());
        git_core::submodule::add_submodule(&repo, &options, &mut |_| {
            Box::new(RemoteCredentialProvider::new(&none, None))
        })
        .unwrap();
        repo
    }

    fn ask(provider: &mut impl CredentialProvider, url: &str) -> Result<(), String> {
        provider
            .credential(url, None, git2::CredentialType::USER_PASS_PLAINTEXT)
            .map(|_| ())
            .map_err(|error| error.message().to_string())
    }

    /// An https submodule on the host of a remote with a token profile gets the token saved
    /// for that host and user; another host or port, plain http, or no saved token is a
    /// missing credential.
    #[test]
    fn uses_the_token_saved_for_a_remote_on_the_submodules_host() {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = with_origin(dir.path(), "https://example.test/org/super.git", "alice");
        let store = Store::default();
        let service = service(&store);
        let mut provider = SubmoduleCredentials::new(&repo, &service);
        let child = "https://example.test/org/child.git";
        let missing = Err(MISSING_CREDENTIAL_ERROR.to_string());

        assert_eq!(ask(&mut provider, child), missing);
        service.save_https(child, "alice", "tok").unwrap();
        assert_eq!(ask(&mut provider, child), Ok(()));
        assert_eq!(
            ask(&mut provider, "https://alice@example.test/x.git"),
            Ok(())
        );
        assert_eq!(
            ask(&mut provider, "https://other.test/org/child.git"),
            missing
        );
        assert_eq!(
            ask(&mut provider, "https://example.test:8443/org/child.git"),
            missing
        );
        assert_eq!(
            ask(&mut provider, "http://example.test/org/child.git"),
            missing
        );
    }

    /// A checked-out submodule's own `origin` profile counts too: a token saved there (Add
    /// submodule with a token) serves its next update.
    #[test]
    fn uses_the_profile_of_a_checked_out_submodules_origin() {
        let source = tempfile::TempDir::new().unwrap();
        let dir = tempfile::TempDir::new().unwrap();
        let repo = with_submodule(dir.path(), source.path(), "child");
        let sub = git2::Repository::open(dir.path().join("child")).unwrap();
        sub.remote_set_url("origin", "https://sub.test/org/child.git")
            .unwrap();
        let profile = RemoteAuthMode::HttpsToken {
            username: "bob".into(),
        };
        set_remote_auth_profile(&sub, "origin", profile).unwrap();
        let store = Store::default();
        let service = service(&store);
        service
            .save_https("https://sub.test/org/child.git", "bob", "tok")
            .unwrap();
        let mut provider = SubmoduleCredentials::new(&repo, &service);

        assert_eq!(ask(&mut provider, "https://sub.test/org/child.git"), Ok(()));
    }

    /// SSH gets the agent credential, as a remote without a profile does, even on the host of a
    /// remote with a token profile.
    #[test]
    fn ssh_gets_the_agent_credential() {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = with_origin(dir.path(), "https://example.test/org/super.git", "alice");
        let store = Store::default();
        let service = service(&store);
        let mut provider = SubmoduleCredentials::new(&repo, &service);

        let credential = provider
            .credential(
                "ssh://git@example.test/org/child.git",
                Some("git"),
                git2::CredentialType::SSH_KEY,
            )
            .unwrap();

        // libgit2's credential type is a C enum: `i32` on Windows, `u32` elsewhere.
        assert_eq!(
            i64::from(credential.credtype()),
            i64::from(git2::CredentialType::SSH_KEY.bits())
        );
    }

    /// The typed token is saved only when the server took it; a failed save is reported.
    #[test]
    fn saves_the_typed_token_only_once_the_server_took_it() {
        let input = HttpsCredentialInput {
            username: "alice".into(),
            token: "tok".into(),
        };
        let saved = std::cell::RefCell::new(Vec::new());
        let save = |result: Result<(), String>| {
            let saved = &saved;
            move |input: &HttpsCredentialInput| {
                saved.borrow_mut().push(input.username.clone());
                result
            }
        };

        assert!(!super::save_offered_token(None, true, save(Ok(()))));
        assert!(!super::save_offered_token(
            Some(&input),
            false,
            save(Ok(()))
        ));
        assert!(saved.borrow().is_empty());
        assert!(!super::save_offered_token(Some(&input), true, save(Ok(()))));
        assert!(super::save_offered_token(
            Some(&input),
            true,
            save(Err("locked".into()))
        ));
        assert_eq!(*saved.borrow(), ["alice", "alice"]);
    }

    /// `Offering` tells once the token went out: only to the URL's own https host.
    #[test]
    fn offering_tells_when_the_token_went_out() {
        let input = HttpsCredentialInput {
            username: "alice".into(),
            token: "tok".into(),
        };
        let offered = std::cell::Cell::new(false);
        let mut provider = super::Offering {
            inner: crate::clone::OneShotHttps::new(&input, "https://example.test/org/child.git"),
            offered: &offered,
        };

        assert_eq!(
            ask(&mut provider, "https://other.test/org/child.git"),
            Err(MISSING_CREDENTIAL_ERROR.to_string())
        );
        assert!(!offered.get());
        assert_eq!(
            ask(&mut provider, "https://example.test/org/child.git"),
            Ok(())
        );
        assert!(offered.get());
    }

    /// The typed token goes to the keychain under the submodule's URL (without user
    /// information) and the submodule's `origin` gets the HTTPS profile.
    #[test]
    fn persist_saves_the_token_and_sets_the_submodules_origin_profile() {
        let source = tempfile::TempDir::new().unwrap();
        let dir = tempfile::TempDir::new().unwrap();
        let repo = with_submodule(dir.path(), source.path(), "libs/child");
        let store = Store::default();
        let input = HttpsCredentialInput {
            username: "alice".into(),
            token: "tok".into(),
        };

        persist_https(
            &repo,
            &service(&store),
            "libs/child",
            "https://alice@example.test/org/child.git",
            &input,
        )
        .unwrap();

        let key = CredentialKey::for_https("https://example.test/org/child.git", "alice").unwrap();
        assert_eq!(
            store.0.lock().unwrap().get(&key).map(String::as_str),
            Some("tok")
        );
        let sub = git2::Repository::open(dir.path().join("libs/child")).unwrap();
        assert_eq!(
            remote_auth_profile(&sub, "origin").unwrap(),
            Some(RemoteAuthMode::HttpsToken {
                username: "alice".into()
            })
        );
        assert_eq!(remote_auth_profile(&repo, "origin").unwrap(), None);
    }
}
