//! Verifying a receipt against the published keys (RCP-6.2a, RCP-6.3a): the compact JWS, its
//! header, its key, its signature and its payload, in that order, then whether the key was in
//! force for it and the notices that apply.

use accipiter_contracts::base64;
use accipiter_contracts::documents::receipt::Receipt;
use accipiter_contracts::{Nullable, read_str};
use accipiter_ports::{
    AuditLink, InvalidReceipt, KeyStanding, ManifestId, ReceiptCheck, UtcTimestamp, ValidReceipt,
    VerifyNotice,
};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use serde_json::{Map, Value};

use crate::jws::{ALGORITHM, RECEIPT_TYPE};
use crate::published::{PublishedKey, PublishedKeys};
use crate::time::parse_rfc3339;

/// A receipt in compact serialization: three base64url parts separated by `.` (RFC 7515,
/// section 7.1). Nothing else of it is checked yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactReceipt<'a> {
    header: &'a str,
    payload: &'a str,
    signature: &'a str,
}

impl<'a> CompactReceipt<'a> {
    /// The parts of `text`, or `None` when it is not three base64url parts separated by `.`,
    /// which Verify answers `ACC_RCP_MALFORMED` (RCP-6.2a).
    #[must_use]
    pub fn parse(text: &'a str) -> Option<Self> {
        let mut parts = text.split('.');
        let (header, payload, signature) = (parts.next()?, parts.next()?, parts.next()?);
        let shaped = parts.next().is_none()
            && [header, payload, signature]
                .iter()
                .all(|part| base64::has_url_form(part));
        shaped.then_some(Self {
            header,
            payload,
            signature,
        })
    }

    /// The payload, when it is a JSON object (RCP-6.4a).
    #[must_use]
    pub fn payload(&self) -> Option<Map<String, Value>> {
        serde_json::from_slice(&base64::decode_url(self.payload)?).ok()
    }

    /// The `kid` of a header that is that of RCP-4.1: exactly `alg = "EdDSA"`,
    /// `typ = "accipiter-receipt+jws"` and a `kid`.
    fn kid(&self) -> Option<String> {
        let bytes = base64::decode_url(self.header)?;
        let header: Map<String, Value> = serde_json::from_slice(&bytes).ok()?;
        let text = |name: &str| header.get(name).and_then(Value::as_str);
        let valid = header.len() == 3
            && text("alg") == Some(ALGORITHM)
            && text("typ") == Some(RECEIPT_TYPE);
        valid.then(|| text("kid").map(str::to_owned))?
    }

    /// Whether the signature verifies with `key` over the header and the payload as they were
    /// sent.
    fn is_signed_by(&self, key: &PublishedKey) -> bool {
        let Some(signature) = base64::decode_url(self.signature) else {
            return false;
        };
        let signing_input = format!("{}.{}", self.header, self.payload);
        UnparsedPublicKey::new(&ED25519, &key.public_key)
            .verify(signing_input.as_bytes(), &signature)
            .is_ok()
    }

    /// The payload, when it validates against `contracts/receipt.md` and its instants read.
    fn receipt(&self) -> Option<(Receipt, UtcTimestamp)> {
        let bytes = base64::decode_url(self.payload)?;
        let receipt: Receipt = read_str(std::str::from_utf8(&bytes).ok()?).ok()?;
        let delivered_at = parse_rfc3339(receipt.delivered_at.as_str())?;
        Some((receipt, delivered_at))
    }
}

/// A receipt whose signature verifies with a published key.
#[derive(Debug, Clone, PartialEq)]
pub struct VerifiedReceipt {
    /// The payload.
    pub receipt: Receipt,
    /// The `kid` of the key that signed it.
    pub kid: String,
    /// Whether that key was in force for it, before the audit link is looked at (RCP-6.2a).
    pub standing: KeyStanding,
}

/// `receipt` verified against `keys`, or the first reason it is not valid, in the order of
/// RCP-6.2a: `malformed_header`, `unknown_key`, `bad_signature`, `malformed_payload`.
///
/// # Errors
///
/// The [`InvalidReceipt`] reason.
pub fn verify_receipt(
    receipt: &CompactReceipt<'_>,
    keys: &PublishedKeys,
) -> Result<VerifiedReceipt, InvalidReceipt> {
    let kid = receipt.kid().ok_or(InvalidReceipt::MalformedHeader)?;
    let key = keys.find(&kid).ok_or(InvalidReceipt::UnknownKey)?;
    if !receipt.is_signed_by(key) {
        return Err(InvalidReceipt::BadSignature);
    }
    let (payload, delivered_at) = receipt.receipt().ok_or(InvalidReceipt::MalformedPayload)?;
    Ok(VerifiedReceipt {
        receipt: payload,
        standing: standing(key, delivered_at),
        kid,
    })
}

/// Whether `key` was in force for a receipt delivered at `delivered_at` (RCP-6.2a): from its
/// `accipiter_signs_from` on, and not revoked at `delivered_at`.
fn standing(key: &PublishedKey, delivered_at: UtcTimestamp) -> KeyStanding {
    let before_it_signed = delivered_at < key.signs_from;
    match key.revoked_from {
        Some(revoked_from) if before_it_signed || revoked_from <= delivered_at => {
            KeyStanding::Revoked
        }
        Some(_) => KeyStanding::RevokedLater,
        None if before_it_signed => KeyStanding::BeforeItSigned,
        None => KeyStanding::InForce,
    }
}

/// The notices of RCP-6.2a for `receipt` at `now`: `repeat_unavailable` when `repeatable_until`
/// is null or before `now`. The core adds the one of a withdrawn publication (RCP-6.2b); no model
/// is withdrawn in this version (RCP-6.2c).
fn notices(receipt: &Receipt, now: UtcTimestamp) -> Vec<VerifyNotice> {
    let until = match &receipt.repeatable_until {
        Nullable::Value(until) => parse_rfc3339(until.as_str()),
        Nullable::Null => None,
    };
    let repeatable = until.is_some_and(|until| now <= until);
    if repeatable {
        Vec::new()
    } else {
        vec![VerifyNotice::RepeatUnavailable]
    }
}

/// What Verify finds of `receipt` against `keys` at `now` (RCP-6.2a).
pub(crate) fn check(
    receipt: &CompactReceipt<'_>,
    keys: &PublishedKeys,
    now: UtcTimestamp,
) -> ReceiptCheck {
    match verify_receipt(receipt, keys) {
        Err(reason) => ReceiptCheck::Invalid(reason),
        Ok(verified) => {
            let link = &verified.receipt.audit_link;
            ReceiptCheck::Valid(ValidReceipt {
                receipt_id: verified.receipt.receipt_id.as_str().to_owned(),
                notices: notices(&verified.receipt, now),
                audit_link: AuditLink {
                    chain_id: link.chain_id.as_str().to_owned(),
                    seq: link.seq,
                    hash: link.hash.as_str().to_owned(),
                },
                manifest_id: ManifestId::new(verified.receipt.manifest_id.as_str()),
                kid: verified.kid,
                standing: verified.standing,
            })
        }
    }
}
