//! The last record of every chain of the durable place, which a seal covers (AUD-6.1,
//! AUD-7.1). Each chain is a replica, this one or another; only the last group of a chain is
//! read, and again only when a newer one appears.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use accipiter_ports::{AuditError, ObjectKey, ObjectStore};

use super::document::ChainHead;
use crate::chain;
use crate::group;

/// The last group read of each chain and its last record, by `chain_id`.
#[derive(Debug, Default)]
pub(crate) struct Heads {
    known: BTreeMap<String, (ObjectKey, ChainHead)>,
}

impl Heads {
    /// Reads the last group of every chain of `store` that changed since the last refresh. A
    /// group that does not read as records of its chain is left to verification (AUD-8.3): the
    /// chain keeps the head read before it.
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when the store cannot be listed or read.
    pub(crate) async fn refresh<S: ObjectStore>(&mut self, store: &S) -> Result<(), AuditError> {
        let listed = store
            .list(Some(&chain::chains_prefix()?))
            .await
            .map_err(|_| AuditError::Unavailable)?;
        let mut last: BTreeMap<String, ObjectKey> = BTreeMap::new();
        for entry in listed {
            if let Some(chain_id) = chain::chain_of(&entry.key) {
                last.insert(chain_id.to_owned(), entry.key);
            }
        }
        for (chain_id, key) in last {
            if self
                .known
                .get(&chain_id)
                .is_some_and(|(read, _)| *read == key)
            {
                continue;
            }
            let stored = store
                .read(&key)
                .await
                .map_err(|_| AuditError::Unavailable)?;
            let head = stored
                .and_then(|stored| group::records_of(&stored.bytes))
                .and_then(|records| last_record(&records, &chain_id));
            if let Some(head) = head {
                self.known.insert(chain_id, (key, head));
            }
        }
        Ok(())
    }

    /// The last record of every chain read, in ascending order of `chain_id`.
    pub(crate) fn heads(&self) -> impl Iterator<Item = &ChainHead> {
        self.known.values().map(|(_, head)| head)
    }
}

/// The head of the chain `chain_id` from the last of `records`, when it is a record of that
/// chain with a sequence number and a hash.
fn last_record(records: &[Map<String, Value>], chain_id: &str) -> Option<ChainHead> {
    let record = records.last()?;
    let belongs = record.get("chain_id").and_then(Value::as_str) == Some(chain_id);
    belongs.then_some(())?;
    Some(ChainHead {
        chain_id: chain_id.to_owned(),
        seq: record.get("seq")?.as_u64()?,
        hash: record.get("hash")?.as_str()?.to_owned(),
    })
}
