//! What verifying a receipt online answers (RCP-6.2, RCP-6.2a): the reason a receipt is not
//! valid, and for a valid one, its key and whether that key was in force for it.

use std::fmt;
use std::num::NonZeroU64;

use accipiter_contracts::codes::ErrorCode;

use crate::{AuditReadError, ManifestId, StoreError};

/// Why a receipt is not valid, in the order the checks run: the first that applies is the reason
/// (RCP-6.2a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvalidReceipt {
    /// `malformed_header`: the protected header is not that of RCP-4.1.
    MalformedHeader,
    /// `unknown_key`: the `kid` names no key of the published list (RCP-4.3).
    UnknownKey,
    /// `bad_signature`: the signature does not verify with that key.
    BadSignature,
    /// `malformed_payload`: the payload does not validate against `contracts/receipt.md`.
    MalformedPayload,
}

impl InvalidReceipt {
    /// The `reason` of the answer.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::MalformedHeader => "malformed_header",
            Self::UnknownKey => "unknown_key",
            Self::BadSignature => "bad_signature",
            Self::MalformedPayload => "malformed_payload",
        }
    }
}

/// Whether the key that signed a valid receipt was in force for it (RCP-6.2a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyStanding {
    /// Not revoked, and the receipt was delivered from its `accipiter_signs_from` on.
    InForce,
    /// Not revoked, and the receipt claims a delivery before its `accipiter_signs_from`.
    BeforeItSigned,
    /// Revoked at or before the receipt's `delivered_at`, or revoked and the receipt claims a
    /// delivery before its `accipiter_signs_from`.
    Revoked,
    /// Revoked after the receipt's `delivered_at`: in force only if the receipt's `audit_link`
    /// names a kept `request` start record of the same request (RCP-6.2a). A stolen key can sign
    /// any instant; the audit chain cannot be rewritten.
    RevokedLater,
}

/// The `audit_link` of a receipt: the start record of its request it names (RCP-2.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditLink {
    /// The `chain_id`.
    pub chain_id: String,
    /// The sequence number.
    pub seq: NonZeroU64,
    /// The hash.
    pub hash: String,
}

/// A notice of a valid receipt about what backs it, in the order in which they are given
/// (RCP-6.2a). `model_withdrawn` is never given before 0.12.0 (RCP-6.2c).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VerifyNotice {
    /// `publication_withdrawn`: the publication of the receipt is withdrawn (RCP-6.2b).
    PublicationWithdrawn,
    /// `repeat_unavailable`: `repeatable_until` is null or before the current instant.
    RepeatUnavailable,
}

impl VerifyNotice {
    /// The member of `notices`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PublicationWithdrawn => "publication_withdrawn",
            Self::RepeatUnavailable => "repeat_unavailable",
        }
    }
}

/// A receipt whose signature verifies with a published key and whose payload is a receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidReceipt {
    /// The `receipt_id` of the payload.
    pub receipt_id: String,
    /// The `kid` of the key that signed it.
    pub kid: String,
    /// Whether that key was in force for it, before the audit link is looked at.
    pub standing: KeyStanding,
    /// The `audit_link` of the payload.
    pub audit_link: AuditLink,
    /// The `manifest_id` of the payload; `None` for a text that names no publication of Mergus,
    /// which can have no marker.
    pub manifest_id: Option<ManifestId>,
    /// The notices that the receipt alone gives, in the order of RCP-6.2a.
    pub notices: Vec<VerifyNotice>,
}

/// What the receipt component finds of a receipt presented to Verify (RCP-6.2a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiptCheck {
    /// Not valid, for the first reason that applies.
    Invalid(InvalidReceipt),
    /// Valid.
    Valid(ValidReceipt),
}

/// Why a receipt presented to Verify got no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyFailure {
    /// `ACC_RCP_MALFORMED`: the receipt is not three base64url parts separated by `.`
    /// (RCP-6.2a).
    Malformed,
    /// The durable place, which keeps the published keys and their revocations, failed.
    Storage(StoreError),
    /// The audit log, which says whether a start record is kept, could not be read.
    Audit(AuditReadError),
    /// `ACC_INTERNAL` (ERR-1.9).
    Internal,
}

impl VerifyFailure {
    /// The code of the failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::Malformed => ErrorCode::RcpMalformed,
            Self::Storage(error) => error.code(),
            Self::Audit(error) => error.code(),
            Self::Internal => ErrorCode::Internal,
        }
    }
}

impl fmt::Display for VerifyFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for VerifyFailure {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcp_6_2a_reasons_and_notices_have_their_names() {
        let reasons = [
            InvalidReceipt::MalformedHeader,
            InvalidReceipt::UnknownKey,
            InvalidReceipt::BadSignature,
            InvalidReceipt::MalformedPayload,
        ]
        .map(InvalidReceipt::name);
        assert_eq!(
            reasons,
            [
                "malformed_header",
                "unknown_key",
                "bad_signature",
                "malformed_payload"
            ]
        );
        assert_eq!(
            VerifyNotice::PublicationWithdrawn.name(),
            "publication_withdrawn"
        );
        assert_eq!(VerifyNotice::RepeatUnavailable.name(), "repeat_unavailable");
        assert_eq!(VerifyFailure::Malformed.code().text(), "ACC_RCP_MALFORMED");
    }
}
