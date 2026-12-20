//! The host of Git LFS transfers (#1470): `git_core::lfs` asks it for HTTP requests (reqwest)
//! and for a remote's credentials (the worker's `CredentialService`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use git_core::lfs::{HttpBody, HttpRequest, HttpResponse, HttpTls, LfsHost};
use git_core::remote::{CredentialProvider, RemoteAuthMode};

use crate::credentials::{CredentialService, CredentialStore, RemoteCredentialProvider};

/// A proxy and TLS settings, and the client built with them.
type ClientFor = ((Option<String>, HttpTls), reqwest::blocking::Client);

/// Git LFS's HTTP client and credentials for the transfers of one worker's threads.
pub struct ServiceLfsHost<S: CredentialStore> {
    service: Arc<CredentialService<S>>,
    /// A client per proxy and TLS settings, built on first use.
    clients: Mutex<Vec<ClientFor>>,
}

impl<S: CredentialStore> ServiceLfsHost<S> {
    pub fn new(service: Arc<CredentialService<S>>) -> Self {
        Self {
            service,
            clients: Mutex::new(Vec::new()),
        }
    }

    fn client(
        &self,
        proxy: &Option<String>,
        tls: &HttpTls,
    ) -> Result<reqwest::blocking::Client, String> {
        let mut clients = self
            .clients
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some((_, client)) = clients
            .iter()
            .find(|((known_proxy, known_tls), _)| known_proxy == proxy && known_tls == tls)
        {
            return Ok(client.clone());
        }
        let client = build_client(proxy.as_deref(), tls)?;
        clients.push(((proxy.clone(), tls.clone()), client.clone()));
        Ok(client)
    }
}

/// The certificates of a PEM file, as git reads `http.sslCAInfo`.
fn certificates_in(path: &std::path::Path) -> Result<Vec<reqwest::Certificate>, String> {
    let pem = std::fs::read(path)
        .map_err(|error| format!("Couldn't read the CA file {}: {error}", path.display()))?;
    reqwest::Certificate::from_pem_bundle(&pem)
        .map_err(|error| format!("The CA file {} isn't valid: {error}", path.display()))
}

/// A client with `proxy` (none: no proxy, the environment's included) and git's TLS settings:
/// with `http.sslCAInfo` or `http.sslCAPath` only those CAs are trusted, as git trusts them.
fn build_client(proxy: Option<&str>, tls: &HttpTls) -> Result<reqwest::blocking::Client, String> {
    let mut builder = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(None::<Duration>)
        .danger_accept_invalid_certs(!tls.verify);
    builder = match proxy {
        Some(proxy) => builder.proxy(
            reqwest::Proxy::all(proxy)
                .map_err(|error| format!("The proxy '{proxy}' isn't valid: {error}"))?,
        ),
        None => builder.no_proxy(),
    };
    if tls.verify && (tls.ca_file.is_some() || tls.ca_path.is_some()) {
        let mut certificates = Vec::new();
        if let Some(file) = &tls.ca_file {
            certificates.extend(certificates_in(file)?);
        }
        if let Some(folder) = &tls.ca_path {
            let entries = std::fs::read_dir(folder).map_err(|error| {
                format!("Couldn't read the CA folder {}: {error}", folder.display())
            })?;
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    // A folder of hashed links holds other files too; they are skipped, as
                    // OpenSSL skips them.
                    if let Ok(found) = certificates_in(&path) {
                        certificates.extend(found);
                    }
                }
            }
        }
        builder = builder.tls_certs_only(certificates);
    }
    builder
        .build()
        .map_err(|error| format!("Couldn't set up the HTTP client: {error}"))
}

impl<S: CredentialStore> LfsHost for ServiceLfsHost<S> {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let client = self.client(&request.proxy, &request.tls)?;
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|error| error.to_string())?;
        let mut builder = client.request(method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        builder = match request.body {
            HttpBody::Empty => builder,
            HttpBody::Bytes(bytes) => builder.body(bytes),
            HttpBody::File { path, size } => {
                let file = std::fs::File::open(&path)
                    .map_err(|error| format!("Couldn't read {}: {error}", path.display()))?;
                builder.body(reqwest::blocking::Body::sized(file, size))
            }
        };
        let response = builder.send().map_err(|error| {
            let mut message = error.to_string();
            let mut source = std::error::Error::source(&error);
            while let Some(cause) = source {
                message.push_str(": ");
                message.push_str(&cause.to_string());
                source = cause.source();
            }
            message
        })?;
        Ok(HttpResponse {
            status: response.status().as_u16(),
            body: Box::new(response),
        })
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
