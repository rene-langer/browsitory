//! Git LFS through the worker (#1470): a branch switch downloads a missing LFS object with the
//! worker's own host (reqwest, its credentials), installed on the worker's thread.

use super::*;
use test_support::LfsServer;

const CONTENT: &[u8] = b"through the worker\n";
/// `CONTENT`'s SHA-256.
const OID: &str = "809f556eee52b46f727b312d9c1143fa0b5325a1d3cf46a438ff852e9e3a0076";

#[test]
fn a_switch_through_the_worker_downloads_the_lfs_object() {
    crate::pull_requests::install_crypto_provider();
    let server = LfsServer::start(None);
    let (dir, repo) = init_repo();
    std::fs::write(repo.path().join(USER_CONFIG), "").unwrap();
    set_user_config(&repo, "filter.lfs.process", "git-lfs filter-process");
    set_user_config(&repo, "filter.lfs.required", "true");
    repo.remote("origin", &server.url("org/repo.git")).unwrap();
    write_file(dir.path(), ".gitattributes", "*.bin filter=lfs -text\n");
    commit_all(&repo, "base");
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{OID}\nsize {}\n",
        CONTENT.len()
    );
    server.put_object(OID, CONTENT);
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let mut builder = repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
    builder
        .insert("a.bin", repo.blob(pointer.as_bytes()).unwrap(), 0o100644)
        .unwrap();
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(
        Some("refs/heads/other"),
        &signature,
        &signature,
        "lfs",
        &tree,
        &[&head],
    )
    .unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    worker
        .handle()
        .switch_branch("other".into(), no_events())
        .unwrap();

    assert_eq!(std::fs::read(dir.path().join("a.bin")).unwrap(), CONTENT);
    assert_eq!(
        server
            .requests()
            .into_iter()
            .filter(|request| request.path.ends_with("/objects/batch"))
            .map(|request| request.path)
            .collect::<Vec<_>>(),
        ["/org/repo.git/info/lfs/objects/batch"]
    );
}

/// Three contents and their SHA-256s.
const MANY: [(&str, &str); 3] = [
    (
        "one\n",
        "2c8b08da5ce60398e1f19af0e5dccc744df274b826abe585eaba68c525434806",
    ),
    (
        "two\n",
        "27dd8ed44a83ff94d557f9fd0412ed5a8cbca69ea04922d88c01184a07300a5a",
    ),
    (
        "three\n",
        "f6936912184481f5edd4c304ce27c5a1a827804fc7f329f43d273b8621870776",
    ),
];

/// A repository whose user config runs Git LFS's driver, `*.bin` under Git LFS, and a branch
/// `branch` on top of its first commit adding `MANY`'s pointers as `f<n>.bin`, their objects on
/// `server` only.
fn repo_with_many(server: &LfsServer, branch: &str) -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    std::fs::write(repo.path().join(USER_CONFIG), "").unwrap();
    set_user_config(&repo, "filter.lfs.process", "git-lfs filter-process");
    set_user_config(&repo, "filter.lfs.required", "true");
    write_file(dir.path(), ".gitattributes", "*.bin filter=lfs -text\n");
    commit_all(&repo, "base");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let mut builder = repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
    for (index, (content, oid)) in MANY.iter().enumerate() {
        let pointer = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
            content.len()
        );
        server.put_object(oid, content.as_bytes());
        builder
            .insert(
                format!("f{index}.bin"),
                repo.blob(pointer.as_bytes()).unwrap(),
                0o100644,
            )
            .unwrap();
    }
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(
        Some(&format!("refs/heads/{branch}")),
        &signature,
        &signature,
        "lfs",
        &tree,
        &[&head],
    )
    .unwrap();
    drop((head, tree, builder, signature));
    (dir, repo)
}

fn assert_many_checked_out(dir: &Path, server: &LfsServer) {
    for (index, (content, _)) in MANY.iter().enumerate() {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("f{index}.bin"))).unwrap(),
            *content
        );
    }
    let batches = server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/objects/batch"))
        .count();
    assert_eq!(batches, 1);
}

/// #1529: the pull's checkout runs on the transfer helper; its downloads are batched there.
#[test]
fn a_pull_through_the_worker_asks_for_all_its_lfs_objects_in_one_batch_request() {
    crate::pull_requests::install_crypto_provider();
    let server = LfsServer::start(None);
    let (dir, repo) = repo_with_many(&server, "incoming");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    // The repository is its own remote, as `untracked_upstream` sets it up.
    repo.remote_with_fetch(
        "origin",
        dir.path().to_str().unwrap(),
        &format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"),
    )
    .unwrap();
    let mut config = repo.config().unwrap();
    config
        .set_str("remote.origin.lfsurl", &server.url("lfs"))
        .unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "origin")
        .unwrap();
    config
        .set_str(&format!("branch.{branch}.merge"), "refs/heads/incoming")
        .unwrap();
    drop(config);

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let (event_tx, _event_rx) = mpsc::channel();
    worker.handle().pull_current_upstream(event_tx).unwrap();

    assert_many_checked_out(dir.path(), &server);
}

#[test]
fn a_switch_through_the_worker_asks_for_all_its_lfs_objects_in_one_batch_request() {
    crate::pull_requests::install_crypto_provider();
    let server = LfsServer::start(None);
    let (dir, repo) = repo_with_many(&server, "other");
    repo.remote("origin", &server.url("org/repo.git")).unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    worker
        .handle()
        .switch_branch("other".into(), no_events())
        .unwrap();

    assert_many_checked_out(dir.path(), &server);
}
