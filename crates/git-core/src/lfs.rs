//! Git LFS transfers (#1470).

use std::cell::RefCell;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

use crate::remote::{CredentialProvider, RemoteAuthMode};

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

/// The user name and password of a plain-text credential; `None` for another kind.
pub fn user_and_password(_credential: &git2::Cred) -> Option<(String, String)> {
    None
}
