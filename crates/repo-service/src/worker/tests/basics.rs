use super::*;

#[test]
fn get_status_reflects_an_untracked_file() {
    let (dir, _repo) = init_repo();
    write_file(dir.path(), "untracked.txt", "hello");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let entries = worker.handle().get_status().unwrap();

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, "untracked.txt");
}

#[test]
fn the_change_stamp_follows_an_edit_made_outside_the_app() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let clean = handle.get_change_stamp().unwrap();
    assert_eq!(handle.get_change_stamp().unwrap(), clean);

    write_file(dir.path(), "file.txt", "hello, world");
    assert_ne!(handle.get_change_stamp().unwrap(), clean);
}

/// #841: one read answers both, from one scan.
#[test]
fn the_combined_read_answers_the_status_and_the_stamp() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "file.txt", "hello, world");
    write_file(dir.path(), "new.txt", "new");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let read = handle.get_status_with_stamp().unwrap();

    assert_eq!(read.status, handle.get_status().unwrap());
    assert_eq!(read.stamp, handle.get_change_stamp().unwrap());
}

/// #841: a status read writes the refreshed stat data of a touched file back to the index.
#[test]
fn a_status_read_refreshes_the_index_stat_data() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 60 * 60);
    std::fs::OpenOptions::new()
        .write(true)
        .open(dir.path().join("file.txt"))
        .unwrap()
        .set_modified(when)
        .unwrap();
    let seconds = when
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i32;

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    assert!(worker.handle().get_status().unwrap().is_empty());

    let index = git2::Index::open(&repo.path().join("index")).unwrap();
    let entry = index.get_path(std::path::Path::new("file.txt"), 0).unwrap();
    assert_eq!(entry.mtime.seconds(), seconds);
}

/// #845: the files of an untracked folder listed as one entry, on request.
#[test]
fn lists_the_files_of_an_untracked_folder() {
    let (dir, _repo) = init_repo();
    std::fs::create_dir_all(dir.path().join("big/deep")).unwrap();
    write_file(dir.path(), "big/a.txt", "a");
    write_file(dir.path(), "big/deep/b.txt", "b");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let files = worker
        .handle()
        .list_untracked_folder("big/".to_string())
        .unwrap();

    let paths: Vec<&str> = files.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(paths, vec!["big/a.txt", "big/deep/b.txt"]);
}

#[test]
fn spawn_fails_on_a_non_repository_path() {
    let dir = TempDir::new().unwrap();

    let result = Worker::spawn(dir.path().to_path_buf());

    assert!(result.is_err());
}

#[test]
fn get_commit_graph_reflects_a_commit() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let commits = worker
        .handle()
        .get_commit_graph(10, git_core::graph::GraphSelection::default(), None)
        .unwrap()
        .commits;

    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].summary, "initial commit");
}

#[test]
fn locate_commit_finds_a_commit_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    let id = repo.head().unwrap().target().unwrap().to_string();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let found = handle
        .locate_commit(
            id[..7].to_string(),
            git_core::graph::GraphSelection::default(),
        )
        .unwrap()
        .unwrap();
    let missing = handle
        .locate_commit(
            "no-such-branch".into(),
            git_core::graph::GraphSelection::default(),
        )
        .unwrap();

    assert_eq!(found.commit_id, id);
    assert_eq!(found.position, Some(0));
    assert_eq!(missing, None);
}

#[test]
fn merged_commits_list_what_a_merge_brought_in_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    let tree = base.tree().unwrap();
    let sig = repo.signature().unwrap();
    let side_id = repo
        .commit(None, &sig, &sig, "side work", &tree, &[&base])
        .unwrap();
    let side = repo.find_commit(side_id).unwrap();
    let merge = repo
        .commit(Some("HEAD"), &sig, &sig, "merge", &tree, &[&base, &side])
        .unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let merged = handle.get_merged_commits(merge.to_string(), 10).unwrap();
    let collapsed = git_core::graph::GraphSelection {
        first_parent: true,
        ..Default::default()
    };
    let rows = handle
        .get_commit_graph(10, collapsed, None)
        .unwrap()
        .commits;

    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].id, side_id.to_string());
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].merged_count, Some(1));
}

#[test]
fn commit_stats_count_a_commit_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "one\ntwo\n");
    commit_all(&repo, "initial commit");
    let id = repo.head().unwrap().target().unwrap().to_string();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let entries = handle.get_commit_stats(vec![id.clone()], true).unwrap();

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].commit_id, id);
    let stats = entries[0].stats.as_ref().unwrap();
    assert_eq!(stats.files_changed, 1);
    assert_eq!(stats.insertions, 2);
    assert_eq!(stats.deletions, 0);
    assert_eq!(stats.files[0].path, "file.txt");
}

#[test]
fn commit_details_come_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "one\n");
    commit_all(&repo, "initial commit");
    let id = repo.head().unwrap().target().unwrap().to_string();
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let details = handle.get_commit_details(id).unwrap();

    assert_eq!(details.branches, vec![branch]);
    assert!(details.complete, "one branch fits the budget");
    assert_eq!(details.committer.name, details.author.name);

    let missing = handle.get_commit_details("1".repeat(40));
    assert!(missing.is_err());
}

#[test]
fn stage_then_commit_round_trips_through_the_worker() {
    let (dir, _repo) = init_repo();
    write_file(dir.path(), "new.txt", "hello");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("new.txt".into()).unwrap();
    let result = handle.commit("message".into(), false, Vec::new(), mpsc::channel().0);

    assert!(result.is_ok());
    assert!(handle.get_status().unwrap().is_empty());
}

#[test]
fn get_commit_signature_reports_unsigned_for_a_plain_commit() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "plain");
    let id = repo.head().unwrap().target().unwrap().to_string();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let signature = worker.handle().get_commit_signature(id).unwrap();

    assert_eq!(
        signature.status,
        git_core::signing::SignatureStatus::Unsigned
    );
}

#[test]
fn get_tag_signature_reports_unsigned_for_a_plain_tag_and_an_error_for_none() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "plain");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.tag(
        "v1",
        head.as_object(),
        &repo.signature().unwrap(),
        "v1\n",
        false,
    )
    .unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let signature = worker.handle().get_tag_signature("v1".into()).unwrap();

    assert_eq!(
        signature.status,
        git_core::signing::SignatureStatus::Unsigned
    );
    assert!(worker.handle().get_tag_signature("nope".into()).is_err());
}

#[test]
fn workdir_is_the_work_tree_root_even_when_opened_from_a_subdirectory() {
    let (dir, repo) = init_repo();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    write_file(dir.path(), "sub/a.txt", "a");
    commit_all(&repo, "initial");
    let worker = Worker::spawn(dir.path().join("sub")).unwrap();
    assert_eq!(
        worker.handle().workdir().unwrap().canonicalize().unwrap(),
        dir.path().canonicalize().unwrap()
    );
}

#[test]
fn external_tool_commands_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "old");
    commit_all(&repo, "initial");
    write_file(dir.path(), "a.txt", "new");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    assert_eq!(
        handle
            .read_file_version("a.txt".into(), git_core::tools::FileVersion::Index)
            .unwrap(),
        Some(b"old".to_vec())
    );
    // Hermetic error paths: both are checked before any git config is read.
    assert_eq!(
        handle
            .prepare_diff_tool("../a.txt".into(), git_core::tools::DiffSource::Unstaged)
            .unwrap_err(),
        crate::wire::ErrorDto::from("Invalid path.")
    );
    assert_eq!(
        handle.prepare_merge_tool("a.txt".into()).unwrap_err(),
        crate::wire::ErrorDto::from("no conflict found for path 'a.txt'")
    );
    assert!(handle.get_git_tools().is_ok());
    assert_eq!(
        handle.check_merge_target("a.txt".into()).unwrap_err(),
        crate::wire::ErrorDto::from("no conflict found for path 'a.txt'")
    );
}

#[test]
fn mark_resolved_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    commit_all(&repo, "base");
    let main = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();
    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "a.txt", "theirs\n");
    commit_all(&repo, "feature");
    git_core::branch::switch_branch(&repo, &main).unwrap();
    write_file(dir.path(), "a.txt", "ours\n");
    commit_all(&repo, "main");
    git_core::merge::start_merge(&repo, "feature", git_core::merge::MergeOptions::default())
        .unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.check_merge_target("a.txt".into()).unwrap();
    assert_eq!(
        handle.mark_resolved("a.txt".into(), false).unwrap(),
        git_core::merge::MarkResolvedOutcome::MarkersRemain
    );
    assert_eq!(
        handle.mark_resolved("a.txt".into(), true).unwrap(),
        git_core::merge::MarkResolvedOutcome::Resolved
    );
}

#[test]
fn whole_file_resolution_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    commit_all(&repo, "base");
    let main = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();
    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "a.txt", "theirs\n");
    commit_all(&repo, "feature");
    git_core::branch::switch_branch(&repo, &main).unwrap();
    write_file(dir.path(), "a.txt", "ours\n");
    commit_all(&repo, "main");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();
    handle
        .resolve_whole_file("a.txt".into(), git_core::merge::ConflictSide::Theirs)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "theirs\n"
    );
    assert!(!repo.index().unwrap().has_conflicts());
}

#[test]
fn root_files_are_listed_and_created_through_the_worker() {
    let (dir, _repo) = init_repo();
    write_file(dir.path(), ".gitattributes", "* text=auto\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    assert_eq!(handle.root_files(), Some(vec![".gitattributes".into()]));

    handle.create_root_file(".gitignore".into()).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(),
        ""
    );
    handle.create_root_file(".gitattributes".into()).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".gitattributes")).unwrap(),
        "* text=auto\n",
        "an existing file is left as it is"
    );
    assert_eq!(
        handle.create_root_file("notes.txt".into()).unwrap_err(),
        crate::wire::ErrorDto::from("Only .gitignore and .gitattributes can be created.")
    );
    assert!(!dir.path().join("notes.txt").exists());
}

/// #1418: `.git/info/exclude` for the editor, created when missing.
#[test]
fn info_exclude_is_found_and_created_through_the_worker() {
    let (dir, _repo) = init_repo();
    let _ = std::fs::remove_dir_all(dir.path().join(".git/info"));
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    let path = worker.handle().info_exclude_file().unwrap();

    assert_eq!(
        path.canonicalize().unwrap(),
        dir.path().join(".git/info/exclude").canonicalize().unwrap()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"");
}

#[test]
fn a_bare_repository_has_no_root_files() {
    let dir = TempDir::new().unwrap();
    Repository::init_bare(dir.path()).unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    assert_eq!(handle.root_files(), None);
    assert!(handle.create_root_file(".gitignore".into()).is_err());
    assert!(!dir.path().join(".gitignore").exists());
}

// #685: the next page resumes from the previous one's cursor.
#[test]
fn get_commit_graph_pages_with_a_cursor() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "one");
    commit_all(&repo, "first commit");
    write_file(dir.path(), "file.txt", "two");
    commit_all(&repo, "second commit");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let selection = git_core::graph::GraphSelection::default();
    let first = handle.get_commit_graph(1, selection.clone(), None).unwrap();
    assert_eq!(first.commits[0].summary, "second commit");
    let second = handle
        .get_commit_graph(1, selection, first.next_cursor)
        .unwrap();
    assert_eq!(second.commits[0].summary, "first commit");
    assert_eq!(second.next_cursor, None);
    assert!(!second.stale);
}

// #835: a first page with the loaded rows continues them: only the new commit is sent.
#[test]
fn get_commit_graph_after_continues_the_loaded_rows() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "one");
    commit_all(&repo, "first commit");
    write_file(dir.path(), "file.txt", "two");
    commit_all(&repo, "second commit");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let selection = git_core::graph::GraphSelection::default();
    let page = handle
        .get_commit_graph(10, selection.clone(), None)
        .unwrap();
    let loaded = git_core::graph::LoadedGraph {
        walk: page.walk,
        badges: page.badges,
        rows: page.commits.len(),
    };
    write_file(dir.path(), "file.txt", "three");
    commit_all(&repo, "third commit");

    let refreshed = handle
        .get_commit_graph_after(10, selection, None, Some(loaded))
        .unwrap();
    assert_eq!(refreshed.commits.len(), 1);
    assert_eq!(refreshed.commits[0].summary, "third commit");
    assert!(refreshed.refresh.is_some());
}

#[test]
fn a_running_worker_is_alive() {
    let (dir, _repo) = init_repo();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    assert!(worker.handle().is_alive());
}

#[test]
fn the_read_handle_answers_with_a_commits_files_and_message() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "Add two files\n\nWith a body.\n");
    let head = repo.head().unwrap().target().unwrap().to_string();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let reads = worker.handle().reads();

    assert_eq!(
        reads.get_commit_files(head.clone()).unwrap().files,
        ["a.txt", "b.txt"].map(|path| git_core::diff::ChangedFile {
            path: path.to_string(),
            old_path: None
        })
    );
    assert_eq!(
        reads.get_commit_message(head).unwrap(),
        "Add two files\n\nWith a body.\n"
    );
}

#[test]
fn the_read_handle_lists_a_remotes_branches() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    let head = repo.head().unwrap().target().unwrap();
    repo.reference("refs/remotes/origin/main", head, false, "test")
        .unwrap();
    repo.reference("refs/remotes/origin/feature", head, false, "test")
        .unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let branches = worker
        .handle()
        .reads()
        .list_remote_branches("origin".to_string())
        .unwrap();

    assert_eq!(branches, vec!["feature".to_string(), "main".to_string()]);
}

#[test]
fn user_command_values_are_filled_on_the_read_lane() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let head = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let values = worker
        .handle()
        .reads()
        .user_command_values(git_core::user_command::Context {
            commit: Some(head.clone()),
            paths: vec!["a.txt".to_string()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(values.commit, Some(head.clone()));
    assert_eq!(values.short_commit.as_deref(), Some(&head[..7]));
    let root = repo.workdir().unwrap();
    assert_eq!(values.repo, root.to_string_lossy());
    assert_eq!(
        values.path,
        Some(root.join("a.txt").to_string_lossy().into_owned())
    );
    assert_eq!(
        worker
            .handle()
            .reads()
            .user_command_values(git_core::user_command::Context {
                branch: Some("nope".to_string()),
                ..Default::default()
            })
            .unwrap_err()
            .message,
        "The branch nope isn't in this repository."
    );
}
