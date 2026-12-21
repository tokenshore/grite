//! Sharing and pinning actor public keys across clones.
//!
//! Clone A signs events with an actor key and exports it to a trusted keys
//! file. Clone B, which has never seen A's actor config, verifies A's
//! events against that file with `grite db verify --trusted-keys`.

mod common;

use common::{bare_remote, Repo};
use serde_json::Value;
use tempfile::TempDir;

fn signing_actor(repo: &Repo, label: &str) -> String {
    let data = repo.ok(&["actor", "init", "--generate-key", "--label", label]);
    let id = data["actor_id"].as_str().unwrap().to_string();
    repo.ok(&["actor", "use", &id]);
    id
}

fn verify_json(repo: &Repo, args: &[&str]) -> (bool, Value) {
    let mut full = vec!["--json", "db", "verify"];
    full.extend_from_slice(args);
    let out = repo.run(&full);
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    (out.status.success(), v["data"].clone())
}

#[test]
fn pinned_keys_verify_another_clones_signatures() {
    let tmp = TempDir::new().unwrap();
    let remote = bare_remote(&tmp.path().join("remote.git"));
    let runtime = tmp.path().join("run");
    let a = Repo::init(&tmp.path().join("a"), &runtime, Some(&remote));
    let b = Repo::init(&tmp.path().join("b"), &runtime, Some(&remote));

    let actor_a = signing_actor(&a, "alice");
    let issue = a.create_issue("signed by alice", &[]);
    a.comment(&issue, "also signed");

    // Export A's key into a committed-style file inside A's work tree.
    let keys_file = tmp.path().join("a/.grite/trusted-keys.toml");
    let data = a.ok(&[
        "actor",
        "export-keys",
        "--output",
        keys_file.to_str().unwrap(),
    ]);
    assert_eq!(data["added"], 1);
    let text = std::fs::read_to_string(&keys_file).unwrap();
    assert!(text.contains(&actor_a), "{}", text);
    assert!(text.contains("alice"), "{}", text);

    // Exporting again is idempotent.
    let data = a.ok(&[
        "actor",
        "export-keys",
        "--output",
        keys_file.to_str().unwrap(),
    ]);
    assert_eq!(data["added"], 0);
    assert_eq!(data["total"], 1);

    a.ok(&["sync"]);
    b.ok(&["sync"]);

    // Without pinned keys, B has no key for A's actor.
    let (success, data) = verify_json(&b, &[]);
    assert!(success, "plain db verify keeps exiting 0");
    assert_eq!(data["key_source"], "local_actors");
    assert_eq!(data["signatures_valid"], 0);
    assert!(data["error_count"].as_u64().unwrap() >= 2);

    // With the pinned file, every event checks out.
    let (success, data) = verify_json(&b, &["--trusted-keys", keys_file.to_str().unwrap()]);
    assert!(success, "pinned verify failed: {}", data);
    assert_eq!(data["key_source"], "trusted_keys");
    assert_eq!(data["keys_available"], 1);
    assert_eq!(data["error_count"], 0);
    assert_eq!(data["signatures_valid"], data["events_checked"]);

    // A file that pins A's actor to some other key must fail verification.
    let wrong = tmp.path().join("wrong.toml");
    std::fs::write(
        &wrong,
        format!(
            "[[actor]]\nactor_id = \"{}\"\npublic_key = \"{}\"\n",
            actor_a,
            "ab".repeat(32)
        ),
    )
    .unwrap();
    let (success, data) = verify_json(&b, &["--trusted-keys", wrong.to_str().unwrap()]);
    assert!(!success, "verify passed with the wrong pinned key");
    assert_eq!(data["signatures_valid"], 0);

    // An unsigned event from B's own actor is not trusted either.
    b.create_issue("unsigned, from b", &[]);
    let (success, data) = verify_json(&b, &["--trusted-keys", keys_file.to_str().unwrap()]);
    assert!(!success, "verify passed with an unsigned event");
    assert_eq!(data["error_count"], 1);
}

#[test]
fn export_refuses_to_replace_a_pinned_key() {
    let tmp = TempDir::new().unwrap();
    let runtime = tmp.path().join("run");
    let a = Repo::init(&tmp.path().join("a"), &runtime, None);
    let actor_a = signing_actor(&a, "alice");

    let keys_file = tmp.path().join("keys.toml");
    std::fs::write(
        &keys_file,
        format!(
            "[[actor]]\nactor_id = \"{}\"\npublic_key = \"{}\"\n",
            actor_a,
            "ab".repeat(32)
        ),
    )
    .unwrap();
    let out = a.run(&[
        "--json",
        "actor",
        "export-keys",
        "--output",
        keys_file.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    let text = std::fs::read_to_string(&keys_file).unwrap();
    assert!(text.contains(&"ab".repeat(32)), "pinned key was replaced");
}
