//! The records of one kept request, as the auditor and operator levels of its receipt and the
//! comparison of two requests read them (RCP-5.2a, RCP-6.4a, RCP-6.5a, RCP-6.7a).
//!
//! The clear part of the start record and of the end record are read like any record. The sealed
//! part of the start record stays encrypted in a [`KeptRequest`] until
//! [`RequestHistory::unseal`] decrypts it: only the regeneration of a receipt's detail and the
//! comparison of two requests call it, and neither returns what it gives (AUD-5.3).

use std::fmt;

use serde_json::{Map, Value};

use super::{AuditReadError, SealedContent};
use crate::{AuditLink, PortFuture};

/// The member of a record that holds its sealed part (AUD-5.2b).
const SEALED: &str = "sealed";

/// The `request` start record a receipt names and the end record that follows it.
#[derive(Clone, PartialEq)]
pub struct KeptRequest {
    start: Map<String, Value>,
    end: Option<Map<String, Value>>,
    sealed: Option<Value>,
    record: String,
}

impl KeptRequest {
    /// The request whose start record is `start`, as stored, and whose end record is `end`, if
    /// the request has one. The sealed part of `start` is held apart, still encrypted, and the
    /// record it belongs to is `<chain_id>:<seq>` of `link` (AUD-5.2b).
    #[must_use]
    pub fn new(
        mut start: Map<String, Value>,
        end: Option<Map<String, Value>>,
        link: &AuditLink,
    ) -> Self {
        let sealed = start.remove(SEALED);
        let mut end = end;
        if let Some(end) = &mut end {
            end.remove(SEALED);
        }
        Self {
            start,
            end,
            sealed,
            record: format!("{}:{}", link.chain_id, link.seq),
        }
    }

    /// The clear part of the start record, without `sealed`.
    #[must_use]
    pub const fn start(&self) -> &Map<String, Value> {
        &self.start
    }

    /// The clear part of the end record, if the request has one.
    #[must_use]
    pub const fn end(&self) -> Option<&Map<String, Value>> {
        self.end.as_ref()
    }

    /// The encrypted `sealed` member of the start record, for the audit component only; `None`
    /// when the record has none.
    #[must_use]
    pub const fn sealed(&self) -> Option<&Value> {
        self.sealed.as_ref()
    }

    /// `<chain_id>:<seq>` of the start record: the associated data of its sealed part.
    #[must_use]
    pub fn record(&self) -> &str {
        &self.record
    }

    /// `identity.issuer_id` and `identity.subject` of the start record.
    #[must_use]
    pub fn owner(&self) -> Option<(&str, &str)> {
        let identity = self.start.get("identity")?;
        Some((
            identity.get("issuer_id")?.as_str()?,
            identity.get("subject")?.as_str()?,
        ))
    }
}

/// Names the record only: the clear parts hold names and identifiers, not values, but the whole
/// is never written to a log.
impl fmt::Debug for KeptRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("KeptRequest")
            .field("record", &self.record)
            .finish_non_exhaustive()
    }
}

/// The records of the kept requests, and the decryption of their sealed part.
pub trait RequestHistory: Send + Sync {
    /// The `request` start record of `request_id` at the position `link` names, with that
    /// `hash`, and the first `request` end record of `request_id` after it in the same chain;
    /// `None` when that start record is not kept (AUD-9).
    ///
    /// # Errors
    ///
    /// [`AuditReadError::Unavailable`] when the durable place cannot be read.
    fn kept_request<'a>(
        &'a self,
        request_id: &'a str,
        link: &'a AuditLink,
    ) -> PortFuture<'a, Result<Option<KeptRequest>, AuditReadError>>;

    /// The clear content of the sealed part of `request`, decrypted with the key of its period
    /// (AUD-5.2a, AUD-5.3).
    ///
    /// # Errors
    ///
    /// [`AuditReadError::Unavailable`] when the key of its period cannot be read or unwrapped,
    /// like an unavailable store (AUD-5.2a); [`AuditReadError::Internal`] when the record has no
    /// sealed part or it does not decrypt.
    fn unseal<'a>(
        &'a self,
        request: &'a KeptRequest,
    ) -> PortFuture<'a, Result<SealedContent, AuditReadError>>;
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use serde_json::json;

    use super::*;

    #[test]
    fn aud_5_3_the_sealed_part_is_held_apart_from_the_clear_part() {
        let link = AuditLink {
            chain_id: "chain".to_owned(),
            seq: NonZeroU64::MIN,
            hash: "sha256:00".to_owned(),
        };
        let start = json!({
            "identity": {"issuer_id": "company", "subject": "u-1"},
            "sealed": {"period": "2026-12-20", "nonce": "n", "ciphertext": "c"},
        })
        .as_object()
        .unwrap()
        .clone();
        let kept = KeptRequest::new(start, None, &link);
        assert!(kept.start().get("sealed").is_none());
        assert_eq!(kept.sealed().unwrap()["period"], "2026-12-20");
        assert_eq!(kept.record(), "chain:1");
        assert_eq!(kept.owner(), Some(("company", "u-1")));
        assert!(!format!("{kept:?}").contains("company"));
    }
}
