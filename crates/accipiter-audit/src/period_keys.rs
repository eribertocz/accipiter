//! The key of each period, shared by every replica through the durable place (AUD-5.2a).
//!
//! The key of a period is drawn when the first record of the period is written, and stored at
//! `audit-keys/<period>.json` only if absent (OPS-2.3). A replica that finds it already written
//! reads and unwraps that one, so every replica uses the same key for a period. Only the key of
//! the period that receives records is held in memory.

use std::sync::{Mutex, PoisonError};

use accipiter_contracts::base64::{self, Encoding};
use accipiter_ports::{ConditionalWrite, ObjectKey, ObjectStore};
use serde_json::Value;

use crate::sealing::{self, PeriodKey, Sealing};

/// The first segment of the key of every stored period key (AUD-5.2a).
pub(crate) const PREFIX: &str = "audit-keys";

/// Why the key of a period could not be had: the records of its period then fail like an
/// unavailable store (AUD-1.2, AUD-5.2a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyUnavailable;

/// The key of the period that receives records, and how to get the key of another one.
pub(crate) struct PeriodKeys {
    pub(crate) sealing: Sealing,
    current: Mutex<Option<(String, PeriodKey)>>,
}

impl PeriodKeys {
    /// The keys of the periods sealed with `sealing`, none held yet.
    pub(crate) const fn new(sealing: Sealing) -> Self {
        Self {
            sealing,
            current: Mutex::new(None),
        }
    }

    /// The key of `period`: the one held, else the one stored in `store`, else a new one stored
    /// only if absent (AUD-5.2a). It replaces the key held for an earlier period.
    pub(crate) async fn key<S: ObjectStore>(
        &self,
        store: &S,
        period: &str,
    ) -> Result<PeriodKey, KeyUnavailable> {
        if let Some((held, key)) = self.held().as_ref()
            && held == period
        {
            return Ok(key.clone());
        }
        let key = self.stored_or_new(store, period).await?;
        *self.held() = Some((period.to_owned(), key.clone()));
        Ok(key)
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Option<(String, PeriodKey)>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn stored_or_new<S: ObjectStore>(
        &self,
        store: &S,
        period: &str,
    ) -> Result<PeriodKey, KeyUnavailable> {
        let object = key_object(period).ok_or(KeyUnavailable)?;
        if let Some(key) = self.read(store, &object, period).await? {
            return Ok(key);
        }
        let key = PeriodKey::draw(self.sealing.randomness.as_ref()).map_err(|_| KeyUnavailable)?;
        let bytes = sealing::wrap(&self.sealing, period, &key).map_err(|_| KeyUnavailable)?;
        match store.create(&object, bytes).await {
            Ok(ConditionalWrite::Written(_)) => Ok(key),
            Ok(ConditionalWrite::Rejected) => self
                .read(store, &object, period)
                .await?
                .ok_or(KeyUnavailable),
            Err(_) => Err(KeyUnavailable),
        }
    }

    /// The key stored at `object` for `period`, or `None` when nothing is stored there.
    async fn read<S: ObjectStore>(
        &self,
        store: &S,
        object: &ObjectKey,
        period: &str,
    ) -> Result<Option<PeriodKey>, KeyUnavailable> {
        match store.read(object).await {
            Ok(None) => Ok(None),
            Ok(Some(stored)) => sealing::unwrap(&self.sealing.master, period, &stored.bytes)
                .map(Some)
                .ok_or(KeyUnavailable),
            Err(_) => Err(KeyUnavailable),
        }
    }
}

/// Whether `bytes` have the form of the key of `period`, which only the master key unwraps
/// (AUD-5.2a).
pub(crate) fn is_stored(period: &str, bytes: &[u8]) -> bool {
    let Ok(document) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let text = |name: &str| document.get(name).and_then(Value::as_str);
    let encoded = |name: &str| {
        text(name)
            .and_then(|text| base64::decode(text, Encoding::StandardPadded))
            .is_some()
    };
    text("period") == Some(period) && encoded("nonce") && encoded("wrapped")
}

/// `audit-keys/<period>.json` (AUD-5.2a).
pub(crate) fn key_object(period: &str) -> Option<ObjectKey> {
    ObjectKey::new(&format!("{PREFIX}/{period}.json"))
}
