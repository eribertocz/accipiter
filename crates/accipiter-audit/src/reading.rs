//! Reading a chain back from the durable place, group by group, with its links checked
//! (AUD-6.2, AUD-6.5). The sealed part of a record is never returned (AUD-5.3).

use serde_json::{Map, Value};

use accipiter_contracts::RequestId;
use accipiter_ports::ObjectStore;

use crate::chain::{self, Position};
use crate::group;

/// Why a chain could not be read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainReadFailure {
    /// The store could not be reached, or a listed object was gone.
    Unavailable,
    /// The object at `key` is not the group that follows the records before it: a gap, a record
    /// out of place, or a hash that is not its own.
    Broken {
        /// The key of the object.
        key: String,
    },
}

/// Every record of the chain `chain_id` in `store`, in order of sequence numbers. Each object is
/// a group, or a single record of 0.3.0 or 0.4.0 read as a group of one (AUD-6.5); each must
/// sit at the key of its first record and continue the chain without a gap (AUD-6.2). The hashes
/// are checked on the records as stored, which cover the ciphertext of their sealed part
/// (AUD-5.4); the records are returned without their member `sealed`, which only the repeat
/// function decrypts (AUD-5.3).
///
/// # Errors
///
/// [`ChainReadFailure::Unavailable`] when the store fails; [`ChainReadFailure::Broken`] at the
/// first object that does not continue the chain.
pub async fn read_chain<S: ObjectStore + ?Sized>(
    store: &S,
    chain_id: &RequestId,
) -> Result<Vec<Map<String, Value>>, ChainReadFailure> {
    let prefix = chain::chain_prefix(chain_id).map_err(|_| ChainReadFailure::Unavailable)?;
    let listed = store
        .list(Some(&prefix))
        .await
        .map_err(|_| ChainReadFailure::Unavailable)?;
    let mut position = Position::first();
    let mut records = Vec::new();
    for entry in listed {
        let broken = || ChainReadFailure::Broken {
            key: entry.key.as_str().to_owned(),
        };
        if chain::record_key(chain_id, position.seq).ok().as_ref() != Some(&entry.key) {
            return Err(broken());
        }
        let stored = store
            .read(&entry.key)
            .await
            .map_err(|_| ChainReadFailure::Unavailable)?
            .ok_or(ChainReadFailure::Unavailable)?;
        let group = group::records_of(&stored.bytes).ok_or_else(broken)?;
        position = group::follow_all(&group, chain_id, &position).ok_or_else(broken)?;
        records.extend(group.into_iter().map(|mut record| {
            record.remove("sealed");
            record
        }));
    }
    Ok(records)
}
