//! The host of Git LFS transfers (#1470): `git_core::lfs` asks it for HTTP requests (reqwest)
//! and for a remote's credentials (the worker's `CredentialService`).

use std::sync::Arc;

use git_core::lfs::{HttpRequest, HttpResponse, LfsHost};
use git_core::remote::{CredentialProvider, RemoteAuthMode};

use crate::credentials::{CredentialService, CredentialStore, RemoteCredentialProvider};

/// Git LFS's HTTP client and credentials for the transfers of one worker's threads.
pub struct ServiceLfsHost<S: CredentialStore> {
    service: Arc<CredentialService<S>>,
}

impl<S: CredentialStore> ServiceLfsHost<S> {
    pub fn new(service: Arc<CredentialService<S>>) -> Self {
        Self { service }
    }
}

impl<S: CredentialStore> LfsHost for ServiceLfsHost<S> {
    fn send(&self, _request: HttpRequest) -> Result<HttpResponse, String> {
        Err("not implemented".to_string())
    }

    fn credentials(&self, profile: Option<RemoteAuthMode>) -> Box<dyn CredentialProvider + '_> {
        Box::new(RemoteCredentialProvider::new(&self.service, profile))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Arc;

    use git_core::lfs::{HttpBody, HttpRequest, HttpTls, LfsHost};
    use test_support::LfsServer;

    use super::ServiceLfsHost;
    use crate::credentials::{
        CredentialKey, CredentialService, CredentialStore, CredentialStoreError,
    };

    #[derive(Default)]
    struct MemoryStore(std::sync::Mutex<std::collections::HashMap<CredentialKey, String>>);

    impl CredentialStore for MemoryStore {
        fn get(&self, key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
            Ok(self.0.lock().unwrap().get(key).cloned())
        }

        fn set(&self, key: &CredentialKey, token: &str) -> Result<(), CredentialStoreError> {
            self.0
                .lock()
                .unwrap()
                .insert(key.clone(), token.to_string());
            Ok(())
        }

        fn delete(&self, key: &CredentialKey) -> Result<(), CredentialStoreError> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }

    fn host() -> ServiceLfsHost<MemoryStore> {
        crate::pull_requests::install_crypto_provider();
        ServiceLfsHost::new(Arc::new(CredentialService::new(MemoryStore::default())))
    }

    fn request(method: &'static str, url: String, body: HttpBody) -> HttpRequest {
        HttpRequest {
            method,
            url,
            headers: vec![("X-Test".to_string(), "yes".to_string())],
            body,
            proxy: None,
            tls: HttpTls {
                verify: true,
                ca_file: None,
                ca_path: None,
            },
        }
    }

    /// Runs `f` on a thread of its own, as the worker's threads run transfers: reqwest's blocking
    /// client must not run inside the test harness's async context, which it has none of, but a
    /// thread keeps it the same as in the app.
    fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(f).join().unwrap()
    }

    #[test]
    fn a_request_reaches_the_server_with_its_headers_and_body() {
        let server = LfsServer::start(None);
        let url = server.url("org/repo.git/info/lfs/objects/batch");
        let (status, body) = on_thread(move || {
            let response = host()
                .send(request(
                    "POST",
                    url,
                    HttpBody::Bytes(b"{\"operation\":\"download\",\"objects\":[]}".to_vec()),
                ))
                .unwrap();
            let mut body = String::new();
            let mut reader = response.body;
            reader.read_to_string(&mut body).unwrap();
            (response.status, body)
        });

        assert_eq!(status, 200);
        assert!(body.contains("\"objects\":[]"), "{body}");
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/org/repo.git/info/lfs/objects/batch");
        assert_eq!(requests[0].header("x-test"), Some("yes"));
    }

    #[test]
    fn a_file_is_uploaded_with_its_length() {
        let server = LfsServer::start(None);
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("object");
        std::fs::write(&file, b"uploaded bytes").unwrap();
        let url = server.url("objects/abc");
        let status = on_thread(move || {
            host()
                .send(request(
                    "PUT",
                    url,
                    HttpBody::File {
                        path: file,
                        size: 14,
                    },
                ))
                .unwrap()
                .status
        });

        assert_eq!(status, 200);
        assert_eq!(
            server.object("abc").as_deref(),
            Some(&b"uploaded bytes"[..])
        );
        let put = &server.requests()[0];
        assert_eq!(put.header("content-length"), Some("14"));
    }

    #[test]
    fn the_proxy_the_request_names_is_used() {
        let server = LfsServer::start(None);
        let proxy = server.base.clone();
        let status = on_thread(move || {
            let mut through = request(
                "GET",
                "http://lfs.invalid/objects/missing".to_string(),
                HttpBody::Empty,
            );
            through.proxy = Some(proxy);
            host().send(through).unwrap().status
        });

        assert_eq!(status, 404);
        assert_eq!(
            server.requests()[0].target,
            "http://lfs.invalid/objects/missing"
        );
    }

    #[test]
    fn without_a_proxy_the_environment_s_is_not_used() {
        let server = LfsServer::start(None);
        let url = server.url("objects/missing");
        // reqwest reads `http_proxy` itself unless told not to; git_core already applied it.
        let status = on_thread(move || {
            let mut direct = request("GET", url, HttpBody::Empty);
            direct.proxy = None;
            host().send(direct).unwrap().status
        });

        assert_eq!(status, 404);
        assert_eq!(server.requests()[0].target, "/objects/missing");
    }

    #[test]
    fn a_ca_file_that_cannot_be_read_fails_the_request_naming_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let missing = dir.path().join("missing-ca.pem");
        let named = missing.clone();
        let error = on_thread(move || {
            let mut secured = request(
                "GET",
                "https://lfs.invalid/objects/x".to_string(),
                HttpBody::Empty,
            );
            secured.tls.ca_file = Some(named);
            host().send(secured).err().unwrap()
        });

        assert!(error.contains("missing-ca.pem"), "{error}");
    }

    #[test]
    fn a_saved_https_token_is_the_credential_of_a_remote_signed_in_with_one() {
        let service = Arc::new(CredentialService::new(MemoryStore::default()));
        service
            .save_https("https://git.example.test/org/repo.git", "alice", "t0ken")
            .unwrap();
        let host = ServiceLfsHost::new(service);
        let mut provider = host.credentials(Some(git_core::remote::RemoteAuthMode::HttpsToken {
            username: "alice".to_string(),
        }));

        let credential = provider
            .credential(
                "https://git.example.test/org/repo.git/info/lfs",
                None,
                git2::CredentialType::USER_PASS_PLAINTEXT,
            )
            .unwrap();

        assert_eq!(
            git_core::lfs::user_and_password(&credential),
            Some(("alice".to_string(), "t0ken".to_string()))
        );
    }
}
