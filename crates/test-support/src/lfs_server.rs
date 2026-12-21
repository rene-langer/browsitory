//! A Git LFS server on loopback (`http://`), speaking the batch API with the `basic` transfer
//! (#1470): `POST …/objects/batch` answers download and upload requests with actions pointing back
//! at itself, `GET`/`PUT /objects/<oid>` move the bytes and `POST /verify` checks an upload. The
//! objects live in memory. A batch request may come to any path ending in `/objects/batch`, so a
//! test sees which endpoint a client derived. With `require` set every request needs that Basic
//! user and password, else it gets `401 Unauthorized`. A request whose target is a full URL (one
//! sent through it as an HTTP proxy) is served the same. Every request is noted.
//!
//! [`http_request`] is the matching minimal client: one request, `Connection: close`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// One request the server got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsRequest {
    pub method: String,
    /// The request target as sent: a path, or a full URL through a proxy.
    pub target: String,
    /// The path, without a scheme and host.
    pub path: String,
    /// Header lines, names lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl LfsRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Default)]
struct State {
    objects: HashMap<String, Vec<u8>>,
    requests: Vec<LfsRequest>,
    /// Bytes `GET /objects/<oid>` sends instead of the object's.
    corrupt: HashMap<String, Vec<u8>>,
}

pub struct LfsServer {
    /// `http://127.0.0.1:<port>`, without a path or a trailing `/`.
    pub base: String,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl LfsServer {
    /// Starts the server; `require` is the Basic user and password every request needs.
    pub fn start(require: Option<(&str, &str)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("address").port()
        );
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let required = require.map(|(user, password)| {
            format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
        });
        let thread = {
            let state = Arc::clone(&state);
            let stopped = Arc::clone(&stop);
            let base = base.clone();
            thread::spawn(move || {
                while !stopped.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let state = Arc::clone(&state);
                            let required = required.clone();
                            let base = base.clone();
                            thread::spawn(move || {
                                serve(stream, &base, required.as_deref(), &state)
                            });
                        }
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            base,
            state,
            stop,
            thread: Some(thread),
        }
    }

    /// `<base>/<path>`.
    pub fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    /// Stores `content` as the object `oid`.
    pub fn put_object(&self, oid: &str, content: &[u8]) {
        self.state
            .lock()
            .expect("lock")
            .objects
            .insert(oid.to_string(), content.to_vec());
    }

    /// Makes `GET /objects/<oid>` send `bytes` instead.
    pub fn corrupt_object(&self, oid: &str, bytes: &[u8]) {
        self.state
            .lock()
            .expect("lock")
            .corrupt
            .insert(oid.to_string(), bytes.to_vec());
    }

    pub fn object(&self, oid: &str) -> Option<Vec<u8>> {
        self.state.lock().expect("lock").objects.get(oid).cloned()
    }

    pub fn requests(&self) -> Vec<LfsRequest> {
        self.state.lock().expect("lock").requests.clone()
    }
}

impl Drop for LfsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(stream: TcpStream, base: &str, required: Option<&str>, state: &Mutex<State>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let Some(request) = read_request(&mut reader) else {
        return;
    };
    state.lock().expect("lock").requests.push(request.clone());
    let authorized =
        required.is_none_or(|required| request.header("authorization") == Some(required));
    let (status, content_type, body) = if !authorized {
        (
            "401 Unauthorized",
            "application/vnd.git-lfs+json",
            b"{\"message\":\"Credentials needed\"}".to_vec(),
        )
    } else {
        answer(&request, base, state)
    };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Connection: close\r\n",
        body.len()
    );
    if status.starts_with("401") {
        head.push_str(
            "WWW-Authenticate: Basic realm=\"lfs\"\r\nLFS-Authenticate: Basic realm=\"lfs\"\r\n",
        );
    }
    head.push_str("\r\n");
    let _ = writer.write_all(head.as_bytes());
    let _ = writer.write_all(&body);
    let _ = writer.flush();
}

fn answer(
    request: &LfsRequest,
    base: &str,
    state: &Mutex<State>,
) -> (&'static str, &'static str, Vec<u8>) {
    const JSON: &str = "application/vnd.git-lfs+json";
    let path = request.path.split('?').next().unwrap_or_default();
    if request.method == "POST" && path.ends_with("/objects/batch") {
        let text = String::from_utf8_lossy(&request.body).into_owned();
        let upload = text.contains("\"operation\":\"upload\"");
        let state = state.lock().expect("lock");
        let objects: Vec<String> = batch_objects(&text)
            .into_iter()
            .map(|(oid, size)| {
                let have = state.objects.contains_key(&oid);
                let actions = match (upload, have) {
                    (true, true) => String::new(),
                    (true, false) => format!(
                        ",\"actions\":{{\"upload\":{{\"href\":\"{base}/objects/{oid}\",\
                         \"header\":{{\"X-Lfs-Action\":\"upload\"}}}},\"verify\":{{\"href\":\
                         \"{base}/verify\",\"header\":{{\"X-Lfs-Action\":\"verify\"}}}}}}"
                    ),
                    (false, true) => format!(
                        ",\"actions\":{{\"download\":{{\"href\":\"{base}/objects/{oid}\",\
                         \"header\":{{\"X-Lfs-Action\":\"download\"}}}}}}"
                    ),
                    (false, false) => {
                        ",\"error\":{\"code\":404,\"message\":\"Object does not exist\"}"
                            .to_string()
                    }
                };
                format!("{{\"oid\":\"{oid}\",\"size\":{size},\"authenticated\":true{actions}}}")
            })
            .collect();
        let body = format!(
            "{{\"transfer\":\"basic\",\"objects\":[{}],\"hash_algo\":\"sha256\"}}",
            objects.join(",")
        );
        return ("200 OK", JSON, body.into_bytes());
    }
    if let Some(oid) = path.strip_prefix("/objects/") {
        let mut state = state.lock().expect("lock");
        return match request.method.as_str() {
            "GET" => match state.corrupt.get(oid).or_else(|| state.objects.get(oid)) {
                Some(content) => ("200 OK", "application/octet-stream", content.clone()),
                None => (
                    "404 Not Found",
                    JSON,
                    b"{\"message\":\"not found\"}".to_vec(),
                ),
            },
            "PUT" => {
                state.objects.insert(oid.to_string(), request.body.clone());
                ("200 OK", JSON, Vec::new())
            }
            _ => ("405 Method Not Allowed", JSON, Vec::new()),
        };
    }
    if request.method == "POST" && path == "/verify" {
        let text = String::from_utf8_lossy(&request.body).into_owned();
        let state = state.lock().expect("lock");
        let verified = batch_objects(&text).into_iter().all(|(oid, size)| {
            state
                .objects
                .get(&oid)
                .is_some_and(|content| content.len() as u64 == size)
        });
        return if verified {
            ("200 OK", JSON, Vec::new())
        } else {
            (
                "422 Unprocessable Entity",
                JSON,
                b"{\"message\":\"verify failed\"}".to_vec(),
            )
        };
    }
    (
        "404 Not Found",
        JSON,
        b"{\"message\":\"not found\"}".to_vec(),
    )
}

/// Each `"oid":"…"` with the `"size":…` after it, in order.
fn batch_objects(text: &str) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("\"oid\":\"") {
        rest = &rest[start + 7..];
        let Some(end) = rest.find('"') else { break };
        let oid = rest[..end].to_string();
        rest = &rest[end..];
        let size = rest.find("\"size\":").map_or(0, |at| {
            rest[at + 7..]
                .trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(0)
        });
        found.push((oid, size));
    }
    found
}

fn read_request(reader: &mut impl BufRead) -> Option<LfsRequest> {
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let path = match target.split_once("://") {
        Some((_, rest)) => rest
            .find('/')
            .map_or("/".to_string(), |at| rest[at..].to_string()),
        None => target.clone(),
    };
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value): &(String, String)| value.clone())
    };
    let body =
        if header("transfer-encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked")) {
            read_chunked(reader)?
        } else {
            let length: usize = header("content-length")
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).ok()?;
            body
        };
    Some(LfsRequest {
        method,
        target,
        path,
        headers,
        body,
    })
}

fn read_chunked(reader: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let size = usize::from_str_radix(line.trim().split(';').next()?.trim(), 16).ok()?;
        if size == 0 {
            let mut end = String::new();
            reader.read_line(&mut end).ok()?;
            return Some(body);
        }
        let mut chunk = vec![0u8; size];
        reader.read_exact(&mut chunk).ok()?;
        body.extend_from_slice(&chunk);
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf).ok()?;
    }
}

/// Sends one `method` request to `url` (`http://` only) with `headers` and `body`, through the
/// HTTP proxy `proxy` (`http://host:port`) when given; returns the status and the body.
pub fn http_request(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    proxy: Option<&str>,
) -> Result<(u16, Vec<u8>), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("not an http:// URL: {url}"))?;
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    let (connect, target) = match proxy {
        Some(proxy) => (
            proxy
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .to_string(),
            url.to_string(),
        ),
        None => (authority.to_string(), path.to_string()),
    };
    let mut stream = TcpStream::connect(&connect).map_err(|error| error.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut head = format!(
        "{method} {target} HTTP/1.1\r\nHost: {authority}\r\nContent-Length: {}\r\n\
         Connection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body))
        .map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|error| error.to_string())?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("bad status line: {status_line}"))?;
    let mut length = None;
    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let mut body = Vec::new();
    match length {
        Some(length) => {
            body.resize(length, 0);
            reader
                .read_exact(&mut body)
                .map_err(|error| error.to_string())?;
        }
        None => {
            reader
                .read_to_end(&mut body)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok((status, body))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * index)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `Basic <base64(user:password)>`, as a client sends it.
pub fn basic_authorization(user: &str, password: &str) -> String {
    format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
}
