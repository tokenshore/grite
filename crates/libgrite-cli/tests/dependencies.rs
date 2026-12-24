use libgrite_cli::context::ActorSource;
use libgrite_cli::dep::{dep_add, dep_list, dep_remove, dep_topo};
use libgrite_cli::issue::issue_create;
use libgrite_cli::{
    DepAddOptions, DepListOptions, DepRemoveOptions, DepTopoOptions, GriteContext,
    IssueCreateOptions,
};
use libgrite_core::{
    actor_dir, generate_actor_id, id_to_hex, save_repo_config, ActorConfig, GriteError, RepoConfig,
};
use tempfile::TempDir;

fn setup() -> (TempDir, GriteContext) {
    let tmp = TempDir::new().unwrap();
    let repo = git2::Repository::init(tmp.path()).unwrap();
    let git_dir = repo.path().to_path_buf();
    let actor = generate_actor_id();
    let actor_id = id_to_hex(&actor);
    let ctx = GriteContext {
        data_dir: actor_dir(&git_dir, &actor_id),
        actor_config: ActorConfig::new(actor, None),
        actor_id,
        git_dir,
        source: ActorSource::Auto,
    };
    save_repo_config(
        &ctx.git_dir,
        &RepoConfig {
            default_actor: Some(ctx.actor_id.clone()),
            lock_policy: Some("off".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    (tmp, ctx)
}

// The existing store can briefly retain its sled file lock after being
// dropped. Only retry that specific open-time error in these integration
// fixtures; never retry a mutation that reached the WAL or any other error.
fn retry_store_open<T>(
    mut operation: impl FnMut() -> Result<T, GriteError>,
) -> Result<T, GriteError> {
    for _ in 0..20 {
        match operation() {
            Err(GriteError::Sled(ref error))
                if error.to_string().contains("could not acquire lock on") =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            result => return result,
        }
    }
    operation()
}

fn create(ctx: &GriteContext, title: &str, label: &str) -> String {
    retry_store_open(|| {
        issue_create(
            ctx,
            &IssueCreateOptions {
                title: title.to_string(),
                body: format!("Body of {title}"),
                labels: vec![label.to_string()],
            },
        )
    })
    .unwrap()
    .issue_id
}

fn add(
    ctx: &GriteContext,
    source: &str,
    target: &str,
    kind: &str,
) -> Result<libgrite_cli::DepAddResult, GriteError> {
    retry_store_open(|| {
        dep_add(
            ctx,
            &DepAddOptions {
                issue_id: source.to_string(),
                target_id: target.to_string(),
                dep_type: kind.to_string(),
                acquire_lock: false,
            },
        )
    })
}

fn list(ctx: &GriteContext, id: &str, reverse: bool) -> Vec<String> {
    retry_store_open(|| {
        dep_list(
            ctx,
            &DepListOptions {
                issue_id: id.to_string(),
                reverse,
            },
        )
    })
    .unwrap()
    .deps
    .iter()
    .map(|issue| id_to_hex(&issue.issue_id))
    .collect()
}

#[test]
fn public_dependency_mutations_and_both_list_directions() {
    let (_tmp, ctx) = setup();
    let a = create(&ctx, "A", "plan");
    let b = create(&ctx, "B", "plan");
    let before = ctx.open_wal().unwrap().read_all().unwrap().len();
    let added = add(&ctx, &a[..12], &b, "depends_on").unwrap();
    assert_eq!(added.issue_id, a);
    assert_eq!(added.target_id, b);
    assert_eq!(list(&ctx, &a, false), vec![b.clone()]);
    assert_eq!(list(&ctx, &b, true), vec![a.clone()]);
    assert!(list(&ctx, &a, true).is_empty());
    let event = ctx.open_wal().unwrap().read_all().unwrap();
    assert_eq!(event.len(), before + 1);
    assert!(event
        .iter()
        .any(|e| id_to_hex(&e.event_id) == added.event_id));

    let removed = retry_store_open(|| {
        dep_remove(
            &ctx,
            &DepRemoveOptions {
                issue_id: a.clone(),
                target_id: b.clone(),
                dep_type: "depends_on".to_string(),
                acquire_lock: false,
            },
        )
    })
    .unwrap();
    assert_eq!(removed.issue_id, a);
    assert_eq!(removed.target_id, b);
    assert!(list(&ctx, &a, false).is_empty());
    assert!(list(&ctx, &b, true).is_empty());
    let event = ctx.open_wal().unwrap().read_all().unwrap();
    assert_eq!(event.len(), before + 2);
    assert!(event
        .iter()
        .any(|e| id_to_hex(&e.event_id) == removed.event_id));
}

#[test]
fn dependency_errors_do_not_append_events() {
    let (_tmp, ctx) = setup();
    let a = create(&ctx, "A", "plan");
    let b = create(&ctx, "B", "plan");
    add(&ctx, &a, &b, "depends_on").unwrap();
    let before = ctx.open_wal().unwrap().read_all().unwrap().len();
    let cycle = add(&ctx, &b, &a, "depends_on");
    assert!(
        matches!(cycle, Err(GriteError::InvalidArgs(_))),
        "{cycle:?}"
    );
    assert!(matches!(
        add(&ctx, &a, &b, "invalid"),
        Err(GriteError::InvalidArgs(_))
    ));
    assert!(matches!(
        add(&ctx, &a, &"0".repeat(32), "depends_on"),
        Err(GriteError::NotFound(_))
    ));
    assert_eq!(ctx.open_wal().unwrap().read_all().unwrap().len(), before);
}

#[test]
fn topological_order_returns_full_filtered_projections() {
    let (_tmp, ctx) = setup();
    let a = create(&ctx, "A", "plan");
    let b = create(&ctx, "B", "plan");
    let c = create(&ctx, "C", "plan");
    create(&ctx, "Unrelated", "other");
    add(&ctx, &a, &b, "depends_on").unwrap();
    add(&ctx, &b, &c, "depends_on").unwrap();
    let output = retry_store_open(|| {
        dep_topo(
            &ctx,
            &DepTopoOptions {
                state: Some("open".to_string()),
                label: Some("plan".to_string()),
            },
        )
    })
    .unwrap();
    let titles: Vec<_> = output.issues.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(titles, vec!["C", "B", "A"]);
    assert_eq!(output.issues[0].body, "Body of C");
    assert_eq!(id_to_hex(&output.issues[2].issue_id), a);
}

#[test]
fn requested_lock_is_released_and_conflicting_lock_blocks_mutation() {
    let (_tmp, ctx) = setup();
    let a = create(&ctx, "A", "plan");
    let b = create(&ctx, "B", "plan");
    let resource = format!("issue:{a}");
    let manager = ctx.open_lock_manager().unwrap();
    let other = id_to_hex(&generate_actor_id());
    manager.acquire(&resource, &other, Some(60_000)).unwrap();
    let before = ctx.open_wal().unwrap().read_all().unwrap().len();
    let opts = DepAddOptions {
        issue_id: a[..12].to_string(),
        target_id: b.clone(),
        dep_type: "depends_on".to_string(),
        acquire_lock: true,
    };
    assert!(matches!(
        retry_store_open(|| dep_add(&ctx, &opts)),
        Err(GriteError::Conflict(_))
    ));
    assert_eq!(ctx.open_wal().unwrap().read_all().unwrap().len(), before);
    manager.release(&resource, &other).unwrap();
    retry_store_open(|| dep_add(&ctx, &opts)).unwrap();
    assert!(!manager
        .read_lock(&resource)
        .unwrap()
        .is_some_and(|l| !l.is_expired()));
    assert_eq!(list(&ctx, &a, false), vec![b.clone()]);
}

#[test]
fn executor_and_library_observe_the_same_dependency_state() {
    use libgrite_cli::exec::{execute, ExecEnv};
    use libgrite_ipc::IpcCommand;

    let (_tmp, ctx) = setup();
    let a = create(&ctx, "A", "plan");
    let b = create(&ctx, "B", "plan");
    add(&ctx, &a, &b, "depends_on").unwrap();
    {
        let store = retry_store_open(|| ctx.open_store()).unwrap();
        let env = ExecEnv {
            store: &store,
            git_dir: &ctx.git_dir,
            actor_id: &ctx.actor_id,
        };
        let out = execute(
            &env,
            &IpcCommand::IssueDepList {
                issue_id: a.clone(),
                reverse: false,
            },
        )
        .unwrap()
        .data;
        assert_eq!(out["direction"], "dependencies");
        assert_eq!(out["deps"][0]["issue_id"], b);
        assert_eq!(out["deps"][0]["dep_type"], "depends_on");
        assert_eq!(out["deps"][0]["title"], "B");
        execute(
            &env,
            &IpcCommand::IssueDepRemove {
                issue_id: a.clone(),
                target_id: b.clone(),
                dep_type: "depends_on".to_string(),
            },
        )
        .unwrap();
    }
    assert!(list(&ctx, &a, false).is_empty());
    assert!(list(&ctx, &b, true).is_empty());
}
