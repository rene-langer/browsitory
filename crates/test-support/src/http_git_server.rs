//! An `http://` smart-HTTP server on loopback that serves the repositories under one folder
//! through `git http-backend` (#1405), fetch and push, and lets a request through only when it
//! carries a required header: header-based authentication, as Azure DevOps or a CI token
//! setup uses it (`http.extraHeader`). A request without the header gets `401 Unauthorized`
//! with a Basic challenge. Every request's header lines are noted.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct HttpGitServer {
    /// `http://127.0.0.1:<port>`, without a path or a trailing `/`.
    pub base: String,
    /// Each request: its request line, then its header lines as sent.
    pub requests: Arc<Mutex<Vec<Vec<String>>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HttpGitServer {
    /// Serves the repositories under `root` (pushes too) to requests that carry the header line
    /// `required` (`name: value`, the name matched without regard to case); `None` lets every
    /// request through. Needs the `git` CLI (`require_tool("git")`).
    pub fn start(root: &Path, required: Option<&str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("address").port()
        );
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let requests = Arc::clone(&requests);
            let stopped = Arc::clone(&stop);
            let root = root.to_path_buf();
            let required = required.map(str::to_string);
            thread::spawn(move || {
                while !stopped.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let requests = Arc::clone(&requests);
                            let root = root.clone();
                            let required = required.clone();
                            thread::spawn(move || {
                                serve(stream, &root, required.as_deref(), &requests)
                            });
                        }
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            base,
            requests,
            stop,
            thread: Some(thread),
        }
    }

    /// `<base>/<path>`: the repository at `<root>/<path>`.
    pub fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    /// The requests noted so far, each its request line and header lines.
    pub fn requests(&self) -> Vec<Vec<String>> {
        self.requests.lock().expect("lock").clone()
    }
}

impl Drop for HttpGitServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Answers the requests of one connection, until the client closes it.
fn serve(
    stream: TcpStream,
    root: &Path,
    required: Option<&str>,
    requests: &Mutex<Vec<Vec<String>>>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut writer = stream.try_clone().expect("clone stream");
    let mut reader = BufReader::new(stream);
    while let Some(lines) = read_head(&mut reader) {
        requests.lock().expect("lock").push(lines.clone());
        let header = |name: &str| {
            lines.iter().skip(1).find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case(name)
                    .then(|| value.trim().to_string())
            })
        };
        let body = match (header("content-length"), header("transfer-encoding")) {
            (_, Some(encoding)) if encoding.eq_ignore_ascii_case("chunked") => {
                read_chunked(&mut reader)
            }
            (Some(length), _) => {
                let mut body = vec![0u8; length.parse().unwrap_or(0)];
                reader.read_exact(&mut body).ok().map(|()| body)
            }
            _ => Some(Vec::new()),
        };
        let Some(body) = body else {
            return;
        };
        let allowed = required.is_none_or(|required| {
            let (name, value) = required.split_once(':').expect("name: value");
            header(name.trim()).as_deref() == Some(value.trim())
        });
        let response = match allowed {
            true => backend(root, &lines[0], &header, &body),
            false => b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"test\"\r\n\
                       Content-Length: 0\r\n\r\n"
                .to_vec(),
        };
        if writer
            .write_all(&response)
            .and_then(|()| writer.flush())
            .is_err()
        {
            return;
        }
    }
}

/// The request line and header lines of the next request; `None` once the client closed.
fn read_head(reader: &mut impl BufRead) -> Option<Vec<String>> {
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end_matches(['\r', '\n']).to_string();
        if line.is_empty() {
            return (!lines.is_empty()).then_some(lines);
        }
        lines.push(line);
    }
}

fn read_chunked(reader: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut size = String::new();
        reader.read_line(&mut size).ok()?;
        let size = usize::from_str_radix(size.trim().split(';').next()?, 16).ok()?;
        let mut chunk = vec![0u8; size + 2];
        reader.read_exact(&mut chunk).ok()?;
        if size == 0 {
            return Some(body);
        }
        body.extend_from_slice(&chunk[..size]);
    }
}

/// Runs `git http-backend` as a CGI script for the request and turns its output into an
/// HTTP/1.1 response with a `Content-Length`.
fn backend(
    root: &Path,
    request_line: &str,
    header: &dyn Fn(&str) -> Option<String>,
    body: &[u8],
) -> Vec<u8> {
    let mut parts = request_line.split(' ');
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut command = crate::git_command(root);
    command
        .args(["-c", "http.receivepack=true", "http-backend"])
        .env("GIT_PROJECT_ROOT", PathBuf::from(root))
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REQUEST_METHOD", method)
        .env("PATH_INFO", path)
        .env("QUERY_STRING", query)
        .env("CONTENT_LENGTH", body.len().to_string())
        .env("REMOTE_ADDR", "127.0.0.1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(content_type) = header("content-type") {
        command.env("CONTENT_TYPE", content_type);
    }
    if let Some(protocol) = header("git-protocol") {
        command.env("GIT_PROTOCOL", protocol);
    }
    let Ok(mut child) = command.spawn() else {
        return b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n".to_vec();
    };
    let mut stdin = child.stdin.take().expect("stdin");
    let body = body.to_vec();
    let writer = thread::spawn(move || {
        let _ = stdin.write_all(&body);
    });
    let mut output = Vec::new();
    let _ = child
        .stdout
        .take()
        .expect("stdout")
        .read_to_end(&mut output);
    let _ = writer.join();
    let _ = child.wait();
    let split = output
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|at| (at, 4))
        .or_else(|| {
            output
                .windows(2)
                .position(|window| window == b"\n\n")
                .map(|at| (at, 2))
        });
    let Some((at, gap)) = split else {
        return b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n".to_vec();
    };
    let head = String::from_utf8_lossy(&output[..at]).into_owned();
    let content = &output[at + gap..];
    let mut status = "200 OK".to_string();
    let mut response_headers = Vec::new();
    for line in head.lines() {
        let line = line.trim_end_matches('\r');
        match line.split_once(':') {
            Some((name, value)) if name.eq_ignore_ascii_case("status") => {
                status = value.trim().to_string();
            }
            Some(_) => response_headers.push(line.to_string()),
            None => {}
        }
    }
    let mut response = format!("HTTP/1.1 {status}\r\n");
    for line in response_headers {
        response.push_str(&line);
        response.push_str("\r\n");
    }
    response.push_str(&format!("Content-Length: {}\r\n\r\n", content.len()));
    let mut response = response.into_bytes();
    response.extend_from_slice(content);
    response
}
