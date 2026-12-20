//! OpenSSH's `known_hosts` for the built-in SSH transport (#1467). libgit2 reads only
//! `~/.ssh/known_hosts` and tells its certificate callback just "valid" or "not": Browsitory
//! reads the files OpenSSH reads itself, to tell a host key it has never seen from one that
//! differs from the recorded one (a possible attack, refused), and writes a confirmed key the way
//! OpenSSH's `StrictHostKeyChecking=accept-new` does.
//!
//! Lines are `[@marker] hosts keytype base64-key [comment]`. Hosts are comma-separated patterns
//! (`*`, `?`, a leading `!` negating) or one hashed name (`|1|salt|hash`, HMAC-SHA1 of the name).
//! A port other than 22 makes the name `[host]:port`. `@revoked` refuses its key for every host it
//! matches; `@cert-authority` lines are skipped (libssh2 has no host certificates). A key of
//! another type recorded for the host leaves this one unknown, as in OpenSSH.

use std::path::{Path, PathBuf};

use sha2::Digest;

/// What the known-hosts files say about a server's host key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyVerdict {
    Known,
    Unknown,
    /// Another key is recorded for the host (or this one is revoked): `file`, line `line`.
    Changed {
        file: PathBuf,
        line: usize,
    },
}

/// The name a host has in `known_hosts`: `host`, or `[host]:port` for a port other than 22.
fn host_field(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

/// The verdict of `files` on `key` (the SSH wire blob) for `host` and `port`.
pub fn verdict(files: &[PathBuf], host: &str, port: u16, key: &[u8]) -> HostKeyVerdict {
    let name = host_field(&host.to_ascii_lowercase(), port);
    let key_type = blob_type(key);
    let mut known = false;
    let mut other: Option<(PathBuf, usize)> = None;
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            let Some(entry) = Entry::parse(line) else {
                continue;
            };
            if entry.marker == Some("@cert-authority") || !entry.matches(&name) {
                continue;
            }
            let same = entry.key.as_deref() == Some(key);
            if entry.marker == Some("@revoked") {
                if same {
                    return HostKeyVerdict::Changed {
                        file: file.clone(),
                        line: index + 1,
                    };
                }
                continue;
            }
            if entry.marker.is_some() {
                continue;
            }
            if same {
                known = true;
            } else if other.is_none()
                && entry.key.as_deref().and_then(blob_type) == key_type
                && key_type.is_some()
            {
                other = Some((file.clone(), index + 1));
            }
        }
    }
    match (known, other) {
        (true, _) => HostKeyVerdict::Known,
        (false, Some((file, line))) => HostKeyVerdict::Changed { file, line },
        (false, None) => HostKeyVerdict::Unknown,
    }
}

/// The key types `files` record for `host` on `port` (revoked and CA lines left out), in the
/// order they appear.
pub(crate) fn recorded_types(files: &[PathBuf], host: &str, port: u16) -> Vec<String> {
    let name = host_field(&host.to_ascii_lowercase(), port);
    let mut types: Vec<String> = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        for line in text.lines() {
            let Some(entry) = Entry::parse(line) else {
                continue;
            };
            if entry.marker.is_some() || !entry.matches(&name) {
                continue;
            }
            let Some(kind) = entry.key.as_deref().and_then(blob_type) else {
                continue;
            };
            if !types.iter().any(|known| known == kind) {
                types.push(kind.to_string());
            }
        }
    }
    types
}

/// One line of a `known_hosts` file.
struct Entry<'a> {
    marker: Option<&'a str>,
    hosts: &'a str,
    key: Option<Vec<u8>>,
}

impl<'a> Entry<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let mut fields = line.split_whitespace();
        let mut first = fields.next()?;
        let marker = if first.starts_with('@') {
            let marker = first;
            first = fields.next()?;
            Some(marker)
        } else {
            None
        };
        let _key_type = fields.next()?;
        let key = fields.next().and_then(base64_decode);
        Some(Self {
            marker,
            hosts: first,
            key,
        })
    }

    fn matches(&self, name: &str) -> bool {
        if let Some(hashed) = self.hosts.strip_prefix("|1|") {
            let Some((salt, hash)) = hashed.split_once('|') else {
                return false;
            };
            let (Some(salt), Some(hash)) = (base64_decode(salt), base64_decode(hash)) else {
                return false;
            };
            return hmac_sha1(&salt, name.as_bytes()).as_slice() == hash.as_slice();
        }
        let mut matched = false;
        for pattern in self.hosts.split(',') {
            let pattern = pattern.to_ascii_lowercase();
            match pattern.strip_prefix('!') {
                Some(negated) if crate::ssh_config::glob(negated, name) => return false,
                Some(_) => {}
                None => matched |= crate::ssh_config::glob(&pattern, name),
            }
        }
        matched
    }
}

/// The key type an SSH wire blob starts with (`ssh-ed25519`, `ssh-rsa`, …).
pub(crate) fn blob_type(key: &[u8]) -> Option<&str> {
    let length = u32::from_be_bytes(key.get(..4)?.try_into().ok()?) as usize;
    std::str::from_utf8(key.get(4..4 + length)?).ok()
}

/// OpenSSH's `SHA256:…` fingerprint of `key`.
pub fn fingerprint(key: &[u8]) -> String {
    let digest = sha2::Sha256::digest(key);
    let mut text = base64_encode(&digest);
    while text.ends_with('=') {
        text.pop();
    }
    format!("SHA256:{text}")
}

/// The `known_hosts` line OpenSSH writes for `key` of `host` and `port`.
pub fn line_for(host: &str, port: u16, key: &[u8]) -> Option<String> {
    let key_type = blob_type(key)?;
    Some(format!(
        "{} {key_type} {}",
        host_field(host, port),
        base64_encode(key)
    ))
}

/// The key blob of an OpenSSH public key line (`ssh-ed25519 AAAA… comment`).
pub fn key_from_public_line(line: &str) -> Option<Vec<u8>> {
    let mut fields = line.split_whitespace();
    let key_type = fields.next()?;
    let key = base64_decode(fields.next()?)?;
    (blob_type(&key) == Some(key_type)).then_some(key)
}

/// The files OpenSSH reads: the user's `known_hosts` and `known_hosts2` in `home`'s `.ssh`, then
/// the system's.
pub fn default_files(home: Option<&Path>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Some(home) = home {
        let ssh = home.join(".ssh");
        files.push(ssh.join("known_hosts"));
        files.push(ssh.join("known_hosts2"));
    }
    #[cfg(windows)]
    let system = std::env::var_os("PROGRAMDATA")
        .map(|data| PathBuf::from(data).join("ssh"))
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\ssh"));
    #[cfg(not(windows))]
    let system = PathBuf::from("/etc/ssh");
    files.push(system.join("ssh_known_hosts"));
    files.push(system.join("ssh_known_hosts2"));
    files
}

/// Appends `line` to `file` as OpenSSH does: the `.ssh` folder made (owner only) if missing, a
/// new file readable by its owner only, a missing final newline added first.
pub(crate) fn append_line(file: &Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = file.parent() {
        if !dir.exists() {
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
        }
    }
    let existing = std::fs::read(file).unwrap_or_default();
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(file)?;
    if !existing.is_empty() && !existing.ends_with(b"\n") {
        out.write_all(b"\n")?;
    }
    out.write_all(format!("{line}\n").as_bytes())?;
    out.sync_all()
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |acc, (i, byte)| {
            acc | (u32::from(*byte) << (16 - 8 * i))
        });
        for i in 0..4 {
            if i <= chunk.len() {
                text.push(BASE64[((value >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

pub(crate) fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let value = BASE64.iter().position(|b| *b == c)? as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// SHA-1, for hashed `known_hosts` names only (OpenSSH's choice; no security rests on it here).
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut message = data.to_vec();
    let bit_length = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..20].copy_from_slice(&sha1(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = block.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(message);
    let mut outer: Vec<u8> = block.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&sha1(&inner));
    sha1(&outer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn sha1_and_hmac_match_their_published_test_vectors() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(&sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        // RFC 2202, test cases 2 and 6.
        assert_eq!(
            hex(&hmac_sha1(b"Jefe", b"what do ya want for nothing?")),
            "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
        );
        assert_eq!(
            hex(&hmac_sha1(
                &[0xaa; 80],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "aa4ae5e15272d00e95705637ce8a3b55ed402112"
        );
        // A key of exactly one block is used as is (Python's hmac).
        assert_eq!(
            hex(&hmac_sha1(&[b'k'; 64], b"message")),
            "0a0b7a314b101739c3557f6b5e1dd6ab55658970"
        );
    }

    #[test]
    fn base64_round_trips_with_and_without_padding() {
        for text in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            let encoded = base64_encode(text.as_bytes());
            assert_eq!(base64_decode(&encoded).unwrap(), text.as_bytes());
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_decode("Zm8").unwrap(), b"fo");
        assert_eq!(base64_decode("Zm8*"), None);
    }

    #[test]
    fn a_blob_s_type_is_its_first_string() {
        let mut blob = vec![0, 0, 0, 11];
        blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&[0, 0, 0, 1, 9]);
        assert_eq!(blob_type(&blob), Some("ssh-ed25519"));
        assert_eq!(blob_type(&[0, 0, 0, 9, b'a']), None);
        assert_eq!(blob_type(&[0, 0]), None);
    }

    #[test]
    fn appending_adds_a_missing_newline_first() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join(".ssh").join("known_hosts");
        append_line(&file, "a").unwrap();
        std::fs::write(&file, "a").unwrap();
        append_line(&file, "b").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "a\nb\n");
    }
}
