//! A `git://` server on loopback that serves the repositories under one folder (#1319), as
//! `git daemon --export-all --base-path=<folder>` does: each connection's request names a
//! repository, and `git upload-pack` answers it. libgit2's local transport (plain paths and
//! `file://`) can't fetch shallow, so shallow clones and fetches are tested against this.
//! Fetch only: a push request is refused by closing the connection.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct GitServer {
    /// `git://127.0.0.1:<port>`, without a path or a trailing `/`.
    pub base: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl GitServer {
    /// Serves the repositories under `root`. Needs the `git` CLI (`require_tool("git")`).
    pub fn start(root: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let base = format!(
            "git://127.0.0.1:{}",
            listener.local_addr().expect("address").port()
        );
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stopped = Arc::clone(&stop);
            let root = root.to_path_buf();
            thread::spawn(move || {
                while !stopped.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let root = root.clone();
                            thread::spawn(move || serve(stream, &root));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            base,
            stop,
            thread: Some(thread),
        }
    }

    /// `<base>/<path>`: the repository at `<root>/<path>`.
    pub fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }
}

impl Drop for GitServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Reads the request (`git-upload-pack /<path>\0host=…\0`, one pkt-line) and pipes the
/// connection through `git upload-pack <root>/<path>` until it exits.
fn serve(mut stream: TcpStream, root: &Path) {
    let _ = stream.set_nonblocking(false);
    let Some(repository) = request(&mut stream, root) else {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    };
    let Ok(mut child) = crate::git_command(root)
        .args(["upload-pack", "--strict"])
        .arg(&repository)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    let mut stdin = child.stdin.take().expect("stdin");
    let mut stdout = child.stdout.take().expect("stdout");
    let mut reader = stream.try_clone().expect("clone stream");
    // The client's half: it ends when the client closes, or when upload-pack no longer reads.
    let to_child = thread::spawn(move || pass(&mut reader, &mut stdin));
    pass(&mut stdout, &mut stream);
    let _ = child.wait();
    let _ = stream.shutdown(Shutdown::Both);
    let _ = to_child.join();
}

/// Copies `from` to `to` as each read returns, until either side ends. `std::io::copy` may
/// splice a socket into a pipe, which held the client's lines back from upload-pack.
fn pass(from: &mut impl Read, to: &mut impl Write) {
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => {
                if to
                    .write_all(&buffer[..read])
                    .and_then(|()| to.flush())
                    .is_err()
                {
                    return;
                }
            }
        }
    }
}

/// The repository a request names, when it is an upload-pack request for a path inside `root`.
fn request(stream: &mut TcpStream, root: &Path) -> Option<PathBuf> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length).ok()?;
    let length = usize::from_str_radix(std::str::from_utf8(&length).ok()?, 16).ok()?;
    let mut payload = vec![0u8; length.checked_sub(4)?];
    stream.read_exact(&mut payload).ok()?;
    let line = payload.split(|byte| *byte == 0).next()?;
    let line = std::str::from_utf8(line).ok()?;
    let path = line
        .strip_prefix("git-upload-pack ")?
        .trim_start_matches('/');
    if path.split('/').any(|part| part == "..") {
        return None;
    }
    let _ = stream.flush();
    Some(root.join(path))
}
