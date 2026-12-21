//! Trusted actor public keys, shared across machines
//!
//! Actor configs (with their public keys) live in `.git/grite/actors`, which
//! is local to one clone and never synced. A trusted keys file pins the
//! public keys of the actors whose signatures a verifier accepts. It is a
//! plain TOML file meant to be committed to the repository (for example
//! `.grite/trusted-keys.toml`) or handed to a third party:
//!
//! ```toml
//! [[actor]]
//! actor_id = "00112233445566778899aabbccddeeff"
//! public_key = "<64 hex chars, Ed25519>"
//! label = "ci-bot"
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::GriteError;
use crate::types::actor::ActorConfig;

/// One pinned actor key
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedKey {
    /// Actor ID (32 hex chars)
    pub actor_id: String,
    /// Hex-encoded Ed25519 public key (64 hex chars)
    pub public_key: String,
    /// Optional human-friendly label
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A set of pinned actor keys, at most one key per actor
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedKeys {
    keys: BTreeMap<String, TrustedKey>,
}

#[derive(Serialize, Deserialize, Default)]
struct TrustedKeysFile {
    #[serde(default)]
    actor: Vec<TrustedKey>,
}

fn validate(key: &TrustedKey) -> Result<(), GriteError> {
    let is_hex = |s: &str, len: usize| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_hex(&key.actor_id, 32) {
        return Err(GriteError::InvalidArgs(format!(
            "trusted key: actor_id '{}' must be 32 hex characters",
            key.actor_id
        )));
    }
    if !is_hex(&key.public_key, 64) {
        return Err(GriteError::InvalidArgs(format!(
            "trusted key for actor {}: public_key must be 64 hex characters (Ed25519)",
            key.actor_id
        )));
    }
    Ok(())
}

impl TrustedKeys {
    /// An empty key set
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse a trusted keys file from TOML
    pub fn parse(text: &str) -> Result<Self, GriteError> {
        let file: TrustedKeysFile = toml::from_str(text)?;
        let mut keys = Self::new();
        for key in file.actor {
            keys.add(key)?;
        }
        Ok(keys)
    }

    /// Load a trusted keys file from disk
    pub fn load(path: &Path) -> Result<Self, GriteError> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            GriteError::InvalidArgs(format!(
                "cannot read trusted keys file {}: {}",
                path.display(),
                e
            ))
        })?;
        Self::parse(&text)
    }

    /// Add a key. Adding the same key again is a no-op (a missing label is
    /// filled in); a different key for an actor already listed is an error,
    /// so a pinned key is never silently replaced.
    pub fn add(&mut self, mut key: TrustedKey) -> Result<bool, GriteError> {
        key.actor_id = key.actor_id.to_ascii_lowercase();
        key.public_key = key.public_key.to_ascii_lowercase();
        validate(&key)?;
        match self.keys.get_mut(&key.actor_id) {
            Some(existing) if existing.public_key == key.public_key => {
                if existing.label.is_none() {
                    existing.label = key.label;
                }
                Ok(false)
            }
            Some(existing) => Err(GriteError::Conflict(format!(
                "actor {} is already pinned to a different public key ({}); \
                 remove that entry first if the key really changed",
                key.actor_id, existing.public_key
            ))),
            None => {
                self.keys.insert(key.actor_id.clone(), key);
                Ok(true)
            }
        }
    }

    /// Add the public key of an actor config, if it has one
    pub fn add_actor(&mut self, actor: &ActorConfig) -> Result<bool, GriteError> {
        match &actor.public_key {
            Some(pk) => self.add(TrustedKey {
                actor_id: actor.actor_id.clone(),
                public_key: pk.clone(),
                label: actor.label.clone(),
            }),
            None => Ok(false),
        }
    }

    /// The pinned public key (hex) of an actor
    pub fn public_key(&self, actor_id: &str) -> Option<&str> {
        self.keys
            .get(&actor_id.to_ascii_lowercase())
            .map(|k| k.public_key.as_str())
    }

    /// Number of pinned keys
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether no keys are pinned
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Pinned keys, ordered by actor ID
    pub fn iter(&self) -> impl Iterator<Item = &TrustedKey> {
        self.keys.values()
    }

    /// Serialize to TOML, ordered by actor ID
    pub fn to_toml(&self) -> Result<String, GriteError> {
        let file = TrustedKeysFile {
            actor: self.keys.values().cloned().collect(),
        };
        let body = toml::to_string_pretty(&file)?;
        Ok(format!(
            "# grite trusted actor keys. Verify with: grite db verify --trusted-keys <this file>\n\n{}",
            body
        ))
    }

    /// Write to disk as TOML
    pub fn save(&self, path: &Path) -> Result<(), GriteError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(path, self.to_toml()?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "00112233445566778899aabbccddeeff";
    const B: &str = "ffeeddccbbaa99887766554433221100";

    fn key(actor: &str, fill: char) -> TrustedKey {
        TrustedKey {
            actor_id: actor.to_string(),
            public_key: fill.to_string().repeat(64),
            label: None,
        }
    }

    #[test]
    fn round_trips_through_toml() {
        let mut keys = TrustedKeys::new();
        keys.add(key(A, 'a')).unwrap();
        let mut b = key(B, 'b');
        b.label = Some("ci".into());
        keys.add(b).unwrap();
        let parsed = TrustedKeys::parse(&keys.to_toml().unwrap()).unwrap();
        assert_eq!(parsed, keys);
        assert_eq!(parsed.public_key(B), Some("b".repeat(64).as_str()));
        assert_eq!(
            parsed.public_key(&A.to_uppercase()),
            Some("a".repeat(64).as_str())
        );
    }

    #[test]
    fn same_key_twice_is_a_no_op() {
        let mut keys = TrustedKeys::new();
        assert!(keys.add(key(A, 'a')).unwrap());
        assert!(!keys.add(key(A, 'a')).unwrap());
        assert_eq!(keys.len(), 1);
    }

    #[test]
    fn a_different_key_for_a_pinned_actor_is_refused() {
        let mut keys = TrustedKeys::new();
        keys.add(key(A, 'a')).unwrap();
        assert!(matches!(
            keys.add(key(A, 'b')),
            Err(GriteError::Conflict(_))
        ));
        assert_eq!(keys.public_key(A), Some("a".repeat(64).as_str()));
    }

    #[test]
    fn conflicting_entries_in_a_file_are_refused() {
        let text = format!(
            "[[actor]]\nactor_id = \"{A}\"\npublic_key = \"{}\"\n\n[[actor]]\nactor_id = \"{A}\"\npublic_key = \"{}\"\n",
            "a".repeat(64),
            "b".repeat(64)
        );
        assert!(TrustedKeys::parse(&text).is_err());
    }

    #[test]
    fn malformed_entries_are_refused() {
        assert!(TrustedKeys::new().add(key("abc", 'a')).is_err());
        let mut short = key(A, 'a');
        short.public_key.truncate(10);
        assert!(TrustedKeys::new().add(short).is_err());
        assert!(TrustedKeys::parse("actor = 3").is_err());
    }

    #[test]
    fn empty_file_has_no_keys() {
        assert!(TrustedKeys::parse("").unwrap().is_empty());
    }
}
