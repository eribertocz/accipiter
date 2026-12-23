//! The keys of the issuers, fetched over HTTPS and kept in memory (IDN-2.4, IDN-4).

use std::collections::BTreeMap;
use std::sync::Arc;

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{Clock, IssuerId, MonotonicInstant, PortFuture};

use super::discovery::{KeyLocation, jwks_uri};
use super::freshness::freshness;
use super::issuer_cache::{IssuerKeys, Need, RefreshInProgress, Step, StoredKeys};
use super::{KeySet, KeySource, KeysUnavailable};
use crate::configuration::IdentitySettings;
use crate::fetching::{FetchFailure, HttpsTransport, fetch_document, on_blocking_thread};
use crate::installation_transport::InstallationTransport;

/// How the source talks to the issuers: the transport, the clock and the mode.
#[derive(Debug)]
struct Exchange<T, C> {
    transport: T,
    clock: C,
    mode: InstallationTransport,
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
/// instead of starting another. Through [`KeySource::keys_awaiting`], the one exchange runs on a
/// blocking thread and every request awaits it without holding a thread.
#[derive(Debug)]
pub struct FetchedKeySource<T, C> {
    issuers: BTreeMap<IssuerId, Arc<IssuerKeys>>,
    exchange: Arc<Exchange<T, C>>,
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

impl<T: HttpsTransport, C: Clock> Exchange<T, C> {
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

    /// Runs the refresh `in_progress`, begun at `now`, as its one exchange, with the cache
    /// unlocked during the exchange; on failure, the stored keys still within their maximum age
    /// (IDN-4.2, IDN-4.6). Dropping `in_progress` at the end wakes the requests that wait.
    fn refresh(
        &self,
        in_progress: RefreshInProgress,
        now: MonotonicInstant,
    ) -> Result<Arc<KeySet>, KeysUnavailable> {
        let issuer = &in_progress.0;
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
}

impl<T: HttpsTransport, C: Clock> FetchedKeySource<T, C> {
    /// Creates a source for the issuers of `settings`, with no keys yet. The transport is used
    /// only for the addresses `mode` permits (IDN-2.4).
    #[must_use]
    pub fn new(
        settings: &IdentitySettings,
        transport: T,
        clock: C,
        mode: InstallationTransport,
    ) -> Self {
        let issuers = settings
            .issuers()
            .iter()
            .map(|issuer| {
                let keys = IssuerKeys::new(
                    issuer.id().clone(),
                    KeyLocation::new(issuer.issuer(), issuer.jwks_uri()),
                    issuer.algorithms.clone(),
                );
                (issuer.id().clone(), Arc::new(keys))
            })
            .collect();
        Self {
            issuers,
            exchange: Arc::new(Exchange {
                transport,
                clock,
                mode,
            }),
        }
    }

    /// The keys `need` asks for, waiting on the calling thread for any exchange.
    fn keys_blocking(&self, issuer: &IssuerId, need: Need) -> Result<Arc<KeySet>, KeysUnavailable> {
        let keys = self.issuers.get(issuer).ok_or(KeysUnavailable)?;
        let mut cached = keys.lock();
        let clock = &self.exchange.clock;
        match cached.step(need, clock.now_monotonic()) {
            Step::Ready(found) => found,
            Step::WaitForRefresh => keys.after_refresh_blocking(cached, || clock.now_monotonic()),
            Step::Refresh(now) => {
                drop(cached);
                self.exchange
                    .refresh(RefreshInProgress(Arc::clone(keys)), now)
            }
        }
    }
}

impl<T: HttpsTransport + 'static, C: Clock + 'static> FetchedKeySource<T, C> {
    /// The keys `need` asks for. A request that waits for a refresh awaits its end without
    /// holding a thread; the one exchange of a refresh runs on a blocking thread (IDN-4.6).
    async fn keys_awaited(
        &self,
        issuer: &IssuerId,
        need: Need,
    ) -> Result<Arc<KeySet>, KeysUnavailable> {
        let keys = self.issuers.get(issuer).ok_or(KeysUnavailable)?;
        let clock = &self.exchange.clock;
        let (step, refresh_end) = {
            let mut cached = keys.lock();
            let step = cached.step(need, clock.now_monotonic());
            let refresh_end = matches!(step, Step::WaitForRefresh).then(|| keys.refresh_end());
            (step, refresh_end)
        };
        match step {
            Step::Ready(found) => found,
            Step::WaitForRefresh => {
                if let Some(refresh_end) = refresh_end {
                    refresh_end.await;
                }
                keys.lock().usable(clock.now_monotonic())
            }
            Step::Refresh(now) => {
                let in_progress = RefreshInProgress(Arc::clone(keys));
                let exchange = Arc::clone(&self.exchange);
                on_blocking_thread(move || exchange.refresh(in_progress, now))
                    .await
                    .unwrap_or(Err(KeysUnavailable))
            }
        }
    }
}

impl<T: HttpsTransport + 'static, C: Clock + 'static> KeySource for FetchedKeySource<T, C> {
    fn keys(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.keys_blocking(issuer, Need::Current)
    }

    fn keys_after_unknown_key(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.keys_blocking(issuer, Need::AfterUnknownKey)
    }

    fn keys_awaiting<'a>(
        &'a self,
        issuer: &'a IssuerId,
    ) -> PortFuture<'a, Result<Arc<KeySet>, KeysUnavailable>> {
        Box::pin(self.keys_awaited(issuer, Need::Current))
    }

    fn keys_after_unknown_key_awaiting<'a>(
        &'a self,
        issuer: &'a IssuerId,
    ) -> PortFuture<'a, Result<Arc<KeySet>, KeysUnavailable>> {
        Box::pin(self.keys_awaited(issuer, Need::AfterUnknownKey))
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
        let source = FetchedKeySource::new(&settings, Down, clock, InstallationTransport::Https);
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
