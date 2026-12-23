//! The signer of receipts: it records the key in the history at start-up, or at the latest before
//! its first receipt, then signs (RCP-4.1, RCP-4.3, RCP-4.7).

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
    /// The instant at which the replica read the key, as its history states it (RCP-4.3).
    signs_from: String,
    recorded: AtomicBool,
}

impl<S: ObjectStore, C: Clock> ReceiptSigner<S, C> {
    /// The signer that signs with `key`, keeps the history of keys in `store`, the durable
    /// place, and takes the current instant of `clock` as the one at which the replica read the
    /// key (RCP-4.3): it is created as soon as the key is read.
    #[must_use]
    pub fn new(key: ReceiptKey, store: S, clock: C) -> Self {
        let signs_from = utc_microseconds(clock.now_utc());
        Self {
            key,
            store,
            clock,
            signs_from,
            recorded: AtomicBool::new(false),
        }
    }

    /// `receipt` as a JWS in compact serialization (RCP-4.1).
    ///
    /// The key is recorded first when the start-up could not do it ([`Self::record_key`]).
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

    /// Writes the key to the history, only if absent, with the instant at which the replica read
    /// it as `accipiter_signs_from` (RCP-4.3). The replica calls it at start-up; the first
    /// receipt calls it again when the place could not be written then. An object already there,
    /// written by another replica or an earlier start, is kept as it is.
    ///
    /// # Errors
    ///
    /// [`ReceiptError::SigningUnavailable`] when the place cannot be written.
    pub async fn record_key(&self) -> Result<(), ReceiptError> {
        if self.recorded.load(Ordering::Acquire) {
            return Ok(());
        }
        let record = KeyRecord {
            kid: self.key.kid().to_owned(),
            x: self.key.x().to_owned(),
            signs_from: self.signs_from.clone(),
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
