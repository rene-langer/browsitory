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
    /// The token typed for a clone, for its Git LFS server.
    typed: Option<TypedToken>,
}

/// A token typed in the clone dialog: kept in memory for the clone, as the clone keeps it, and
/// offered only to the clone URL's scheme, host and port (#1126).
struct TypedToken {
    origin: url::Origin,
    username: String,
    token: String,
}

impl<S: CredentialStore> ServiceLfsHost<S> {
    pub fn new(service: Arc<CredentialService<S>>) -> Self {
        Self {
            service,
            clients: Mutex::new(Vec::new()),
            typed: None,
        }
    }

    /// The host of a clone's transfers (#1529): the token typed for the clone goes to the Git
    /// LFS server on `clone_url`'s scheme, host and port too, once per transfer, before the
    /// saved tokens and credential helpers; over HTTPS only, as the clone offers it.
    pub(crate) fn for_clone(
        service: Arc<CredentialService<S>>,
        clone_url: &str,
        typed: Option<&crate::clone::HttpsCredentialInput>,
    ) -> Self {
        let mut host = Self::new(service);
        host.typed = typed.and_then(|input| {
            Some(TypedToken {
                origin: crate::clone::https_origin(clone_url.trim())?,
                username: input.username.clone(),
                token: input.token.clone(),
            })
        });
        host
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
        let uploads = matches!(request.body, HttpBody::File { .. });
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
        // reqwest's blocking timeout bounds the wait for the answer's head, then each read of
        // its body: git-lfs's activity timeout. An upload is left without one, as the wait for
        // the head includes sending the whole file.
        if let (Some(timeout), false) = (request.activity_timeout, uploads) {
            builder = builder.timeout(timeout);
        }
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
        let saved = RemoteCredentialProvider::new(&self.service, profile);
        match &self.typed {
            Some(typed) => Box::new(TypedFirst {
                typed,
                offered: false,
                saved,
            }),
            None => Box::new(saved),
        }
    }
}

/// The typed token once, for its origin, then the saved credentials.
struct TypedFirst<'a, S: CredentialStore> {
    typed: &'a TypedToken,
    offered: bool,
    saved: RemoteCredentialProvider<'a, S>,
}

impl<S: CredentialStore> CredentialProvider for TypedFirst<'_, S> {
    fn credential(
        &mut self,
        url: &str,
        username: Option<&str>,
        allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        if !self.offered
            && allowed.contains(git2::CredentialType::USER_PASS_PLAINTEXT)
            && crate::clone::https_origin(url).as_ref() == Some(&self.typed.origin)
        {
            self.offered = true;
            return git2::Cred::userpass_plaintext(&self.typed.username, &self.typed.token);
        }
        self.saved.credential(url, username, allowed)
    }

    fn swap_profile(&mut self, profile: Option<RemoteAuthMode>) -> Option<RemoteAuthMode> {
        self.saved.swap_profile(profile)
    }

    fn accepted(&mut self) {
        self.saved.accepted();
    }

    fn asks_helpers(&self) -> bool {
        self.saved.asks_helpers()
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
            activity_timeout: None,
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
    fn with_ssl_verify_off_the_ca_settings_are_not_read() {
        let server = LfsServer::start(None);
        let url = server.url("objects/missing");
        let dir = tempfile::TempDir::new().unwrap();
        let missing = dir.path().join("missing-ca.pem");
        let status = on_thread(move || {
            let mut unverified = request("GET", url, HttpBody::Empty);
            unverified.tls = HttpTls {
                verify: false,
                ca_file: Some(missing.clone()),
                ca_path: Some(missing),
            };
            host().send(unverified).unwrap().status
        });

        assert_eq!(status, 404);
    }

    #[test]
    fn one_host_keeps_a_client_per_proxy() {
        let server = LfsServer::start(None);
        let direct_url = server.url("objects/missing");
        let proxy = server.base.clone();
        let statuses = on_thread(move || {
            let host = host();
            let direct = host
                .send(request("GET", direct_url, HttpBody::Empty))
                .unwrap()
                .status;
            let mut through = request(
                "GET",
                "http://lfs.invalid/objects/missing".to_string(),
                HttpBody::Empty,
            );
            through.proxy = Some(proxy);
            let proxied = host.send(through).map(|response| response.status);
            (direct, proxied)
        });

        assert_eq!(statuses, (404, Ok(404)));
        assert_eq!(
            server.requests()[1].target,
            "http://lfs.invalid/objects/missing"
        );
    }

    #[test]
    fn one_host_keeps_a_client_per_tls_setting() {
        let server = LfsServer::start(None);
        let url = server.url("objects/missing");
        let dir = tempfile::TempDir::new().unwrap();
        let missing = dir.path().join("missing-ca.pem");
        let (first, second) = on_thread(move || {
            let host = host();
            let first = host
                .send(request("GET", url.clone(), HttpBody::Empty))
                .map(|response| response.status);
            let mut secured = request("GET", url, HttpBody::Empty);
            secured.tls.ca_file = Some(missing);
            let second = host.send(secured).map(|response| response.status);
            (first, second)
        });

        assert_eq!(first, Ok(404));
        let error = second.unwrap_err();
        assert!(error.contains("missing-ca.pem"), "{error}");
    }

    const CA_PEM: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/lfs-tls/ca.pem"
    ));
    const LEAF_PEM: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/lfs-tls/leaf.pem"
    ));
    const LEAF_KEY: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/lfs-tls/leaf.key"
    ));

    /// A loopback HTTPS server with a certificate for 127.0.0.1 signed by the test CA in
    /// `tests/fixtures/lfs-tls` (no system trusts it); answers every request `200 ok`. Its URL.
    fn tls_server() -> String {
        use rustls::pki_types::pem::PemObject;
        use rustls::pki_types::{CertificateDer, PrivateKeyDer};
        use std::io::Write;

        crate::pull_requests::install_crypto_provider();
        let certificates = CertificateDer::pem_slice_iter(LEAF_PEM.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let key = PrivateKeyDer::from_pem_slice(LEAF_KEY.as_bytes()).unwrap();
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(certificates, key)
            .unwrap(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                let config = Arc::clone(&config);
                std::thread::spawn(move || {
                    let Ok(connection) = rustls::ServerConnection::new(config) else {
                        return;
                    };
                    let mut tls = rustls::StreamOwned::new(connection, stream);
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        match tls.read(&mut byte) {
                            Ok(1) => head.push(byte[0]),
                            _ => return,
                        }
                    }
                    let _ = tls.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                    tls.conn.send_close_notify();
                    let _ = tls.flush();
                });
            }
        });
        format!("https://127.0.0.1:{port}/objects/x")
    }

    fn send_tls(url: String, tls: HttpTls) -> Result<u16, String> {
        on_thread(move || {
            let mut secured = request("GET", url, HttpBody::Empty);
            secured.tls = tls;
            host().send(secured).map(|response| response.status)
        })
    }

    #[test]
    fn a_server_whose_certificate_no_ca_vouches_for_is_refused() {
        let url = tls_server();

        let result = send_tls(
            url,
            HttpTls {
                verify: true,
                ca_file: None,
                ca_path: None,
            },
        );

        assert!(result.is_err(), "{result:?}");
    }

    #[test]
    fn with_ssl_verify_off_any_certificate_is_taken() {
        let url = tls_server();

        let result = send_tls(
            url,
            HttpTls {
                verify: false,
                ca_file: None,
                ca_path: None,
            },
        );

        assert_eq!(result, Ok(200));
    }

    #[test]
    fn a_ca_file_vouches_for_the_server() {
        let url = tls_server();
        let dir = tempfile::TempDir::new().unwrap();
        let ca = dir.path().join("ca.pem");
        std::fs::write(&ca, CA_PEM).unwrap();

        let result = send_tls(
            url,
            HttpTls {
                verify: true,
                ca_file: Some(ca),
                ca_path: None,
            },
        );

        assert_eq!(result, Ok(200));
    }

    #[test]
    fn a_ca_folder_vouches_for_the_server() {
        let url = tls_server();
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("ca.pem"), CA_PEM).unwrap();
        std::fs::write(dir.path().join("README"), "not a certificate").unwrap();

        let result = send_tls(
            url,
            HttpTls {
                verify: true,
                ca_file: None,
                ca_path: Some(dir.path().to_path_buf()),
            },
        );

        assert_eq!(result, Ok(200));
    }

    /// A loopback HTTP server that answers every request with its headers and the first
    /// `sent` of 100 promised body bytes, then sends nothing for `stall`. Its URL.
    fn stalling_server(sent: usize, stall: std::time::Duration) -> String {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                std::thread::spawn(move || {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        match stream.read(&mut byte) {
                            Ok(1) => head.push(byte[0]),
                            _ => return,
                        }
                    }
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n");
                    let _ = stream.write_all(&vec![b'x'; sent]);
                    let _ = stream.flush();
                    std::thread::sleep(stall);
                });
            }
        });
        format!("http://127.0.0.1:{port}/objects/x")
    }

    #[test]
    fn a_server_that_stops_sending_fails_the_read_after_the_activity_timeout() {
        let url = stalling_server(10, std::time::Duration::from_secs(20));
        let (elapsed, outcome) = on_thread(move || {
            let mut stalled = request("GET", url, HttpBody::Empty);
            stalled.activity_timeout = Some(std::time::Duration::from_secs(1));
            let started = std::time::Instant::now();
            let outcome = host().send(stalled).map(|response| {
                let mut body = Vec::new();
                let mut reader = response.body;
                reader.read_to_end(&mut body).map(|_| body.len())
            });
            (started.elapsed(), outcome)
        });

        let read = outcome.unwrap();
        assert!(read.is_err(), "{read:?}");
        assert!(elapsed < std::time::Duration::from_secs(10), "{elapsed:?}");
    }

    #[test]
    fn a_server_that_answers_within_the_activity_timeout_is_read_whole() {
        let url = stalling_server(100, std::time::Duration::from_secs(5));
        let read = on_thread(move || {
            let mut answered = request("GET", url, HttpBody::Empty);
            answered.activity_timeout = Some(std::time::Duration::from_secs(2));
            let response = host().send(answered).unwrap();
            let mut body = Vec::new();
            let mut reader = response.body;
            reader.read_to_end(&mut body).map(|_| body.len())
        });

        assert_eq!(read.unwrap(), 100);
    }

    /// A loopback HTTP server that reads a request with its body, waits `delay`, then answers
    /// `200`. Its URL.
    fn slow_server(delay: std::time::Duration) -> String {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                std::thread::spawn(move || {
                    let mut writer = stream.try_clone().unwrap();
                    let mut reader = std::io::BufReader::new(stream);
                    let mut length = 0usize;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let line = line.trim_end().to_ascii_lowercase();
                        if line.is_empty() {
                            break;
                        }
                        if let Some(value) = line.strip_prefix("content-length:") {
                            length = value.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut body = vec![0u8; length];
                    let _ = reader.read_exact(&mut body);
                    std::thread::sleep(delay);
                    let _ = writer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
                });
            }
        });
        format!("http://127.0.0.1:{port}/objects/x")
    }

    #[test]
    fn an_upload_is_not_cut_off_by_the_activity_timeout() {
        let url = slow_server(std::time::Duration::from_secs(2));
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("object");
        std::fs::write(&file, b"uploaded bytes").unwrap();
        let status = on_thread(move || {
            let mut upload = request(
                "PUT",
                url,
                HttpBody::File {
                    path: file,
                    size: 14,
                },
            );
            upload.activity_timeout = Some(std::time::Duration::from_secs(1));
            host().send(upload).map(|response| response.status)
        });

        assert_eq!(status, Ok(200));
    }

    fn typed() -> crate::clone::HttpsCredentialInput {
        crate::clone::HttpsCredentialInput {
            username: "alice".to_string(),
            token: "typed-t0ken".to_string(),
        }
    }

    fn clone_host(clone_url: &str) -> ServiceLfsHost<MemoryStore> {
        ServiceLfsHost::for_clone(
            Arc::new(CredentialService::new(MemoryStore::default())),
            clone_url,
            Some(&typed()),
        )
    }

    fn lfs_credential(
        host: &ServiceLfsHost<MemoryStore>,
        url: &str,
    ) -> Result<Option<(String, String)>, git2::Error> {
        let mut provider = host.credentials(None);
        provider
            .credential(url, None, git2::CredentialType::USER_PASS_PLAINTEXT)
            .map(|credential| git_core::lfs::user_and_password(&credential))
    }

    #[test]
    fn the_token_typed_for_a_clone_goes_to_its_lfs_server() {
        let host = clone_host("https://git.example.test/org/repo.git");

        let credential = lfs_credential(&host, "https://git.example.test/org/repo.git/info/lfs");

        assert_eq!(
            credential.unwrap(),
            Some(("alice".to_string(), "typed-t0ken".to_string()))
        );
    }

    #[test]
    fn the_token_typed_for_a_clone_goes_to_no_other_host() {
        let host = clone_host("https://git.example.test/org/repo.git");

        for url in [
            "https://lfs.example.test/org/repo.git/info/lfs",
            "https://git.example.test:8443/org/repo.git/info/lfs",
            "http://git.example.test/org/repo.git/info/lfs",
        ] {
            assert!(lfs_credential(&host, url).is_err(), "{url}");
        }
    }

    #[test]
    fn the_token_typed_for_a_clone_over_plain_http_goes_nowhere() {
        let host = clone_host("http://git.example.test/org/repo.git");

        let credential = lfs_credential(&host, "http://git.example.test/org/repo.git/info/lfs");

        assert!(credential.is_err());
    }

    #[test]
    fn the_token_typed_for_a_clone_keeps_the_saved_credentials_profile_and_helpers() {
        let host = clone_host("https://git.example.test/org/repo.git");
        let profile = git_core::remote::RemoteAuthMode::HttpsToken {
            username: "bob".to_string(),
        };
        let mut provider = host.credentials(Some(profile.clone()));

        assert_eq!(provider.swap_profile(None), Some(profile));
        assert!(!provider.asks_helpers());
    }

    #[test]
    fn the_token_typed_for_a_clone_is_offered_once_per_transfer() {
        let host = clone_host("https://git.example.test/org/repo.git");
        let url = "https://git.example.test/org/repo.git/info/lfs";
        let mut provider = host.credentials(None);

        let first = provider.credential(url, None, git2::CredentialType::USER_PASS_PLAINTEXT);
        let second = provider.credential(url, None, git2::CredentialType::USER_PASS_PLAINTEXT);

        assert!(first.is_ok());
        assert!(second.is_err());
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
