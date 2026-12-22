//! The signer of receipts: it records the key in the history before its first receipt, then
//! signs (RCP-4.1, RCP-4.3, RCP-4.7).

use std::sync::atomic::{AtomicBool, Ordering};

use accipiter_contracts::documents::receipt::Receipt;
use accipiter_contracts::{SignedReceipt, SignedSessionSummary};
use accipiter_ports::{
    Clock, ConditionalWrite, ObjectStore, ReceiptCheck, UtcTimestamp, VerifyFailure,
};
use serde_json::Value;

use crate::error::ReceiptError;
use crate::jws;
use crate::key::ReceiptKey;
use crate::key_set::{KeyRecord, receipt_key_set};
use crate::published::PublishedKeys;
use crate::time::utc_microseconds;
use crate::verification::{CompactReceipt, check};

/// The receipt component of a replica: it alone holds the signing key (RCP-1.5).
#[derive(Debug)]
pub struct ReceiptSigner<S, C> {
    key: ReceiptKey,
    store: S,
    clock: C,
    recorded: AtomicBool,
}

impl<S: ObjectStore, C: Clock> ReceiptSigner<S, C> {
    /// The signer that signs with `key`, keeps the history of keys in `store`, the durable
    /// place, and dates the first signature of the key with `clock`.
    #[must_use]
    pub const fn new(key: ReceiptKey, store: S, clock: C) -> Self {
        Self {
            key,
            store,
            clock,
            recorded: AtomicBool::new(false),
        }
    }

    /// `receipt` as a JWS in compact serialization (RCP-4.1).
    ///
    /// Before the first receipt of the key, its object of the history is written only if
    /// absent, with the current instant as `accipiter_signs_from` (RCP-4.3). An object already
    /// there, written by another replica or an earlier start, is kept as it is.
    ///
    /// # Errors
    ///
    /// [`ReceiptError::SigningUnavailable`] when the history cannot be written: the key cannot
    /// sign yet, and the result must not be delivered (RCP-4.7). [`ReceiptError::Internal`] when
    /// the receipt has no canonical form.
    pub async fn sign(&self, receipt: &Receipt) -> Result<SignedReceipt, ReceiptError> {
        self.record_key().await?;
        jws::sign(receipt, &self.key)
    }

    /// The summary `payload` as a JWS in compact serialization, signed like a receipt, after
    /// the same record of the key (RCP-6.8a, RCP-4.3).
    ///
    /// # Errors
    ///
    /// As [`Self::sign`].
    pub async fn sign_summary(
        &self,
        payload: &Value,
    ) -> Result<SignedSessionSummary, ReceiptError> {
        self.record_key().await?;
        jws::sign_summary(payload, &self.key)
    }

    /// The current instant of the injected clock (ENG-4.2).
    pub(crate) fn now(&self) -> UtcTimestamp {
        self.clock.now_utc()
    }

    /// The JWKS document of the receipt keys of the durable place (RCP-4.3).
    ///
    /// # Errors
    ///
    /// As [`receipt_key_set`].
    pub async fn key_set(&self) -> Result<String, ReceiptError> {
        receipt_key_set(&self.store).await
    }

    /// What Verify finds of `receipt` against the keys of the durable place, with their
    /// revocations, at the current instant of the clock (RCP-6.2a).
    ///
    /// # Errors
    ///
    /// [`VerifyFailure::Malformed`] when `receipt` is not three base64url parts separated by
    /// `.`, and [`VerifyFailure::Storage`] or [`VerifyFailure::Internal`] when the published keys
    /// cannot be read.
    pub async fn verify(&self, receipt: &str) -> Result<ReceiptCheck, VerifyFailure> {
        let compact = CompactReceipt::parse(receipt).ok_or(VerifyFailure::Malformed)?;
        let keys = PublishedKeys::from_store(&self.store)
            .await
            .map_err(|error| match error {
                ReceiptError::Storage(error) => VerifyFailure::Storage(error),
                ReceiptError::SigningUnavailable | ReceiptError::Internal => {
                    VerifyFailure::Internal
                }
            })?;
        Ok(check(&compact, &keys, self.clock.now_utc()))
    }

    /// The `kid` of the signing key.
    #[must_use]
    pub fn kid(&self) -> &str {
        self.key.kid()
    }

    async fn record_key(&self) -> Result<(), ReceiptError> {
        if self.recorded.load(Ordering::Acquire) {
            return Ok(());
        }
        let record = KeyRecord {
            kid: self.key.kid().to_owned(),
            x: self.key.x().to_owned(),
            signs_from: utc_microseconds(self.clock.now_utc()),
        };
        let object = KeyRecord::object_key(&record.kid).ok_or(ReceiptError::Internal)?;
        match self.store.create(&object, record.to_bytes()?).await {
            Ok(ConditionalWrite::Written(_) | ConditionalWrite::Rejected) => {
                self.recorded.store(true, Ordering::Release);
                Ok(())
            }
            Err(_) => Err(ReceiptError::SigningUnavailable),
        }
    }
}
