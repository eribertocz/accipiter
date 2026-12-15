//! Where the validator obtains the keys of an issuer.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use accipiter_ports::{IssuerId, PortFuture};

use super::KeySet;

/// The keys of an issuer cannot be obtained (IDN-4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeysUnavailable;

impl fmt::Display for KeysUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the keys of the issuer are not available")
    }
}

impl std::error::Error for KeysUnavailable {}

/// Gives the current keys of each issuer.
pub trait KeySource: Send + Sync {
    /// Returns the keys of the issuer `issuer`.
    ///
    /// # Errors
    ///
    /// [`KeysUnavailable`] when they cannot be obtained; every token of that issuer is then
    /// rejected (IDN-4.2).
    fn keys(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable>;

    /// Returns the keys of the issuer `issuer` after a token named a `kid` they do not hold.
    ///
    /// A source that fetches keys MAY refresh them here, at most once every 30 seconds per
    /// issuer (IDN-4.3). By default it gives the same keys as [`KeySource::keys`].
    ///
    /// # Errors
    ///
    /// [`KeysUnavailable`] when they cannot be obtained (IDN-4.2).
    fn keys_after_unknown_key(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.keys(issuer)
    }

    /// [`KeySource::keys`], for a caller that serves other requests at the same time: an
    /// exchange with the issuer is awaited without holding a thread (IDN-4.6). By default it
    /// runs [`KeySource::keys`], which suits a source that never waits for an issuer.
    ///
    /// # Errors
    ///
    /// As [`KeySource::keys`].
    fn keys_awaiting<'a>(
        &'a self,
        issuer: &'a IssuerId,
    ) -> PortFuture<'a, Result<Arc<KeySet>, KeysUnavailable>> {
        Box::pin(std::future::ready(self.keys(issuer)))
    }

    /// [`KeySource::keys_after_unknown_key`], awaited without holding a thread (IDN-4.6). By
    /// default it runs [`KeySource::keys_after_unknown_key`].
    ///
    /// # Errors
    ///
    /// As [`KeySource::keys_after_unknown_key`].
    fn keys_after_unknown_key_awaiting<'a>(
        &'a self,
        issuer: &'a IssuerId,
    ) -> PortFuture<'a, Result<Arc<KeySet>, KeysUnavailable>> {
        Box::pin(std::future::ready(self.keys_after_unknown_key(issuer)))
    }
}

/// Fixed key sets, given by the caller.
#[derive(Clone, Debug, Default)]
pub struct StaticKeySource {
    sets: BTreeMap<IssuerId, Arc<KeySet>>,
}

impl StaticKeySource {
    /// Creates a source with no keys.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the keys of the issuer `issuer`, replacing any earlier ones.
    #[must_use]
    pub fn with(mut self, issuer: IssuerId, keys: KeySet) -> Self {
        self.sets.insert(issuer, Arc::new(keys));
        self
    }
}

impl KeySource for StaticKeySource {
    fn keys(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.sets.get(issuer).cloned().ok_or(KeysUnavailable)
    }
}
