//! SSH remotes through an SSH program the user picks (#1264). Placeholder: the tests below
//! describe the behaviour.

use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshStyle {
    OpenSsh,
    Plink,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshProgram {
    pub path: PathBuf,
    pub style: SshStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoteService {
    UploadPack,
    ReceivePack,
}

pub fn style_of(_program: &str) -> SshStyle {
    SshStyle::OpenSsh
}

pub fn resolve_ssh_program(_setting: &str) -> Result<SshProgram, String> {
    Err(String::new())
}

pub fn check_ssh_program(_setting: Option<&str>) -> Result<(), String> {
    Ok(())
}

pub fn set_program_source<F>(_source: F) -> bool
where
    F: Fn() -> Result<Option<String>, String> + Send + Sync + 'static,
{
    false
}

pub(crate) fn register() {}

pub(crate) fn ssh_args(
    _style: SshStyle,
    _url: &str,
    _service: RemoteService,
    _batch: bool,
) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}

pub(crate) struct Session;

impl Session {
    pub(crate) fn start(
        _program: &Path,
        _args: &[String],
        _batch: bool,
        _timeout: Option<Duration>,
    ) -> Result<Session, String> {
        Err(String::new())
    }

    pub(crate) fn read(&mut self, _buf: &mut [u8]) -> Result<usize, String> {
        Ok(0)
    }

    pub(crate) fn write(&mut self, _data: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RemoteService::{ReceivePack, UploadPack};
    use SshStyle::{OpenSsh, Plink};

    fn args(style: SshStyle, url: &str, service: RemoteService, batch: bool) -> Vec<String> {
        ssh_args(style, url, service, batch).unwrap_or_else(|error| panic!("{url}: {error}"))
    }

    #[test]
    fn an_ssh_url_names_the_user_host_and_quoted_path() {
        assert_eq!(
            args(
                OpenSsh,
                "ssh://git@example.com/org/repo.git",
                UploadPack,
                false
            ),
            ["git@example.com", "git-upload-pack '/org/repo.git'"]
        );
    }

    #[test]
    fn a_port_goes_before_the_host_and_a_push_runs_receive_pack() {
        assert_eq!(
            args(
                OpenSsh,
                "ssh://git@example.com:2222/org/repo.git",
                ReceivePack,
                false
            ),
            [
                "-p",
                "2222",
                "git@example.com",
                "git-receive-pack '/org/repo.git'"
            ]
        );
    }

    #[test]
    fn the_other_ssh_schemes_read_like_ssh() {
        for url in ["git+ssh://example.com/r.git", "ssh+git://example.com/r.git"] {
            assert_eq!(
                args(OpenSsh, url, UploadPack, false),
                ["example.com", "git-upload-pack '/r.git'"]
            );
        }
    }

    #[test]
    fn scp_like_urls_keep_their_relative_or_absolute_path() {
        assert_eq!(
            args(OpenSsh, "git@example.com:org/repo.git", UploadPack, false),
            ["git@example.com", "git-upload-pack 'org/repo.git'"]
        );
        assert_eq!(
            args(OpenSsh, "example.com:/srv/repo.git", UploadPack, false),
            ["example.com", "git-upload-pack '/srv/repo.git'"]
        );
    }

    #[test]
    fn a_home_relative_path_in_an_ssh_url_loses_its_leading_slash() {
        assert_eq!(
            args(
                OpenSsh,
                "ssh://example.com/~alice/repo.git",
                UploadPack,
                false
            ),
            ["example.com", "git-upload-pack '~alice/repo.git'"]
        );
    }

    #[test]
    fn ipv6_hosts_lose_their_brackets() {
        assert_eq!(
            args(OpenSsh, "ssh://[::1]:22/repo", UploadPack, false),
            ["-p", "22", "::1", "git-upload-pack '/repo'"]
        );
        assert_eq!(
            args(OpenSsh, "git@[::1]:repo", UploadPack, false),
            ["git@::1", "git-upload-pack 'repo'"]
        );
    }

    #[test]
    fn quotes_and_exclamation_marks_in_the_path_are_escaped_for_the_remote_shell() {
        assert_eq!(
            args(OpenSsh, "h:it's!.git", UploadPack, false),
            ["h", r"git-upload-pack 'it'\''s'\!'.git'"]
        );
    }

    #[test]
    fn a_percent_encoded_path_is_decoded() {
        assert_eq!(
            args(OpenSsh, "ssh://h/a%20b.git", UploadPack, false),
            ["h", "git-upload-pack '/a b.git'"]
        );
    }

    #[test]
    fn a_user_host_or_path_that_looks_like_an_option_is_refused() {
        for url in [
            "ssh://-oProxyCommand=x/repo",
            "-oProxyCommand=x:repo",
            "ssh://-l@host/repo",
            "-l@host:repo",
            "host:-repo",
        ] {
            assert!(
                ssh_args(OpenSsh, url, UploadPack, false).is_err(),
                "{url} must be refused"
            );
        }
    }

    #[test]
    fn a_url_without_a_host_is_refused() {
        for url in ["ssh:///repo", ":repo", "ssh://user@/repo"] {
            assert!(ssh_args(OpenSsh, url, UploadPack, false).is_err(), "{url}");
        }
    }

    #[test]
    fn plink_never_prompts_and_takes_the_port_as_capital_p() {
        assert_eq!(
            args(Plink, "ssh://git@h:2222/r", UploadPack, false),
            ["-batch", "-P", "2222", "git@h", "git-upload-pack '/r'"]
        );
        assert_eq!(
            args(Plink, "ssh://h/r", UploadPack, true),
            ["-batch", "h", "git-upload-pack '/r'"]
        );
    }

    #[test]
    fn batch_mode_turns_off_openssh_prompts() {
        assert_eq!(
            args(OpenSsh, "ssh://h:2222/r", UploadPack, true),
            [
                "-o",
                "BatchMode=yes",
                "-p",
                "2222",
                "h",
                "git-upload-pack '/r'"
            ]
        );
    }

    #[test]
    fn the_style_follows_the_program_name() {
        for program in [
            "plink",
            "plink.exe",
            "PLINK.EXE",
            r"C:\Program Files\PuTTY\plink.exe",
            "/usr/bin/plink",
            "TortoisePlink.exe",
            "tortoiseplink",
        ] {
            assert_eq!(style_of(program), Plink, "{program}");
        }
        for program in [
            "ssh",
            "ssh.exe",
            "/usr/bin/ssh",
            r"C:\Windows\System32\OpenSSH\ssh.exe",
            "/opt/plink-wrapper/ssh",
            "plinky",
        ] {
            assert_eq!(style_of(program), OpenSsh, "{program}");
        }
    }

    #[cfg(unix)]
    fn executable(dir: &Path, name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn an_absolute_program_path_resolves_with_its_style() {
        let dir = tempfile::TempDir::new().unwrap();
        let plink = executable(dir.path(), "plink");
        let setting = format!("  {}  ", plink.display());
        assert_eq!(
            resolve_ssh_program(&setting),
            Ok(SshProgram {
                path: plink,
                style: Plink
            })
        );
        assert_eq!(check_ssh_program(Some(&setting)), Ok(()));
    }

    #[cfg(unix)]
    #[test]
    fn a_bare_name_is_looked_up_on_path() {
        let resolved = resolve_ssh_program("sh").unwrap();
        assert!(resolved.path.is_absolute());
        assert_eq!(resolved.path.file_name().unwrap(), "sh");
        assert_eq!(resolved.style, OpenSsh);
    }

    #[test]
    fn a_missing_program_is_refused_with_its_name() {
        let error = resolve_ssh_program("/no/such/dir/browsitory-ssh").unwrap_err();
        assert_eq!(
            error,
            "Couldn't find the SSH program '/no/such/dir/browsitory-ssh'. Use an absolute path, \
             or the name of a program on PATH."
        );
        assert_eq!(
            check_ssh_program(Some("/no/such/dir/browsitory-ssh")),
            Err(error)
        );
    }

    #[test]
    fn a_relative_path_and_a_folder_are_refused() {
        assert!(resolve_ssh_program("bin/ssh").is_err());
        let dir = tempfile::TempDir::new().unwrap();
        assert!(resolve_ssh_program(dir.path().to_str().unwrap()).is_err());
    }

    #[test]
    fn a_control_character_is_refused_before_any_lookup() {
        assert_eq!(
            resolve_ssh_program("ssh\n-oProxyCommand=x"),
            Err("The SSH program contains a control character.".to_string())
        );
    }

    #[test]
    fn no_program_or_a_blank_one_means_the_built_in_transport() {
        assert_eq!(check_ssh_program(None), Ok(()));
        assert_eq!(check_ssh_program(Some("   ")), Ok(()));
    }

    #[cfg(unix)]
    fn sh(script: &str, timeout: Option<Duration>) -> Session {
        Session::start(
            Path::new("/bin/sh"),
            &["-c".to_string(), script.to_string()],
            false,
            timeout,
        )
        .unwrap()
    }

    #[cfg(unix)]
    fn read_all(session: &mut Session) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut buf = [0u8; 7];
        loop {
            let n = session.read(&mut buf)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..n]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_session_passes_bytes_both_ways() {
        let mut session = sh("head -c 11; printf ' back'", Some(Duration::from_secs(10)));
        session.write(b"hello ").unwrap();
        session.write(b"world").unwrap();
        assert_eq!(read_all(&mut session).unwrap(), b"hello world back");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_fails_reports_its_exit_code_and_last_lines() {
        let mut session = sh(
            "echo noise >&2; echo 'Permission denied (publickey).' >&2; exit 255",
            Some(Duration::from_secs(10)),
        );
        let error = read_all(&mut session).unwrap_err();
        assert_eq!(
            error,
            "The SSH program /bin/sh exited with code 255: noise\nPermission denied (publickey)."
        );
    }

    #[cfg(unix)]
    fn assert_gone(pid: i32) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        // SAFETY: signal 0 only checks that the process exists.
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(std::time::Instant::now() < deadline, "{pid} still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    fn pid_of(session: &mut Session) -> i32 {
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while session.read(&mut byte).unwrap() == 1 && byte[0] != b'\n' {
            line.push(byte[0]);
        }
        String::from_utf8(line).unwrap().parse().unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_silent_program_times_out_and_its_whole_group_is_killed() {
        let mut session = sh("sleep 30 & echo $!; wait", Some(Duration::from_millis(300)));
        let sleeper = pid_of(&mut session);
        let started = std::time::Instant::now();
        let error = session.read(&mut [0u8; 16]).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            error,
            "The SSH program /bin/sh sent nothing for 0.3 s and was stopped."
        );
        assert_gone(sleeper);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_reads_nothing_times_out_a_write() {
        let mut session = sh("echo $$; exec sleep 30", Some(Duration::from_millis(300)));
        let pid = pid_of(&mut session);
        let started = std::time::Instant::now();
        let chunk = vec![b'x'; 1 << 20];
        let error = (0..8)
            .find_map(|_| session.write(&chunk).err())
            .expect("a write times out");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            error,
            "The SSH program /bin/sh took nothing for 0.3 s and was stopped."
        );
        assert_gone(pid);
    }

    #[cfg(unix)]
    #[test]
    fn closing_a_session_ends_a_program_that_ignores_its_input_closing() {
        let mut session = sh("echo $$; exec sleep 30", Some(Duration::from_secs(60)));
        let pid = pid_of(&mut session);
        let started = std::time::Instant::now();
        drop(session);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_gone(pid);
    }

    #[cfg(unix)]
    #[test]
    fn an_interactive_session_leaves_askpass_alone() {
        let mut session = sh(
            "printf %s \"${SSH_ASKPASS_REQUIRE-unset}\"",
            Some(Duration::from_secs(10)),
        );
        assert_eq!(read_all(&mut session).unwrap(), b"unset");
    }

    #[cfg(unix)]
    #[test]
    fn a_batch_session_turns_off_askpass() {
        let mut session = Session::start(
            Path::new("/bin/sh"),
            &[
                "-c".to_string(),
                "printf %s \"${SSH_ASKPASS_REQUIRE-unset}\"".to_string(),
            ],
            true,
            Some(Duration::from_secs(10)),
        )
        .unwrap();
        assert_eq!(read_all(&mut session).unwrap(), b"never");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_without_a_terminal_cannot_open_dev_tty() {
        let mut session = sh(
            "if (exec </dev/tty) 2>/dev/null; then printf tty; else printf none; fi",
            Some(Duration::from_secs(10)),
        );
        assert_eq!(read_all(&mut session).unwrap(), b"none");
    }
}
