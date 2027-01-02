mod common;

use std::thread;
use std::time::Duration;

use common::{git, Repo};
use serde_json::Value;
use tempfile::tempdir;

#[test]
fn lock_lifecycle_uses_separate_git_directory() {
    let temp = tempdir().unwrap();
    let worktree = temp.path().join("worktree");
    let git_dir = temp.path().join("metadata").join("repo.git");
    std::fs::create_dir(&worktree).unwrap();
    std::fs::create_dir(git_dir.parent().unwrap()).unwrap();
    git(
        &worktree,
        &[
            "init",
            "-q",
            "--separate-git-dir",
            git_dir.to_str().unwrap(),
        ],
    );
    assert!(worktree.join(".git").is_file());

    let runtime_dir = temp.path().join("runtime");
    std::fs::create_dir(&runtime_dir).unwrap();
    let repo = Repo {
        dir: worktree,
        runtime_dir,
        no_daemon: true,
    };
    let actor = repo.ok(&["init", "--no-agents-md"]);

    let resource = "path:src/";
    let acquired = repo.ok(&["lock", "acquire", resource, "--ttl", "60"]);
    assert_eq!(acquired["resource"], resource);
    assert_eq!(acquired["owner"], actor["actor_id"]);
    let status = repo.ok(&["lock", "status"]);
    assert_eq!(status["total"], 1);
    assert_eq!(status["locks"][0]["resource"], resource);
    assert_eq!(status["locks"][0]["owner"], actor["actor_id"]);
    assert_eq!(status["locks"][0]["expired"], false);

    let renewed = repo.ok(&["lock", "renew", resource, "--ttl", "300"]);
    assert!(
        renewed["expires_unix_ms"].as_u64().unwrap()
            > acquired["expires_unix_ms"].as_u64().unwrap()
    );
    let status = repo.ok(&["lock", "status"]);
    assert_eq!(
        status["locks"][0]["expires_unix_ms"],
        renewed["expires_unix_ms"]
    );

    repo.ok(&["lock", "acquire", "path:old/", "--ttl", "1"]);
    thread::sleep(Duration::from_secs(1));
    let gc = repo.ok(&["lock", "gc"]);
    assert_eq!(gc["removed"], 1);
    assert_eq!(gc["kept"], 1);
    let status = repo.ok(&["lock", "status"]);
    assert_eq!(status["total"], 1);
    assert_eq!(status["locks"][0]["resource"], resource);

    let released = repo.ok(&["lock", "release", resource]);
    assert_eq!(released["released"], true);
    assert_eq!(repo.ok(&["lock", "status"])["total"], 0);
}

#[test]
fn lock_acquire_reports_conflict_with_another_actor() {
    let temp = tempdir().unwrap();
    let repo = Repo::init(
        &temp.path().join("repo"),
        &temp.path().join("runtime"),
        None,
    );
    let other_actor = repo.ok(&["actor", "init", "--label", "other"]);
    let other_id = other_actor["actor_id"].as_str().unwrap();
    let resource = "path:src/";
    let acquired = repo.ok(&["lock", "acquire", resource]);
    assert_ne!(acquired["owner"], other_id);

    let output = repo.run(&["--json", "--actor", other_id, "lock", "acquire", resource]);
    assert_eq!(output.status.code(), Some(4));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["ok"], false);
    assert_eq!(error["error"]["code"], "conflict");
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains(acquired["owner"].as_str().unwrap()));
    assert_eq!(
        repo.ok(&["lock", "status"])["locks"][0]["owner"],
        acquired["owner"]
    );
}
