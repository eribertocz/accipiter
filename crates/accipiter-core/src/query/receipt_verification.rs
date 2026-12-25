//! Verify (RCP-6.2, RCP-6.2a): the receipt component checks the receipt against the published
//! keys, and a key revoked after the receipt's delivery is in force for it only when the audit
//! log keeps the start record its `audit_link` names. A receipt that is not trustworthy is an
//! answer, never an error (RCP-4.6). A receipt of a withdrawn publication has its notice
//! (RCP-6.2b).

use accipiter_ports::{
    InvalidReceipt, KeyStanding, ReceiptCheck, ValidReceipt, VerifyFailure, VerifyNotice,
};

use super::QueryPath;

/// The answer of Verify (RCP-6.2a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiptVerdict {
    /// `valid = false`, for the first reason that applies.
    Invalid(InvalidReceipt),
    /// `valid = true`.
    Valid {
        /// The `receipt_id` of the payload.
        receipt_id: String,
        /// The `kid` of the key that signed it.
        kid: String,
        /// Whether that key was in force for it.
        in_force: bool,
        /// The notices that apply, in order.
        notices: Vec<VerifyNotice>,
    },
}

impl ReceiptVerdict {
    /// `trustworthy`: valid, and signed by a key in force for it (RCP-6.2a).
    #[must_use]
    pub const fn is_trustworthy(&self) -> bool {
        matches!(self, Self::Valid { in_force: true, .. })
    }
}

impl QueryPath {
    /// The answer of Verify for `receipt`, a compact JWS (RCP-6.2a). It needs any valid token,
    /// which the door has checked, and records nothing.
    ///
    /// # Errors
    ///
    /// [`VerifyFailure::Malformed`] when `receipt` is not three base64url parts separated by
    /// `.`; [`VerifyFailure::Storage`] when the published keys cannot be read, and
    /// [`VerifyFailure::Audit`] when the audit log cannot.
    pub async fn verify_receipt(&self, receipt: &str) -> Result<ReceiptVerdict, VerifyFailure> {
        match self.components.receipts.verify(receipt).await? {
            ReceiptCheck::Invalid(reason) => Ok(ReceiptVerdict::Invalid(reason)),
            ReceiptCheck::Valid(valid) => {
                let in_force = self.in_force(&valid).await?;
                let publication = &self.components.publication;
                let withdrawn = (valid.manifest_id)
                    .filter(|manifest_id| publication.is_withdrawn(manifest_id))
                    .map(|_| VerifyNotice::PublicationWithdrawn);
                Ok(ReceiptVerdict::Valid {
                    receipt_id: valid.receipt_id,
                    kid: valid.kid,
                    in_force,
                    notices: withdrawn.into_iter().chain(valid.notices).collect(),
                })
            }
        }
    }

    /// Whether the key of `valid` was in force for it. A key revoked after its delivery is in
    /// force only when the audit log keeps the `request` start record of the same request that
    /// its `audit_link` names; an expired start record is not kept (RCP-6.2a).
    async fn in_force(&self, valid: &ValidReceipt) -> Result<bool, VerifyFailure> {
        match valid.standing {
            KeyStanding::InForce => Ok(true),
            KeyStanding::BeforeItSigned | KeyStanding::Revoked => Ok(false),
            KeyStanding::RevokedLater => self
                .components
                .audit_reader
                .is_kept_start(&valid.receipt_id, &valid.audit_link)
                .await
                .map_err(VerifyFailure::Audit),
        }
    }
}
