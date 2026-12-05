//! An `http://` server that answers every request with `401 Unauthorized` and a Basic
//! challenge (#1287): a private repository, as far as a client can tell, so libgit2 asks its
//! credential callback for the URL. It never serves a repository. As an HTTP proxy it notes
//! where each request was going (#1294).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct AuthServer {
    /// `http://127.0.0.1:<port>`, without a path or a trailing `/`.
    pub base: String,
    /// The `Authorization` header of each request that sent one.
    pub authorizations: Arc<Mutex<Vec<String>>>,
    /// The request line of each request (`GET <target> HTTP/1.1`, `CONNECT <host:port> …`).
    pub requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AuthServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("address").port()
        );
        let authorizations = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let authorizations = Arc::clone(&authorizations);
            let requests = Arc::clone(&requests);
            let stopped = Arc::clone(&stop);
            thread::spawn(move || {
                while !stopped.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => answer(stream, &authorizations, &requests),
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            base,
            authorizations,
            requests,
            stop,
            thread: Some(thread),
        }
    }

    /// `<base>/<path>`.
    pub fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    /// The request lines noted so far.
    pub fn request_lines(&self) -> Vec<String> {
        self.requests.lock().expect("lock").clone()
    }
}

impl Drop for AuthServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn answer(
    mut stream: TcpStream,
    authorizations: &Mutex<Vec<String>>,
    requests: &Mutex<Vec<String>>,
) {
    // Accepted sockets inherit the listener's non-blocking mode on some platforms.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    while !request.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => request.extend_from_slice(&buffer[..read]),
        }
    }
    let text = String::from_utf8_lossy(&request);
    if let Some(line) = text.lines().next() {
        requests.lock().expect("lock").push(line.to_string());
    }
    if let Some(value) = text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("authorization")
            .then(|| value.trim().to_string())
    }) {
        authorizations.lock().expect("lock").push(value);
    }
    let _ = stream.write_all(
        b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"test\"\r\n\
          Content-Length: 0\r\nConnection: close\r\n\r\n",
    );
}
