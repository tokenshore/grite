use crate::cli::{Cli, DbCommand};
use crate::context::GriteContext;
use crate::output::output_success;
use libgrite_core::{
    config::list_actors,
    integrity::{check_store_integrity, verify_store_signatures, CorruptionKind},
    types::ids::id_to_hex,
    GriteError, TrustedKeys,
};
use serde::Serialize;
use std::path::Path;

pub fn run(cli: &Cli, cmd: DbCommand) -> Result<(), GriteError> {
    match cmd {
        // Stats is routable and executed by libgrite_cli::exec (see router.rs)
        DbCommand::Stats => unreachable!("db stats is a routable command"),
        DbCommand::Check { verify_parents } => run_check(cli, verify_parents),
        DbCommand::Verify {
            verbose,
            trusted_keys,
        } => run_verify(cli, verbose, trusted_keys.as_deref()),
    }
}

#[derive(Serialize)]
struct DbCheckOutput {
    events_checked: usize,
    events_valid: usize,
    corrupt_count: usize,
    errors: Vec<CorruptEventJson>,
}

#[derive(Serialize)]
struct CorruptEventJson {
    event_id: String,
    issue_id: String,
    error: String,
}

fn run_check(cli: &Cli, verify_parents: bool) -> Result<(), GriteError> {
    let ctx = GriteContext::resolve(cli)?;
    let store = ctx.open_store()?;

    let report = check_store_integrity(&store, verify_parents)?;

    let errors: Vec<CorruptEventJson> = report
        .corrupt_events
        .iter()
        .map(|e| {
            let error = match &e.kind {
                CorruptionKind::HashMismatch { expected, computed } => {
                    format!(
                        "hash mismatch: expected {}, computed {}",
                        id_to_hex(expected),
                        id_to_hex(computed)
                    )
                }
                CorruptionKind::MissingParent { parent_id } => {
                    format!("missing parent: {}", id_to_hex(parent_id))
                }
            };
            CorruptEventJson {
                event_id: id_to_hex(&e.event_id),
                issue_id: e.issue_id.clone(),
                error,
            }
        })
        .collect();

    output_success(
        cli,
        DbCheckOutput {
            events_checked: report.events_checked,
            events_valid: report.events_valid,
            corrupt_count: report.corrupt_events.len(),
            errors,
        },
    );

    if !report.is_healthy() {
        return Err(GriteError::Internal(format!(
            "{} corrupt events found",
            report.corruption_count()
        )));
    }

    Ok(())
}

#[derive(Serialize)]
struct DbVerifyOutput {
    /// Where the public keys came from: "local_actors" or "trusted_keys"
    key_source: &'static str,
    /// The trusted keys file, when `--trusted-keys` was given
    #[serde(skip_serializing_if = "Option::is_none")]
    trusted_keys_file: Option<String>,
    /// Number of public keys verification used
    keys_available: usize,
    events_checked: usize,
    signatures_checked: usize,
    signatures_valid: usize,
    error_count: usize,
    errors: Vec<SignatureErrorJson>,
}

#[derive(Serialize)]
struct SignatureErrorJson {
    event_id: String,
    actor_id: String,
    error: String,
}

fn run_verify(cli: &Cli, verbose: bool, trusted_keys: Option<&Path>) -> Result<(), GriteError> {
    let ctx = GriteContext::resolve(cli)?;
    let store = ctx.open_store()?;

    // With --trusted-keys, only the pinned keys count. Otherwise use the
    // public keys of the actors configured in this clone.
    let (keys, key_source) = match trusted_keys {
        Some(path) => (TrustedKeys::load(path)?, "trusted_keys"),
        None => {
            let mut keys = TrustedKeys::new();
            for actor in list_actors(&ctx.git_dir)? {
                // A malformed local config is reported as a missing key
                // by the verification below, not a hard error here.
                let _ = keys.add_actor(&actor);
            }
            (keys, "local_actors")
        }
    };

    let get_public_key = |actor_id: &str| keys.public_key(actor_id).map(str::to_string);

    let report = verify_store_signatures(&store, get_public_key)?;

    let limit = if verbose { usize::MAX } else { 10 };
    let errors: Vec<SignatureErrorJson> = report
        .signature_errors
        .iter()
        .take(limit)
        .map(|e| SignatureErrorJson {
            event_id: id_to_hex(&e.event_id),
            actor_id: e.actor_id.clone(),
            error: e.error.clone(),
        })
        .collect();

    output_success(
        cli,
        DbVerifyOutput {
            key_source,
            trusted_keys_file: trusted_keys.map(|p| p.display().to_string()),
            keys_available: keys.len(),
            events_checked: report.events_checked,
            signatures_checked: report.signatures_checked,
            signatures_valid: report.signatures_valid,
            error_count: report.signature_errors.len(),
            errors,
        },
    );

    let error_count = report.signature_error_count();
    if error_count > 0 {
        if trusted_keys.is_some() {
            // Pinned verification is a gate: fail so CI and scripts notice.
            return Err(GriteError::Internal(format!(
                "{} of {} events failed verification against the trusted keys",
                error_count, report.events_checked
            )));
        }
        eprintln!("Warning: {} signature errors found", error_count);
    }

    Ok(())
}
