//! The last record of a chain the receiver accepted, kept in the durable place at
//! `audit-forward/<chain_id>.json` (AUD-8.8).
//!
//! The object holds `{"chain_id": ..., "seq": ...}` in its canonical form. It is created "only if
//! absent" and replaced "only if unchanged" (OPS-2.3); it never moves back, so that two replicas
//! that forward the same chain keep the furthest sequence number between them.

use serde_json::{Value, json};

use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{ConditionalWrite, ObjectKey, ObjectStore, Version};

/// The first segment of every cursor key.
pub(crate) const PREFIX: &str = "audit-forward";

/// How many times a write that lost a race with another replica is tried again.
const WRITE_ATTEMPTS: usize = 3;

/// Why a cursor could not be read or written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CursorFailure;

/// Where forwarding stands in one chain.
#[derive(Debug, Clone)]
pub(crate) struct Cursor {
    /// The chain.
    pub(crate) chain_id: RequestId,
    /// The last sequence number the receiver accepted; 0 before the first.
    pub(crate) accepted: u64,
    /// The version of the stored cursor, `None` while none is stored.
    version: Option<Version>,
}

/// The key of the cursor of `chain_id`.
fn key(chain_id: &RequestId) -> Result<ObjectKey, CursorFailure> {
    ObjectKey::new(&format!("{PREFIX}/{chain_id}.json")).ok_or(CursorFailure)
}

/// The sequence number a stored cursor of `chain_id` holds.
fn stored_seq(bytes: &[u8], chain_id: &RequestId) -> Result<u64, CursorFailure> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| CursorFailure)?;
    if value.get("chain_id").and_then(Value::as_str) != Some(chain_id.to_string().as_str()) {
        return Err(CursorFailure);
    }
    value
        .get("seq")
        .and_then(Value::as_u64)
        .ok_or(CursorFailure)
}

/// Whether `bytes` have the form of the cursor of `chain_id`.
pub(crate) fn is_cursor(chain_id: &RequestId, bytes: &[u8]) -> bool {
    stored_seq(bytes, chain_id).is_ok()
}

impl Cursor {
    /// The cursor of `chain_id` as stored in `store`, or before its first record when none is.
    pub(crate) async fn load<S: ObjectStore + ?Sized>(
        store: &S,
        chain_id: RequestId,
    ) -> Result<Self, CursorFailure> {
        let stored = store
            .read(&key(&chain_id)?)
            .await
            .map_err(|_| CursorFailure)?;
        let (accepted, version) = match stored {
            Some(stored) => (stored_seq(&stored.bytes, &chain_id)?, Some(stored.version)),
            None => (0, None),
        };
        Ok(Self {
            chain_id,
            accepted,
            version,
        })
    }

    /// Stores `self.accepted`, unless the stored cursor is already at or past it.
    pub(crate) async fn store<S: ObjectStore + ?Sized>(
        &mut self,
        store: &S,
    ) -> Result<(), CursorFailure> {
        let key = key(&self.chain_id)?;
        let document = json!({ "chain_id": self.chain_id.to_string(), "seq": self.accepted });
        let bytes = canonical_json(&document)
            .map_err(|_| CursorFailure)?
            .into_bytes();
        for _ in 0..WRITE_ATTEMPTS {
            let written = match &self.version {
                Some(version) => store.update(&key, bytes.clone(), version).await,
                None => store.create(&key, bytes.clone()).await,
            };
            match written.map_err(|_| CursorFailure)? {
                ConditionalWrite::Written(version) => {
                    self.version = Some(version);
                    return Ok(());
                }
                ConditionalWrite::Rejected => {
                    let current = store
                        .read(&key)
                        .await
                        .map_err(|_| CursorFailure)?
                        .ok_or(CursorFailure)?;
                    self.version = Some(current.version);
                    if stored_seq(&current.bytes, &self.chain_id)? >= self.accepted {
                        return Ok(());
                    }
                }
            }
        }
        Err(CursorFailure)
    }
}
