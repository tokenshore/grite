//! A write whose git WAL append fails must fail, and must not leave the
//! event in the local store where it would never reach git.
//!
//! All commands run with `--no-daemon` so the tests never touch a daemon.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
        .current_dir(dir)
        .args(args)
        .status()
        .unwrap();
    assert!(st.success(), "git {:?} failed", args);
}

fn grite(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_grite"))
        .current_dir(dir)
        .env_remove("GRITE_HOME")
        .args(["--no-daemon", "--json"])
        .args(args)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    let out = grite(dir, args);
    assert!(
        out.status.success(),
        "grite {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    v["data"].clone()
}

fn issue_count(dir: &Path) -> usize {
    ok(dir, &["issue", "list"])["issues"]
        .as_array()
        .unwrap()
        .len()
}

#[test]
fn failed_wal_append_is_an_error_and_stores_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "user.name", "Test"]);
    ok(dir, &["init", "--no-agents-md"]);
    ok(dir, &["issue", "create", "--title", "first"]);
    assert_eq!(issue_count(dir), 1);

    // A stale ref lock makes every update of refs/grite/wal fail.
    let lock = dir.join(".git/refs/grite/wal.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(&lock, b"").unwrap();

    let out = grite(dir, &["issue", "create", "--title", "second"]);
    assert!(
        !out.status.success(),
        "issue create succeeded although the WAL append failed"
    );
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["ok"], false);
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("git WAL"),
        "unexpected error: {}",
        err
    );

    std::fs::remove_file(&lock).unwrap();

    // The failed write left nothing behind in the local store.
    assert_eq!(issue_count(dir), 1);

    // And writes work again once git is writable.
    ok(dir, &["issue", "create", "--title", "third"]);
    assert_eq!(issue_count(dir), 2);
}
