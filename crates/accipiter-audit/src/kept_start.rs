//! Whether the durable place keeps the start record a receipt's `audit_link` names (RCP-6.2a):
//! a `request` start record of the same request, at the same chain and sequence number, with the
//! same hash. Only the clear fields are read, never the sealed part (AUD-5.3).

use accipiter_contracts::RequestId;
use accipiter_ports::{AuditLink, ObjectStore, StoreError};
use serde_json::{Map, Value};

use crate::{chain, fields, group};

/// Whether `store` keeps the `request` start record of `request_id` at `link`. A `chain_id` that
/// is not a chain identifier names no record.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed or read.
pub(crate) async fn is_kept_start<S: ObjectStore + ?Sized>(
    store: &S,
    request_id: &str,
    link: &AuditLink,
) -> Result<bool, StoreError> {
    let Ok(chain_id) = RequestId::parse(&link.chain_id) else {
        return Ok(false);
    };
    let prefix = chain::chain_prefix(&chain_id).map_err(|_| StoreError::Unavailable)?;
    let seq = link.seq.get();
    let group = store
        .list(Some(&prefix))
        .await?
        .into_iter()
        .filter_map(|entry| {
            let first = chain::seq_of_key(&entry.key, &chain_id)?;
            (first.get() <= seq).then_some((first, entry.key))
        })
        .max_by_key(|(first, _)| *first);
    let Some((_, key)) = group else {
        return Ok(false);
    };
    let Some(stored) = store.read(&key).await? else {
        return Ok(false);
    };
    let records = group::records_of(&stored.bytes).unwrap_or_default();
    Ok(records.iter().any(|record| names(record, request_id, link)))
}

/// Whether `record` is the `request` start record of `request_id` at `link`.
pub(crate) fn names(record: &Map<String, Value>, request_id: &str, link: &AuditLink) -> bool {
    let text = |name: &str| record.get(name).and_then(Value::as_str);
    text("kind") == Some("request")
        && text("phase") == Some("start")
        && text("request_id") == Some(request_id)
        && fields::chain_id(record) == Some(link.chain_id.as_str())
        && fields::seq(record) == Some(link.seq.get())
        && fields::hash(record) == Some(link.hash.as_str())
}
