//! Where identity rejections and identity events go (IDN-11.8, IDN-11.9).

use accipiter_contracts::RequestId;

use super::IssuerId;

/// One identity rejection or identity event, with its exact code.
///
/// It holds the code, the issuer when it was determined, and the request: never the token or a
/// claim value (IDN-1.7, IDN-11.9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityRecord {
    /// The exact code of the registry, for example `ACC_IDN_SIGNATURE_INVALID`.
    pub code: &'static str,
    /// The internal identifier of the issuer, if it was determined.
    pub issuer_id: Option<IssuerId>,
    /// The request the record belongs to.
    pub request_id: RequestId,
}

/// Receives every identity rejection and every identity event.
///
/// Before the audit log exists (0.2.0), its implementation writes one line to standard error
/// (IDN-11.9); from 0.3.0 the audit log receives them (IDN-11.8).
pub trait EventSink: Send + Sync {
    /// Records `record`. Recording cannot fail the request.
    fn record(&self, record: &IdentityRecord);
}
