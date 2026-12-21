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
