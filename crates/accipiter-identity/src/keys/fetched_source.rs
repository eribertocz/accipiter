//! The keys of the issuers, fetched over HTTPS and kept in memory (IDN-2.4, IDN-4).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{Clock, IssuerId, MonotonicInstant};

use super::discovery::{KeyLocation, jwks_uri};
use super::freshness::{MAXIMUM_AGE, REFRESH_ATTEMPT_INTERVAL, freshness};
use super::{KeySet, KeySource, KeysUnavailable};
use crate::algorithm::Algorithm;
use crate::configuration::IdentitySettings;
use crate::fetching::{
    DevelopmentMode, FetchFailure, HttpsTransport, fetch_document, off_the_async_threads,
};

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
    /// Whether a refresh is in progress: the requests that need one wait for it instead of
    /// starting another (IDN-4.6).
    refreshing: bool,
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
    id: IssuerId,
    location: KeyLocation,
    algorithms: BTreeSet<Algorithm>,
    cache: Mutex<CachedKeys>,
    /// Signalled when a refresh ends.
    refreshed: Condvar,
}

impl IssuerKeys {
    /// The cache, locked. It is never held during an exchange with the issuer (IDN-4.6).
    fn lock(&self) -> MutexGuard<'_, CachedKeys> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits, off the asynchronous threads, until the refresh in progress ends, and returns the
    /// keys it left: the new ones, or after a failure the stored ones still within their
    /// maximum age (IDN-4.2, IDN-4.6).
    fn after_refresh<C: Clock>(
        &self,
        cached: MutexGuard<'_, CachedKeys>,
        clock: &C,
    ) -> Result<Arc<KeySet>, KeysUnavailable> {
        let cached = off_the_async_threads(|| {
            self.refreshed
                .wait_while(cached, |cached| cached.refreshing)
                .unwrap_or_else(PoisonError::into_inner)
        });
        cached.usable(clock.now_monotonic())
    }
}

/// A refresh in progress. However it ends, dropping it marks the refresh as ended and wakes the
/// requests that wait for it.
struct RefreshInProgress<'a>(&'a IssuerKeys);

impl Drop for RefreshInProgress<'_> {
    fn drop(&mut self) {
        self.0.lock().refreshing = false;
        self.0.refreshed.notify_all();
    }
}

/// Fetches the keys of the trusted issuers and keeps them in memory (IDN-4).
///
/// The keys of an issuer are read on first use, and again when they are no longer fresh. A
/// failed refresh keeps the stored keys while they are within 24 hours of their fetch, and the
/// next attempt waits at least 30 seconds, whatever the traffic. Every time
/// comes from the injected clock (ENG-4.2).
///
/// An exchange holds only the requests that need it (IDN-4.6): the cache of an issuer is not
/// locked during an exchange, so a token whose keys are fresh is validated while a refresh is in
/// progress, and a request that needs a refresh already in progress waits for that one exchange
/// instead of starting another. The wait happens off the asynchronous threads.
#[derive(Debug)]
pub struct FetchedKeySource<T, C> {
    issuers: BTreeMap<IssuerId, IssuerKeys>,
    transport: T,
    clock: C,
    mode: DevelopmentMode,
}

/// Records a failed refresh of the keys of `issuer` as the metric
/// `accipiter_issuer_failures_total` of OPS-5.4, through the `tracing` facade: the program turns
/// the event into the metric. It carries the issuer identifier and nothing of the response.
fn record_key_failure(issuer: &IssuerId) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_issuer_failures_total",
        issuer = issuer.as_str(),
        kind = "keys",
        value = 1_u64
    );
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
                    id: issuer.id().clone(),
                    location: KeyLocation::new(issuer.issuer(), issuer.jwks_uri()),
                    algorithms: issuer.algorithms.clone(),
                    cache: Mutex::new(CachedKeys::default()),
                    refreshed: Condvar::new(),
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

    /// Refreshes the keys of `issuer` as the one exchange of this refresh, with the cache
    /// unlocked during the exchange; on failure, the stored keys still within their maximum age
    /// (IDN-4.2, IDN-4.6).
    fn refresh(
        &self,
        issuer: &IssuerKeys,
        mut cached: MutexGuard<'_, CachedKeys>,
        now: MonotonicInstant,
    ) -> Result<Arc<KeySet>, KeysUnavailable> {
        cached.last_attempt = Some(now);
        cached.refreshing = true;
        drop(cached);
        let in_progress = RefreshInProgress(issuer);
        let fetched = self.fetch(issuer, now);
        let mut cached = issuer.lock();
        let keys = if let Ok(stored) = fetched {
            let keys = Arc::clone(&stored.keys);
            cached.stored = Some(stored);
            Ok(keys)
        } else {
            record_key_failure(&issuer.id);
            cached.usable(now)
        };
        drop(cached);
        drop(in_progress);
        keys
    }

    /// The keys of `issuer` and its locked cache.
    fn cache_of(
        &self,
        issuer: &IssuerId,
    ) -> Result<(&IssuerKeys, MutexGuard<'_, CachedKeys>), KeysUnavailable> {
        let keys = self.issuers.get(issuer).ok_or(KeysUnavailable)?;
        Ok((keys, keys.lock()))
    }
}

impl<T: HttpsTransport, C: Clock> KeySource for FetchedKeySource<T, C> {
    fn keys(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        let (keys, cached) = self.cache_of(issuer)?;
        let now = self.clock.now_monotonic();
        if let Some(fresh) = cached.fresh(now) {
            return Ok(fresh);
        }
        if cached.refreshing {
            keys.after_refresh(cached, &self.clock)
        } else if cached.may_attempt_refresh(now) {
            self.refresh(keys, cached, now)
        } else {
            cached.usable(now)
        }
    }

    fn keys_after_unknown_key(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        let (keys, cached) = self.cache_of(issuer)?;
        let now = self.clock.now_monotonic();
        if cached.refreshing {
            keys.after_refresh(cached, &self.clock)
        } else if cached.may_attempt_refresh(now) {
            self.refresh(keys, cached, now)
        } else {
            cached.usable(now)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use accipiter_ports::{TestClock, UtcTimestamp};
    use tracing::field::{Field, Visit};
    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Metadata, Subscriber};

    use super::*;
    use crate::configuration::{Environment, RawIdentitySection};
    use crate::fetching::{FetchLimits, FormPost, HttpsResponse, TransportFailure};

    /// An issuer that never answers.
    struct Down;

    impl HttpsTransport for Down {
        fn get(&self, _: &str, _: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
            Err(TransportFailure::Connection)
        }

        fn post_form(
            &self,
            _: &str,
            _: &FormPost,
            _: FetchLimits,
        ) -> Result<HttpsResponse, TransportFailure> {
            Err(TransportFailure::Connection)
        }
    }

    /// The target of one event and its fields, as `name=value` text.
    type CapturedEvent = (String, Vec<String>);

    /// Every event.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<CapturedEvent>>>);

    struct Fields(Vec<String>);

    impl Visit for Fields {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            self.0.push(format!("{}={value:?}", field.name()));
        }
    }

    impl Subscriber for Captured {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &Attributes<'_>) -> Id {
            Id::from_u64(1)
        }
        fn record(&self, _: &Id, _: &Record<'_>) {}
        fn record_follows_from(&self, _: &Id, _: &Id) {}
        fn event(&self, event: &Event<'_>) {
            let mut fields = Fields(Vec::new());
            event.record(&mut fields);
            let target = event.metadata().target().to_owned();
            self.0.lock().unwrap().push((target, fields.0));
        }
        fn enter(&self, _: &Id) {}
        fn exit(&self, _: &Id) {}
    }

    const CONFIGURATION: &str = r#"
[identity]
resource = "https://a.test.example"

[[identity.issuers]]
id = "partners"
issuer = "https://partners.test.example"
user_type = "external"
lane = "external"
advertise = false
algorithms = ["EdDSA"]
max_scopes = ["accipiter:query"]
jwks_uri = "https://keys.test.example/certs"
expected_audience = "https://a.test.example"
"#;

    #[derive(serde::Deserialize)]
    struct Document {
        identity: RawIdentitySection,
    }

    #[test]
    fn ops_5_4_a_failed_refresh_of_keys_is_an_issuer_failure() {
        let raw = toml::from_str::<Document>(CONFIGURATION).unwrap().identity;
        let settings = IdentitySettings::check(raw, Environment::Test).unwrap();
        let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(0));
        let source = FetchedKeySource::new(&settings, Down, clock, DevelopmentMode::Disabled);
        let captured = Captured::default();
        let issuer = IssuerId::new("partners".to_owned()).unwrap();
        tracing::subscriber::with_default(captured.clone(), || {
            assert!(source.keys(&issuer).is_err());
            assert!(source.keys(&issuer).is_err());
        });
        let events = captured.0.lock().unwrap().clone();
        assert_eq!(
            events,
            vec![(
                METRIC_TARGET.to_owned(),
                vec![
                    "metric=\"accipiter_issuer_failures_total\"".to_owned(),
                    "issuer=\"partners\"".to_owned(),
                    "kind=\"keys\"".to_owned(),
                    "value=1".to_owned(),
                ]
            )]
        );
    }
}
