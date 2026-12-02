use config::{
    get_commit_message_settings_at, set_commit_message_settings_at, CommitMessageSettings,
};

#[test]
fn defaults_round_trip_and_clamp() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    assert_eq!(
        get_commit_message_settings_at(&file).unwrap(),
        CommitMessageSettings {
            summary_limit: 50,
            body_rulers: vec![72],
            show_ruler: true,
            spell_check: true
        }
    );
    let custom = CommitMessageSettings {
        summary_limit: 60,
        body_rulers: vec![80],
        show_ruler: false,
        spell_check: true,
    };
    set_commit_message_settings_at(&file, &custom).unwrap();
    assert_eq!(get_commit_message_settings_at(&file).unwrap(), custom);
    set_commit_message_settings_at(
        &file,
        &CommitMessageSettings {
            summary_limit: 1,
            body_rulers: vec![999],
            show_ruler: true,
            spell_check: true,
        },
    )
    .unwrap();
    assert_eq!(
        get_commit_message_settings_at(&file).unwrap(),
        CommitMessageSettings {
            summary_limit: 10,
            body_rulers: vec![200],
            show_ruler: true,
            spell_check: true
        }
    );
}

#[test]
fn commit_message_settings_coexist_with_other_tables_and_lists() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    config::add_recent_repo_at(&file, std::path::Path::new("/r")).unwrap();
    config::set_diff_settings_at(
        &file,
        &config::DiffSettings {
            ignore_whitespace: true,
            context_lines: 5,
            syntax_highlight: false,
            word_wrap: config::WordWrap::On,
            algorithm: config::DiffAlgorithm::Default,
            show_whitespace: true,
            expand_untracked: false,
            auto_split_width: 1000,
        },
    )
    .unwrap();
    config::set_external_tool_settings_at(
        &file,
        &config::ExternalToolSettings {
            editor: Some("code".into()),
            terminal: None,
        },
    )
    .unwrap();
    config::save_workspace_at(&file, "w", std::path::Path::new("/w"), &[]).unwrap();
    set_commit_message_settings_at(
        &file,
        &CommitMessageSettings {
            summary_limit: 55,
            body_rulers: vec![72],
            show_ruler: true,
            spell_check: true,
        },
    )
    .unwrap();
    assert_eq!(
        config::get_diff_settings_at(&file).unwrap().context_lines,
        5
    );
    assert_eq!(
        config::get_external_tool_settings_at(&file)
            .unwrap()
            .editor
            .as_deref(),
        Some("code")
    );
    assert_eq!(config::list_recent_repos_at(&file).unwrap().len(), 1);
    assert_eq!(
        get_commit_message_settings_at(&file).unwrap().summary_limit,
        55
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("[commit_message]"), "{text}");
}

#[test]
fn a_partial_table_fills_in_defaults() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(&file, "[commit_message]\nsummary_limit = 65\n").unwrap();
    assert_eq!(
        get_commit_message_settings_at(&file).unwrap(),
        CommitMessageSettings {
            summary_limit: 65,
            body_rulers: vec![72],
            show_ruler: true,
            spell_check: true
        }
    );
}

fn settings_with_rulers(body_rulers: Vec<u32>) -> CommitMessageSettings {
    CommitMessageSettings {
        body_rulers,
        ..CommitMessageSettings::default()
    }
}

// #1259: a file from before several rulers holds one `body_ruler`; it reads back as that one
// column, with its other keys unchanged.
#[test]
fn a_single_stored_ruler_column_reads_back_unchanged() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(
        &file,
        "[commit_message]\nsummary_limit = 60\nbody_ruler = 80\nshow_ruler = false\n",
    )
    .unwrap();
    assert_eq!(
        get_commit_message_settings_at(&file).unwrap(),
        CommitMessageSettings {
            summary_limit: 60,
            body_rulers: vec![80],
            show_ruler: false,
            spell_check: true
        }
    );
}

// #1259: several columns are kept in order, each clamped, each once. `body_ruler` keeps the
// widest for an older version, which knows one column only.
#[test]
fn several_ruler_columns_are_stored_sorted_clamped_and_once_each() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    set_commit_message_settings_at(&file, &settings_with_rulers(vec![72, 50, 72, 5, 999])).unwrap();
    assert_eq!(
        get_commit_message_settings_at(&file).unwrap().body_rulers,
        vec![10, 50, 72, 200]
    );
    let table: toml::Table = toml::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let stored = table["commit_message"].as_table().unwrap();
    assert_eq!(
        stored["body_rulers"],
        toml::Value::Array(vec![10.into(), 50.into(), 72.into(), 200.into()])
    );
    assert_eq!(stored["body_ruler"], toml::Value::Integer(200));
}

#[test]
fn at_most_max_body_rulers_columns_are_kept_the_lowest_first() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    let many: Vec<u32> = (0..12).map(|i| 100 - i).collect();
    set_commit_message_settings_at(&file, &settings_with_rulers(many)).unwrap();
    let kept = get_commit_message_settings_at(&file).unwrap().body_rulers;
    assert_eq!(kept.len(), config::MAX_BODY_RULERS);
    assert_eq!(
        kept,
        (89..89 + config::MAX_BODY_RULERS as u32).collect::<Vec<_>>()
    );
}

#[test]
fn no_ruler_column_reads_back_as_none() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    set_commit_message_settings_at(&file, &settings_with_rulers(vec![])).unwrap();
    assert_eq!(
        get_commit_message_settings_at(&file).unwrap().body_rulers,
        Vec::<u32>::new()
    );
}

// A list this version can't read costs the list, not the file: the single column stands in.
#[test]
fn an_unreadable_column_list_falls_back_to_the_single_column() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(
        &file,
        "recent_repos = []\n\n[commit_message]\nbody_rulers = \"wide\"\nbody_ruler = 80\nsummary_limit = 55\n",
    )
    .unwrap();
    let settings = get_commit_message_settings_at(&file).unwrap();
    assert_eq!(settings.body_rulers, vec![80]);
    assert_eq!(settings.summary_limit, 55);
}

// #1259: spell checking is on unless turned off, and the choice is kept.
#[test]
fn spell_check_is_on_by_default_and_kept_when_turned_off() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    assert!(get_commit_message_settings_at(&file).unwrap().spell_check);
    set_commit_message_settings_at(
        &file,
        &CommitMessageSettings {
            spell_check: false,
            ..CommitMessageSettings::default()
        },
    )
    .unwrap();
    assert!(!get_commit_message_settings_at(&file).unwrap().spell_check);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("spell_check = false"), "{text}");
}
