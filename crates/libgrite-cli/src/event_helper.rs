//! Helper for inserting events into both sled store and Git WAL

use libgrite_core::{types::event::Event, types::ids::ActorId, GriteError, GriteStore};
use libgrite_git::{GitError, WalManager};

/// Result of inserting an event
pub struct InsertResult {
    /// The WAL commit OID (hex string) the event was written in
    pub wal_head: Option<String>,
}

/// Insert an event into both the Git WAL and the sled store
///
/// This is the canonical way to persist an event. It:
/// 1. Appends the event to the Git WAL (the source of truth, used for sync)
/// 2. Inserts the event into the sled store (the local, rebuildable view)
///
/// If the WAL append fails, nothing is written and the error is returned, so
/// an event never exists locally without reaching git. If the WAL append
/// succeeds but the store update fails, the error tells the caller to run
/// `grite rebuild`, which replays the WAL into the store.
pub fn insert_and_append(
    store: &GriteStore,
    wal: &WalManager,
    actor: &ActorId,
    event: &Event,
) -> Result<InsertResult, GriteError> {
    let oid = wal
        .append(actor, std::slice::from_ref(event))
        .map_err(|e| {
            GriteError::Internal(format!("Failed to append event to the git WAL: {}", e))
        })?;

    store
        .insert_event(event)
        .and_then(|_| store.flush())
        .map_err(|e| {
            GriteError::Internal(format!(
                "Event was written to the git WAL but the local store update failed ({}); run `grite rebuild`",
                e
            ))
        })?;

    Ok(InsertResult {
        wal_head: Some(oid.to_string()),
    })
}

/// Try to append to WAL without inserting to store
/// Useful for batch operations or when store is already updated
#[allow(dead_code)]
pub fn append_to_wal(
    wal: &WalManager,
    actor: &ActorId,
    events: &[Event],
) -> Result<Option<String>, GitError> {
    if events.is_empty() {
        return Ok(None);
    }
    let oid = wal.append(actor, events)?;
    Ok(Some(oid.to_string()))
}
