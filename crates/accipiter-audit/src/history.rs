//! The records of one kept request (RCP-5.2a, RCP-6.4a, RCP-6.5a, RCP-6.7a): the `request` start
//! record a receipt's `audit_link` names and the first end record of the same request after it
//! in the same chain; and the decryption of the sealed part of that start record with the key of
//! its period (AUD-5.2a, AUD-5.2b). Only the regeneration of a receipt's detail and the
//! comparison of two requests decrypt it (AUD-5.3).

use std::num::NonZeroU64;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    AuditLink, AuditReadError, KeptRequest, ObjectKey, ObjectStore, SealedContent, StoreError,
};
use serde_json::{Map, Value};

use crate::sealing::{self, Sealing};
use crate::{chain, group, kept_start, period_keys};

/// The start record of `request_id` that `link` names, as `store` keeps it, and the end record
/// after it; `None` when that start record is not kept.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed or read.
pub(crate) async fn kept_request<S: ObjectStore + ?Sized>(
    store: &S,
    request_id: &str,
    link: &AuditLink,
) -> Result<Option<KeptRequest>, StoreError> {
    let Ok(chain_id) = RequestId::parse(&link.chain_id) else {
        return Ok(None);
    };
    let groups = groups_from(store, &chain_id, link.seq).await?;
    let mut start: Option<Map<String, Value>> = None;
    for key in groups {
        let Some(stored) = store.read(&key).await? else {
            continue;
        };
        for record in group::records_of(&stored.bytes).unwrap_or_default() {
            match start.take() {
                None if kept_start::names(&record, request_id, link) => start = Some(record),
                None => {}
                Some(found) if is_end_of(&record, request_id) => {
                    return Ok(Some(KeptRequest::new(found, Some(record), link)));
                }
                Some(found) => start = Some(found),
            }
        }
        if start.is_none() {
            return Ok(None);
        }
    }
    Ok(start.map(|start| KeptRequest::new(start, None, link)))
}

/// The keys of the groups of the chain `chain_id`, in order, from the one that holds `seq`.
async fn groups_from<S: ObjectStore + ?Sized>(
    store: &S,
    chain_id: &RequestId,
    seq: NonZeroU64,
) -> Result<Vec<ObjectKey>, StoreError> {
    let prefix = chain::chain_prefix(chain_id).map_err(|_| StoreError::Unavailable)?;
    let mut groups: Vec<(NonZeroU64, ObjectKey)> = store
        .list(Some(&prefix))
        .await?
        .into_iter()
        .filter_map(|entry| Some((chain::seq_of_key(&entry.key, chain_id)?, entry.key)))
        .collect();
    groups.sort_by_key(|(first, _)| *first);
    let from = groups
        .iter()
        .rposition(|(first, _)| *first <= seq)
        .unwrap_or(groups.len());
    Ok(groups
        .split_off(from)
        .into_iter()
        .map(|(_, key)| key)
        .collect())
}

/// Whether `record` is an end record of kind `request` of `request_id`.
fn is_end_of(record: &Map<String, Value>, request_id: &str) -> bool {
    let text = |name: &str| record.get(name).and_then(Value::as_str);
    text("kind") == Some("request")
        && text("phase") == Some("end")
        && text("request_id") == Some(request_id)
}

/// The clear content of the sealed part of `request`, decrypted with the key of its period,
/// read from `store` and unwrapped with the master key of `sealing` (AUD-5.2a, AUD-5.2b).
///
/// # Errors
///
/// [`AuditReadError::Unavailable`] when the key of the period cannot be read or unwrapped;
/// [`AuditReadError::Internal`] when the record has no sealed part or it does not decrypt.
pub(crate) async fn unseal<S: ObjectStore + ?Sized>(
    store: &S,
    sealing: &Sealing,
    request: &KeptRequest,
) -> Result<SealedContent, AuditReadError> {
    let sealed = request.sealed().ok_or(AuditReadError::Internal)?;
    let period = sealed
        .get("period")
        .and_then(Value::as_str)
        .ok_or(AuditReadError::Internal)?;
    let object = period_keys::key_object(period).ok_or(AuditReadError::Internal)?;
    let stored = store
        .read(&object)
        .await
        .map_err(|_| AuditReadError::Unavailable)?
        .ok_or(AuditReadError::Unavailable)?;
    let key = sealing::unwrap(&sealing.master, period, &stored.bytes)
        .ok_or(AuditReadError::Unavailable)?;
    let document = sealing::open(&key, sealed, request.record()).ok_or(AuditReadError::Internal)?;
    SealedContent::from_document(&document).ok_or(AuditReadError::Internal)
}
