use config::{
    get_external_tool_settings_at, get_ssh_settings_at, set_external_tool_settings_at,
    set_ssh_settings_at, ExternalToolSettings, SshSettings,
};

#[test]
fn defaults_to_the_built_in_transport() {
    let dir = tempfile::TempDir::new().unwrap();
    assert_eq!(
        get_ssh_settings_at(&dir.path().join("config.toml")).unwrap(),
        SshSettings { program: None }
    );
}

#[test]
fn round_trips_as_its_own_table_next_to_the_tools() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    let tools = ExternalToolSettings {
        editor: Some("code".into()),
        terminal: None,
    };
    set_external_tool_settings_at(&file, &tools).unwrap();
    let wanted = SshSettings {
        program: Some(r"C:\Program Files\PuTTY\plink.exe".into()),
    };
    set_ssh_settings_at(&file, &wanted).unwrap();
    assert_eq!(get_ssh_settings_at(&file).unwrap(), wanted);
    assert_eq!(get_external_tool_settings_at(&file).unwrap(), tools);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("[ssh]"), "{text}");
}

#[test]
fn a_blank_program_is_stored_as_unset_and_a_program_trimmed() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    set_ssh_settings_at(
        &file,
        &SshSettings {
            program: Some("  /usr/bin/ssh \t".into()),
        },
    )
    .unwrap();
    assert_eq!(
        get_ssh_settings_at(&file).unwrap(),
        SshSettings {
            program: Some("/usr/bin/ssh".into())
        }
    );
    set_ssh_settings_at(
        &file,
        &SshSettings {
            program: Some("   ".into()),
        },
    )
    .unwrap();
    assert_eq!(
        get_ssh_settings_at(&file).unwrap(),
        SshSettings { program: None }
    );
}

#[test]
fn a_hand_written_table_is_read() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(&file, "[ssh]\nprogram = \"ssh\"\n").unwrap();
    assert_eq!(
        get_ssh_settings_at(&file).unwrap(),
        SshSettings {
            program: Some("ssh".into())
        }
    );
}
