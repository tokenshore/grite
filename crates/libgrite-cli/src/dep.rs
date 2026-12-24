use libgrite_core::{hex_to_id, GriteError, GriteStore, IssueProjection};
use libgrite_ipc::IpcCommand;
use serde::Deserialize;

use crate::context::GriteContext;
use crate::exec::{execute, execute_dependency_change, ExecEnv};
use crate::types::*;

// The existing CLI JSON uses "target"; the library's public result types
// use "target_id". Keep both interfaces unchanged.
#[derive(Deserialize)]
struct MutationData {
    issue_id: String,
    target: String,
    event_id: String,
}

fn mutate(
    ctx: &GriteContext,
    issue_id: &str,
    target_id: &str,
    dep_type: &str,
    add: bool,
    acquire_lock: bool,
) -> Result<MutationData, GriteError> {
    let store = ctx.open_store()?;
    let env = ExecEnv {
        store: &store,
        git_dir: &ctx.git_dir,
        actor_id: &ctx.actor_id,
    };
    let out = execute_dependency_change(&env, issue_id, target_id, dep_type, add, acquire_lock)?;
    for warning in &out.warnings {
        eprintln!("{}", warning);
    }
    Ok(serde_json::from_value(out.data)?)
}

/// Add a dependency using the same validation and persistence logic as the CLI.
pub fn dep_add(ctx: &GriteContext, opts: &DepAddOptions) -> Result<DepAddResult, GriteError> {
    let data = mutate(
        ctx,
        &opts.issue_id,
        &opts.target_id,
        &opts.dep_type,
        true,
        opts.acquire_lock,
    )?;
    Ok(DepAddResult {
        issue_id: data.issue_id,
        target_id: data.target,
        event_id: data.event_id,
    })
}

/// Remove a dependency using the shared executor.
pub fn dep_remove(
    ctx: &GriteContext,
    opts: &DepRemoveOptions,
) -> Result<DepRemoveResult, GriteError> {
    let data = mutate(
        ctx,
        &opts.issue_id,
        &opts.target_id,
        &opts.dep_type,
        false,
        opts.acquire_lock,
    )?;
    Ok(DepRemoveResult {
        issue_id: data.issue_id,
        target_id: data.target,
        event_id: data.event_id,
    })
}

#[derive(Deserialize)]
struct IssueRef {
    issue_id: String,
}

#[derive(Deserialize)]
struct ListData {
    deps: Vec<IssueRef>,
}

#[derive(Deserialize)]
struct TopoData {
    issues: Vec<IssueRef>,
}

// The public library API promises full projections, not the CLI's compact
// summaries. Resolve them while the same store is locked. An unresolved
// endpoint cannot be represented by a full projection.
fn projections(
    store: &GriteStore,
    items: Vec<IssueRef>,
) -> Result<Vec<IssueProjection>, GriteError> {
    items
        .into_iter()
        .map(|item| {
            let id = hex_to_id::<16>(&item.issue_id)?;
            store
                .get_issue(&id)?
                .ok_or_else(|| GriteError::NotFound(format!("Issue {} not found", item.issue_id)))
        })
        .collect()
}

/// List outgoing dependencies or incoming dependents as full projections.
pub fn dep_list(ctx: &GriteContext, opts: &DepListOptions) -> Result<DepListResult, GriteError> {
    let store = ctx.open_store()?;
    let env = ExecEnv {
        store: &store,
        git_dir: &ctx.git_dir,
        actor_id: &ctx.actor_id,
    };
    let out = execute(
        &env,
        &IpcCommand::IssueDepList {
            issue_id: opts.issue_id.clone(),
            reverse: opts.reverse,
        },
    )?;
    let data: ListData = serde_json::from_value(out.data)?;
    Ok(DepListResult {
        deps: projections(&store, data.deps)?,
    })
}

/// Return filtered issues in the CLI's topological order as full projections.
pub fn dep_topo(ctx: &GriteContext, opts: &DepTopoOptions) -> Result<DepTopoResult, GriteError> {
    let store = ctx.open_store()?;
    let env = ExecEnv {
        store: &store,
        git_dir: &ctx.git_dir,
        actor_id: &ctx.actor_id,
    };
    let out = execute(
        &env,
        &IpcCommand::IssueDepTopo {
            state: opts.state.clone(),
            label: opts.label.clone(),
        },
    )?;
    let data: TopoData = serde_json::from_value(out.data)?;
    Ok(DepTopoResult {
        issues: projections(&store, data.issues)?,
    })
}
