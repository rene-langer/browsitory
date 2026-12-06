use super::*;

fn co_author(value: &str) -> git_core::commit::Trailer {
    git_core::commit::Trailer {
        key: "Co-authored-by".into(),
        value: value.into(),
    }
}

fn head_commit_message(repo: &Repository) -> String {
    repo.head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .message()
        .unwrap()
        .to_string()
}

#[test]
fn get_file_sides_returns_both_sides_of_an_unstaged_edit() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "img.png", "foo");
    commit_all(&repo, "first");
    write_file(dir.path(), "img.png", "foobar");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let sides = worker
        .handle()
        .get_file_sides("img.png".into(), git_core::tools::DiffSource::Unstaged)
        .unwrap();
    assert_eq!(
        sides.old,
        git_core::diff::FileSide::Loaded {
            bytes: b"foo".to_vec()
        }
    );
    assert_eq!(
        sides.new,
        git_core::diff::FileSide::Loaded {
            bytes: b"foobar".to_vec()
        }
    );
    assert!(worker
        .handle()
        .get_file_sides("../x.png".into(), git_core::tools::DiffSource::Unstaged)
        .unwrap_err()
        .message
        .contains("path must be relative to the repository"));
}

#[test]
fn commit_appends_trailers_and_refuses_an_invalid_one() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("a.txt".into()).unwrap();

    let bad = git_core::commit::Trailer {
        key: "Bad key".into(),
        value: "x".into(),
    };
    assert_eq!(
        handle
            .commit("Add a".into(), false, vec![bad], mpsc::channel().0)
            .unwrap_err(),
        crate::wire::ErrorDto::from("Invalid trailer \"Bad key: x\".")
    );
    assert!(repo.head().is_err(), "nothing was committed");

    let outcome = handle
        .commit(
            "Add a".into(),
            false,
            vec![co_author("Ada <ada@x.org>")],
            mpsc::channel().0,
        )
        .unwrap();
    assert!(matches!(
        outcome,
        git_core::commit::CommitOutcome::Committed { .. }
    ));
    assert_eq!(
        head_commit_message(&repo),
        "Add a\n\nCo-authored-by: Ada <ada@x.org>\n"
    );
}

const SIGN_OFF: &str = "Signed-off-by: Test User <test@example.com>";

/// #1299: the sign-off comes after the co-authors, in the same trailer block.
#[test]
fn a_signed_off_commit_ends_with_the_committers_sign_off_after_its_co_authors() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("a.txt".into()).unwrap();

    handle
        .commit_with_sign_off(
            "Add a".into(),
            false,
            vec![co_author("Ada <ada@x.org>")],
            true,
            mpsc::channel().0,
        )
        .unwrap();

    assert_eq!(
        head_commit_message(&repo),
        format!("Add a\n\nCo-authored-by: Ada <ada@x.org>\n{SIGN_OFF}\n")
    );
}

/// #1328: with `commit.cleanup=strip`, trailing comment lines go, so the co-author and the
/// sign-off join the trailer block before them, as `git commit --trailer … -s` puts them; with
/// `commit.verbose`, they go before the scissors line, which cuts what follows.
#[test]
fn trailers_go_before_what_the_cleanup_drops() {
    if !test_support::require_tool("git") {
        return;
    }
    let cases: [(&str, &str, &str); 2] = [
        ("commit.cleanup", "strip", "Add a\n\nKey: v\n# note\n"),
        (
            "commit.verbose",
            "true",
            "Add a\n\nKey: v\n# ------------------------ >8 ------------------------\ncut\n",
        ),
    ];
    for (key, value, message) in cases {
        let (dir, repo) = init_repo();
        repo.config().unwrap().set_str(key, value).unwrap();
        write_file(dir.path(), "a.txt", "a");
        let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
        let handle = worker.handle();
        handle.stage_file("a.txt".into()).unwrap();
        handle
            .commit_with_sign_off(
                message.into(),
                false,
                vec![co_author("Ada <ada@x.org>")],
                true,
                mpsc::channel().0,
            )
            .unwrap();
        let expected = format!("Add a\n\nKey: v\nCo-authored-by: Ada <ada@x.org>\n{SIGN_OFF}\n");
        assert_eq!(head_commit_message(&repo), expected, "{key}={value}");
        // git adds `--trailer`s after `-s`, Browsitory the sign-off last (#1299): each alone.
        for (flag, trailer) in [
            (
                "--trailer=Co-authored-by: Ada <ada@x.org>",
                "Co-authored-by: Ada <ada@x.org>",
            ),
            ("-s", SIGN_OFF),
        ] {
            let output = test_support::git(
                dir.path(),
                &["commit", "--allow-empty", "-q", flag, "-m", message],
            );
            assert!(output.status.success(), "{output:?}");
            assert_eq!(
                head_commit_message(&repo),
                format!("Add a\n\nKey: v\n{trailer}\n"),
                "git {flag}, {key}={value}"
            );
        }
    }
}

#[test]
fn a_signed_off_amend_signs_off_once() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("a.txt".into()).unwrap();
    handle
        .commit("Add a".into(), false, vec![], mpsc::channel().0)
        .unwrap();

    handle
        .amend_commit_with_sign_off("Add a".into(), false, None, vec![], true, mpsc::channel().0)
        .unwrap();
    assert_eq!(head_commit_message(&repo), format!("Add a\n\n{SIGN_OFF}\n"));

    // Amending again with the signed-off message, as the commit box loads it.
    handle
        .amend_commit_with_sign_off(
            format!("Add a\n\n{SIGN_OFF}\n"),
            false,
            None,
            vec![],
            true,
            mpsc::channel().0,
        )
        .unwrap();
    assert_eq!(head_commit_message(&repo), format!("Add a\n\n{SIGN_OFF}\n"));
}

#[test]
fn without_sign_off_no_sign_off_is_added() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("a.txt".into()).unwrap();

    handle
        .commit_with_sign_off("Add a".into(), false, vec![], false, mpsc::channel().0)
        .unwrap();

    assert_eq!(head_commit_message(&repo), "Add a\n");
}

#[test]
fn an_empty_message_with_trailers_is_refused_for_commit_and_amend() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("a.txt".into()).unwrap();

    assert_eq!(
        handle
            .commit(
                " \n\n".into(),
                false,
                vec![co_author("Ada <ada@x.org>")],
                mpsc::channel().0,
            )
            .unwrap_err(),
        crate::wire::ErrorDto::from("Aborting commit due to empty commit message.")
    );
    assert!(repo.head().is_err(), "nothing was committed");

    handle
        .commit("Add a".into(), false, vec![], mpsc::channel().0)
        .unwrap();
    let before = repo.head().unwrap().target();
    assert_eq!(
        handle
            .amend_commit(
                "".into(),
                false,
                None,
                vec![co_author("Ada <ada@x.org>")],
                mpsc::channel().0,
            )
            .unwrap_err(),
        crate::wire::ErrorDto::from("Aborting commit due to empty commit message.")
    );
    assert_eq!(
        repo.head().unwrap().target(),
        before,
        "HEAD was not amended"
    );
}

#[cfg(unix)]
#[test]
fn the_commit_msg_hook_sees_the_trailers() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    let seen = dir.path().join("seen.txt");
    install_hook(
        &repo,
        "commit-msg",
        &format!("cp \"$1\" '{}'", seen.display()),
    );
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("a.txt".into()).unwrap();
    handle
        .commit(
            "Add a".into(),
            false,
            vec![co_author("Ada <ada@x.org>")],
            mpsc::channel().0,
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "Add a\n\nCo-authored-by: Ada <ada@x.org>\n"
    );
}

/// Reword… on the latest commit (#981): the message only, staged changes stay staged; one undo
/// step named after it.
#[test]
fn reword_head_keeps_staged_changes_out_of_the_commit() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "first");
    let old_tree = repo.head().unwrap().peel_to_commit().unwrap().tree_id();
    write_file(dir.path(), "b.txt", "b");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("b.txt".into()).unwrap();
    handle
        .reword_head("first, reworded".into(), false, mpsc::channel().0)
        .unwrap();
    assert_eq!(head_commit_message(&repo), "first, reworded\n");
    assert_eq!(
        repo.head().unwrap().peel_to_commit().unwrap().tree_id(),
        old_tree
    );
    let status = handle.get_status().unwrap();
    assert!(
        status
            .iter()
            .any(|entry| entry.path == "b.txt" && entry.staged),
        "b.txt is still staged: {status:?}"
    );
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Reword “first, reworded”")
    );
}

#[test]
fn amend_commit_overrides_the_author_and_appends_trailers() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "first");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .amend_commit(
            "first".into(),
            false,
            Some(git_core::commit::SignatureInput {
                name: "Ada".into(),
                email: "ada@x.org".into(),
            }),
            vec![co_author("Bob <bob@x.org>")],
            mpsc::channel().0,
        )
        .unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.author().name().ok(), Some("Ada"));
    assert_eq!(head.author().email().ok(), Some("ada@x.org"));
    assert_eq!(head.committer().name().ok(), Some("Test User"));
    assert_eq!(
        head.message().ok(),
        Some("first\n\nCo-authored-by: Bob <bob@x.org>\n")
    );
    drop(head);

    let before = repo.head().unwrap().target();
    assert_eq!(
        handle
            .amend_commit(
                "first".into(),
                false,
                Some(git_core::commit::SignatureInput {
                    name: "Ada".into(),
                    email: "".into(),
                }),
                Vec::new(),
                mpsc::channel().0,
            )
            .unwrap_err(),
        crate::wire::ErrorDto::from("Invalid author. Use a name and an email address.")
    );
    assert_eq!(repo.head().unwrap().target(), before);
}

/// #1283: the guide promises the authors of the last 1,000 commits, so more than the 20 the
/// picker shows before you type.
#[test]
fn list_recent_authors_returns_every_author_of_the_walk() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "mine");
    let tree = repo.head().unwrap().peel_to_tree().unwrap();
    for i in 1..=25 {
        let when = git2::Time::new(1_700_000_000 + i64::from(i), 0);
        let author =
            git2::Signature::new(&format!("Author {i}"), &format!("a{i}@x.org"), &when).unwrap();
        let parent = repo.head().unwrap().peel_to_commit().unwrap();
        repo.commit(Some("HEAD"), &author, &author, "theirs", &tree, &[&parent])
            .unwrap();
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let authors = worker.handle().list_recent_authors().unwrap();
    let emails: Vec<String> = authors.into_iter().map(|a| a.email).collect();
    let expected: Vec<String> = (1..=25).rev().map(|i| format!("a{i}@x.org")).collect();
    assert_eq!(emails, expected);
}

#[test]
fn list_recent_authors_excludes_the_current_user() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "mine");
    write_file(dir.path(), "b.txt", "b");
    {
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("b.txt")).unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let ada = git2::Signature::now("Ada", "ada@x.org").unwrap();
        let parent = repo.head().unwrap().peel_to_commit().unwrap();
        repo.commit(Some("HEAD"), &ada, &ada, "hers", &tree, &[&parent])
            .unwrap();
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    assert_eq!(
        worker.handle().list_recent_authors().unwrap(),
        vec![git_core::commit::SignatureInput {
            name: "Ada".into(),
            email: "ada@x.org".into()
        }]
    );
}

// #1276: the commit box's starting text, from `commit.template` relative to the work tree.
#[test]
fn get_commit_template_reads_the_template_without_its_comment_lines() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "template.txt", "# A comment\nTicket: \n");
    repo.config()
        .unwrap()
        .set_str("commit.template", "template.txt")
        .unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    assert_eq!(
        worker.handle().get_commit_template().unwrap(),
        Some("Ticket:".to_string())
    );
}
