//! `~/.ssh/config` as the built-in SSH transport reads it (#1467): `Host` blocks with patterns
//! and negations, first value wins, `HostName`, `User`, `Port`, `IdentityFile` (all of them, in
//! order) and `IdentitiesOnly`, `Include`. Each case is compared with what OpenSSH itself
//! resolves for the same file (`ssh -G -F <file> <alias>`).

mod common;

use std::path::Path;

use git_core::ssh_config::{identity_paths, resolve_in, with_home, SshHost};

/// OpenSSH's resolution of `alias` with `config`: hostname, user, port, identity files (as
/// written) and identitiesonly.
fn openssh(config: &Path, alias: &str) -> SshHost {
    let output = std::process::Command::new("ssh")
        .arg("-G")
        .arg("-F")
        .arg(config)
        .arg(alias)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run ssh -G");
    assert!(output.status.success(), "ssh -G: {output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let mut host = SshHost::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(' ') else {
            continue;
        };
        match key {
            "hostname" => host.host_name = value.to_string(),
            "user" => host.user = Some(value.to_string()),
            "port" => host.port = value.parse().unwrap(),
            "identityfile" => host.identity_files.push(value.to_string()),
            "identitiesonly" => host.identities_only = value == "yes",
            _ => {}
        }
    }
    host
}

/// Ours and OpenSSH's resolution of `alias` with a config file holding `text`. OpenSSH's user
/// is the local one when the file sets none, and its identity files are its built-in defaults
/// when the file names none: those are left out of the comparison.
fn both(text: &str, alias: &str) -> (SshHost, SshHost) {
    let dir = tempfile::TempDir::new().unwrap();
    let config = dir.path().join("config");
    std::fs::write(&config, text).unwrap();
    let ours = resolve_in(&config, alias);
    let mut theirs = openssh(&config, alias);
    if ours.user.is_none() {
        theirs.user = None;
    }
    if ours.identity_files.is_empty() {
        theirs.identity_files.clear();
    }
    (ours, theirs)
}

#[test]
fn an_alias_takes_its_host_name_user_port_and_identity_files() {
    if !test_support::require_tool("ssh") {
        return;
    }
    let text = "Host work\n  HostName github.com\n  User git\n  Port 2200\n  \
                IdentityFile ~/.ssh/work_%h_%r\n  IdentitiesOnly yes\n\
                Host *\n  IdentityFile %d/.ssh/all\n";

    let (ours, theirs) = both(text, "work");

    assert_eq!(
        ours,
        SshHost {
            host_name: "github.com".into(),
            user: Some("git".into()),
            port: 2200,
            identity_files: vec!["~/.ssh/work_%h_%r".into(), "%d/.ssh/all".into()],
            identities_only: true,
        }
    );
    assert_eq!(ours, theirs);
}

#[test]
fn a_host_without_a_block_keeps_its_name_and_port_22() {
    if !test_support::require_tool("ssh") {
        return;
    }
    let (ours, theirs) = both("Host other\n  HostName elsewhere\n", "plain.example");

    assert_eq!(ours.host_name, "plain.example");
    assert_eq!(ours.port, 22);
    assert_eq!(ours, theirs);
}

#[test]
fn the_first_value_wins_and_patterns_and_negations_match_as_in_openssh() {
    if !test_support::require_tool("ssh") {
        return;
    }
    let text = "Host *.example.com !bad.example.com\n  User ex\n  Port 2222\n\
                Host git?.example.com\n  User late\n  HostName %h.internal\n\
                Host *\n  User fallback\n  Port 2\n";

    for alias in ["git1.example.com", "bad.example.com", "other.org"] {
        let (ours, theirs) = both(text, alias);
        assert_eq!(ours, theirs, "{alias}");
    }
    let (ours, _) = both(text, "git1.example.com");
    assert_eq!(ours.user.as_deref(), Some("ex"));
    assert_eq!(ours.host_name, "git1.example.com.internal");
    let (bad, _) = both(text, "bad.example.com");
    assert_eq!(bad.user.as_deref(), Some("fallback"));
}

#[test]
fn keywords_ignore_case_and_take_an_equals_sign_and_quotes() {
    if !test_support::require_tool("ssh") {
        return;
    }
    let text = "# a comment\nhost quoted\n\thostname=\"example.org\"\n  PORT = 2022\n  \
                identityfile \"~/.ssh/my key\"\n";

    let (ours, theirs) = both(text, "quoted");

    assert_eq!(ours.host_name, "example.org");
    assert_eq!(ours.port, 2022);
    assert_eq!(ours.identity_files, ["~/.ssh/my key"]);
    assert_eq!(ours, theirs);
}

#[test]
fn an_include_reads_the_named_files_in_place() {
    if !test_support::require_tool("ssh") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let included = dir.path().join("work.conf");
    std::fs::write(
        &included,
        "Host work\n  HostName included.example\n  Port 2300\n",
    )
    .unwrap();
    let text = format!(
        "Include {}\nHost work\n  HostName later.example\n  User git\n",
        included.display()
    );

    let (ours, theirs) = both(&text, "work");

    assert_eq!(ours.host_name, "included.example");
    assert_eq!(ours.port, 2300);
    assert_eq!(ours, theirs);
}

#[test]
fn identity_files_expand_the_home_and_openssh_s_tokens() {
    let home = tempfile::TempDir::new().unwrap();
    let host = SshHost {
        host_name: "github.com".into(),
        user: Some("git".into()),
        port: 22,
        identity_files: vec![
            "~/.ssh/work_%h_%r".into(),
            "%d/keys/%%x".into(),
            "/abs/key".into(),
        ],
        identities_only: false,
    };

    let paths = with_home(home.path(), || identity_paths(&host, "work", "git"));

    assert_eq!(
        paths,
        [
            home.path().join(".ssh").join("work_github.com_git"),
            home.path().join("keys").join("%x"),
            std::path::PathBuf::from("/abs/key"),
        ]
    );
}

#[test]
fn without_identity_files_the_defaults_libssh2_can_use_are_tried() {
    let home = tempfile::TempDir::new().unwrap();
    let host = SshHost {
        host_name: "github.com".into(),
        port: 22,
        ..SshHost::default()
    };

    let paths = with_home(home.path(), || identity_paths(&host, "github.com", "git"));

    let ssh = home.path().join(".ssh");
    assert_eq!(
        paths,
        [
            ssh.join("id_rsa"),
            ssh.join("id_ecdsa"),
            ssh.join("id_ed25519")
        ]
    );
}

#[test]
fn the_user_s_config_is_read_from_the_home_folder() {
    let home = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(home.path().join(".ssh")).unwrap();
    std::fs::write(
        home.path().join(".ssh").join("config"),
        "Host alias\n  HostName real.example\n  Port 2201\n",
    )
    .unwrap();

    let host = with_home(home.path(), || git_core::ssh_config::resolve("alias"));

    assert_eq!(host.host_name, "real.example");
    assert_eq!(host.port, 2201);
}
