//! The keys of the issuers, fetched over HTTPS and kept in memory (IDN-2.4, IDN-4).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::{Clock, IssuerId, MonotonicInstant};

use super::discovery::{KeyLocation, jwks_uri};
use super::freshness::{MAXIMUM_AGE, REFRESH_ATTEMPT_INTERVAL, freshness};
use super::{KeySet, KeySource, KeysUnavailable};
use crate::algorithm::Algorithm;
use crate::configuration::IdentitySettings;
use crate::fetching::{DevelopmentMode, FetchFailure, HttpsTransport, fetch_document};

/// Keys received from an issuer.
#[derive(Debug)]
struct StoredKeys {
    keys: Arc<KeySet>,
    fetched_at: MonotonicInstant,
    freshness: Duration,
}

/// What is kept of one issuer between requests.
#[derive(Debug, Default)]
struct CachedKeys {
    stored: Option<StoredKeys>,
    last_attempt: Option<MonotonicInstant>,
}

impl CachedKeys {
    /// The stored keys, while they are fresh (IDN-4.1).
    fn fresh(&self, now: MonotonicInstant) -> Option<Arc<KeySet>> {
        self.stored
            .as_ref()
            .filter(|stored| now.duration_since(stored.fetched_at) < stored.freshness)
            .map(|stored| Arc::clone(&stored.keys))
    }

    /// The stored keys, while they are within the maximum age (IDN-4.2).
    fn usable(&self, now: MonotonicInstant) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.stored
            .as_ref()
            .filter(|stored| now.duration_since(stored.fetched_at) <= MAXIMUM_AGE)
            .map(|stored| Arc::clone(&stored.keys))
            .ok_or(KeysUnavailable)
    }

    /// Whether a refresh may be attempted now: at most once every 30 seconds per issuer, after a
    /// failed refresh (IDN-4.2) and for an unknown `kid` (IDN-4.3).
    fn may_attempt_refresh(&self, now: MonotonicInstant) -> bool {
        self.last_attempt
            .is_none_or(|last| now.duration_since(last) >= REFRESH_ATTEMPT_INTERVAL)
    }
}

/// One trusted issuer, as the key source sees it.
#[derive(Debug)]
struct IssuerKeys {
    location: KeyLocation,
    algorithms: BTreeSet<Algorithm>,
    cache: Mutex<CachedKeys>,
}

/// Fetches the keys of the trusted issuers and keeps them in memory (IDN-4).
///
/// The keys of an issuer are read on first use, and again when they are no longer fresh. A
/// failed refresh keeps the stored keys while they are within 24 hours of their fetch, and the
/// next attempt waits at least 30 seconds, whatever the traffic. Every time
/// comes from the injected clock (ENG-4.2).
#[derive(Debug)]
pub struct FetchedKeySource<T, C> {
    issuers: BTreeMap<IssuerId, IssuerKeys>,
    transport: T,
    clock: C,
    mode: DevelopmentMode,
}

impl<T: HttpsTransport, C: Clock> FetchedKeySource<T, C> {
    /// Creates a source for the issuers of `settings`, with no keys yet. The transport is used
    /// only for the addresses `mode` permits (IDN-2.4).
    #[must_use]
    pub fn new(settings: &IdentitySettings, transport: T, clock: C, mode: DevelopmentMode) -> Self {
        let issuers = settings
            .issuers()
            .iter()
            .map(|issuer| {
                let keys = IssuerKeys {
                    location: KeyLocation::new(issuer.issuer(), issuer.jwks_uri()),
                    algorithms: issuer.algorithms.clone(),
                    cache: Mutex::new(CachedKeys::default()),
                };
                (issuer.id().clone(), keys)
            })
            .collect();
        Self {
            issuers,
            transport,
            clock,
            mode,
        }
    }

    /// The `jwks_uri` of the first discovery document that can be read (IDN-2.4).
    fn discover(&self, documents: &[String]) -> Result<String, FetchFailure> {
        let mut failure = FetchFailure::Malformed;
        for address in documents {
            match fetch_document(&self.transport, &self.clock, self.mode, address) {
                Ok(document) => match jwks_uri(&document.body) {
                    Some(found) => return Ok(found),
                    None => failure = FetchFailure::Malformed,
                },
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }

    /// Reads the current keys of `issuer`, fetched at `now`.
    fn fetch(
        &self,
        issuer: &IssuerKeys,
        now: MonotonicInstant,
    ) -> Result<StoredKeys, FetchFailure> {
        let address = match &issuer.location {
            KeyLocation::Declared { jwks_uri } => jwks_uri.clone(),
            KeyLocation::Discovery { documents } => self.discover(documents)?,
        };
        let document = fetch_document(&self.transport, &self.clock, self.mode, &address)?;
        let keys = KeySet::for_algorithms(&document.body, &issuer.algorithms)
            .map_err(|_| FetchFailure::Malformed)?;
        Ok(StoredKeys {
            keys: Arc::new(keys),
            fetched_at: now,
            freshness: freshness(document.cache_control.as_deref()),
        })
    }

    /// Refreshes the keys of `issuer`; on failure, the stored keys still within their maximum
    /// age (IDN-4.2).
    fn refresh(
        &self,
        issuer: &IssuerKeys,
        cached: &mut CachedKeys,
        now: MonotonicInstant,
    ) -> Result<Arc<KeySet>, KeysUnavailable> {
        cached.last_attempt = Some(now);
        match self.fetch(issuer, now) {
            Ok(stored) => {
                let keys = Arc::clone(&stored.keys);
                cached.stored = Some(stored);
                Ok(keys)
            }
            Err(_) => cached.usable(now),
        }
    }

    /// Runs `action` on the cache of the issuer `issuer`, at the current instant.
    fn with_cache(
        &self,
        issuer: &IssuerId,
        action: impl FnOnce(
            &IssuerKeys,
            &mut CachedKeys,
            MonotonicInstant,
        ) -> Result<Arc<KeySet>, KeysUnavailable>,
    ) -> Result<Arc<KeySet>, KeysUnavailable> {
        let keys = self.issuers.get(issuer).ok_or(KeysUnavailable)?;
        let mut cached = keys.cache.lock().unwrap_or_else(PoisonError::into_inner);
        action(keys, &mut cached, self.clock.now_monotonic())
    }
}

impl<T: HttpsTransport, C: Clock> KeySource for FetchedKeySource<T, C> {
    fn keys(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.with_cache(issuer, |keys, cached, now| match cached.fresh(now) {
            Some(fresh) => Ok(fresh),
            None if cached.may_attempt_refresh(now) => self.refresh(keys, cached, now),
            None => cached.usable(now),
        })
    }

    fn keys_after_unknown_key(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.with_cache(issuer, |keys, cached, now| {
            if cached.may_attempt_refresh(now) {
                self.refresh(keys, cached, now)
            } else {
                cached.usable(now)
            }
        })
    }
}
