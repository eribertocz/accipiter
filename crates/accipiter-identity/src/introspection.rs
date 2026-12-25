//! Checking with the issuer that a token is still active: token introspection (RFC 7662,
//! IDN-9).
//!
//! The validator asks an [`Introspection`] once every check of IDN-3 has passed, and before it
//! builds the identity (IDN-9.5). [`Introspector`] calls the introspection endpoint of each
//! issuer that declares one; [`NoIntrospection`] calls none.

mod cache;
mod request;
mod response;

pub use request::ClientSecret;

use std::collections::BTreeMap;
use std::sync::Arc;

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{Clock, IdentityRejection, IssuerId, PortFuture, UtcTimestamp};

use crate::configuration::{IdentitySettings, IssuerSettings};
use crate::fetching::{FormPost, HttpsTransport, on_blocking_thread, post_form};
use crate::installation_transport::InstallationTransport;
use cache::{AnswerCache, token_key};
use request::{BasicAuthorization, form};

/// Asks whether a token that passed the checks of IDN-3 is still active (IDN-9.1).
pub trait Introspection: Send + Sync {
    /// Checks `token` of `issuer`, whose `exp` is `expires_at`, at `now`.
    ///
    /// # Errors
    ///
    /// `ACC_IDN_TOKEN_INACTIVE` when the issuer answers that the token is not `active = true`
    /// (IDN-9.1), and `ACC_IDN_INTROSPECTION_UNAVAILABLE` when it gives no answer (IDN-9.3).
    fn check(
        &self,
        issuer: &IssuerSettings,
        token: &str,
        expires_at: UtcTimestamp,
        now: UtcTimestamp,
    ) -> Result<(), IdentityRejection>;

    /// [`Introspection::check`], for a caller that serves other requests at the same time: the
    /// exchange with the issuer is awaited without holding a thread (IDN-4.6). By default it
    /// runs [`Introspection::check`], which suits an introspection that calls no issuer.
    ///
    /// # Errors
    ///
    /// As [`Introspection::check`].
    fn check_awaiting<'a>(
        &'a self,
        issuer: &'a IssuerSettings,
        token: &'a str,
        expires_at: UtcTimestamp,
        now: UtcTimestamp,
    ) -> PortFuture<'a, Result<(), IdentityRejection>> {
        Box::pin(std::future::ready(
            self.check(issuer, token, expires_at, now),
        ))
    }
}

/// Calls no introspection endpoint: the token is checked by IDN-3 alone, as the permission
/// simulator checks it. `serve` uses [`Introspector`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoIntrospection;

impl Introspection for NoIntrospection {
    fn check(
        &self,
        _issuer: &IssuerSettings,
        _token: &str,
        _expires_at: UtcTimestamp,
        _now: UtcTimestamp,
    ) -> Result<(), IdentityRejection> {
        Ok(())
    }
}

/// The introspection endpoint of one issuer, with its credentials and its answers.
#[derive(Debug)]
struct Endpoint {
    address: String,
    authorization: Option<BasicAuthorization>,
    answers: AnswerCache,
}

/// Calls the introspection endpoint of every issuer that declares `introspection` (IDN-9).
///
/// The request is an HTTPS `POST` of the form fields `token` and
/// `token_type_hint=access_token`, authenticated with HTTP Basic, under the limits of IDN-4.4.
/// An answer is kept in memory for `cache_seconds`, never past the `exp` of the token, keyed by
/// the SHA-256 of the token (IDN-9.2, IDN-9.5). Every time comes from the injected clock
/// (ENG-4.2). A failure is counted in `accipiter_issuer_failures_total` with
/// `kind = introspection` (OPS-5.4). Through [`Introspection::check_awaiting`], the exchange
/// runs on a blocking thread and the request awaits it without holding a thread (IDN-4.6).
#[derive(Debug)]
pub struct Introspector<T, C> {
    endpoints: BTreeMap<IssuerId, Endpoint>,
    exchange: Arc<Exchange<T, C>>,
}

/// How the introspector talks to the issuers: the transport, the clock and the mode.
#[derive(Debug)]
struct Exchange<T, C> {
    transport: T,
    clock: C,
    mode: InstallationTransport,
}

impl<T: HttpsTransport, C: Clock> Exchange<T, C> {
    /// Posts `posted` to `address`: whether the token is active, `None` when there is no answer.
    fn ask(&self, address: &str, posted: &FormPost) -> Option<bool> {
        let body = post_form(&self.transport, &self.clock, self.mode, address, posted).ok()?;
        response::active(&body)
    }
}

/// Records a failed introspection of a token of `issuer` as the metric
/// `accipiter_issuer_failures_total` of OPS-5.4, through the `tracing` facade, as a failed
/// refresh of keys is recorded. It carries the issuer identifier and nothing of the exchange.
fn record_failure(issuer: &IssuerId) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_issuer_failures_total",
        issuer = issuer.as_str(),
        kind = "introspection",
        value = 1_u64
    );
}

/// What a check does after the answers kept in memory.
enum Lookup<'a> {
    /// The issuer declares no introspection, or the answer is known.
    Decided(Result<(), IdentityRejection>),
    /// The endpoint must be asked with this form.
    Ask(&'a Endpoint, FormPost),
}

/// The result of `active`, the answer for `token` (IDN-9.1); `None`, no answer (IDN-9.3).
fn verdict(issuer: &IssuerId, active: Option<bool>) -> Result<(), IdentityRejection> {
    match active {
        Some(true) => Ok(()),
        Some(false) => Err(IdentityRejection::TokenInactive),
        None => {
            record_failure(issuer);
            Err(IdentityRejection::IntrospectionUnavailable)
        }
    }
}

impl<T: HttpsTransport, C: Clock> Introspector<T, C> {
    /// Creates an introspector for the issuers of `settings` that declare `introspection`, with
    /// the client secret of each in `secrets`, read from the secrets store by the program
    /// (OPS-4.1a). An issuer without its secret never gets an answer (IDN-9.3). The transport is
    /// used only for the addresses `mode` permits (IDN-9.5).
    #[must_use]
    pub fn new(
        settings: &IdentitySettings,
        secrets: &BTreeMap<IssuerId, ClientSecret>,
        transport: T,
        clock: C,
        mode: InstallationTransport,
    ) -> Self {
        let endpoints = settings
            .issuers()
            .iter()
            .filter_map(|issuer| {
                let declared = issuer.introspection.as_ref()?;
                let endpoint = Endpoint {
                    address: declared.endpoint.clone(),
                    authorization: secrets
                        .get(issuer.id())
                        .map(|secret| BasicAuthorization::new(&declared.client_id, secret)),
                    answers: AnswerCache::new(declared.cache_seconds),
                };
                Some((issuer.id().clone(), endpoint))
            })
            .collect();
        Self {
            endpoints,
            exchange: Arc::new(Exchange {
                transport,
                clock,
                mode,
            }),
        }
    }

    /// What checking `token` of `issuer` at `now` needs: nothing more, or a call.
    fn look_up(&self, issuer: &IssuerSettings, token: &str, now: UtcTimestamp) -> Lookup<'_> {
        if issuer.introspection.is_none() {
            return Lookup::Decided(Ok(()));
        }
        let Some(endpoint) = self.endpoints.get(issuer.id()) else {
            return Lookup::Decided(verdict(issuer.id(), None));
        };
        if let Some(active) = endpoint.answers.answer(&token_key(token), now) {
            return Lookup::Decided(verdict(issuer.id(), Some(active)));
        }
        match &endpoint.authorization {
            Some(authorization) => Lookup::Ask(endpoint, form(authorization, token)),
            None => Lookup::Decided(verdict(issuer.id(), None)),
        }
    }

    /// Keeps the answer `active` of `endpoint` for `token` and gives its result.
    fn conclude(
        issuer: &IssuerSettings,
        endpoint: &Endpoint,
        token: &str,
        active: Option<bool>,
        expires_at: UtcTimestamp,
        now: UtcTimestamp,
    ) -> Result<(), IdentityRejection> {
        if let Some(active) = active {
            endpoint
                .answers
                .keep(token_key(token), active, now, expires_at);
        }
        verdict(issuer.id(), active)
    }
}

impl<T: HttpsTransport + 'static, C: Clock + 'static> Introspection for Introspector<T, C> {
    fn check(
        &self,
        issuer: &IssuerSettings,
        token: &str,
        expires_at: UtcTimestamp,
        now: UtcTimestamp,
    ) -> Result<(), IdentityRejection> {
        match self.look_up(issuer, token, now) {
            Lookup::Decided(result) => result,
            Lookup::Ask(endpoint, posted) => {
                let active = self.exchange.ask(&endpoint.address, &posted);
                Self::conclude(issuer, endpoint, token, active, expires_at, now)
            }
        }
    }

    fn check_awaiting<'a>(
        &'a self,
        issuer: &'a IssuerSettings,
        token: &'a str,
        expires_at: UtcTimestamp,
        now: UtcTimestamp,
    ) -> PortFuture<'a, Result<(), IdentityRejection>> {
        Box::pin(async move {
            match self.look_up(issuer, token, now) {
                Lookup::Decided(result) => result,
                Lookup::Ask(endpoint, posted) => {
                    let exchange = Arc::clone(&self.exchange);
                    let address = endpoint.address.clone();
                    let active = on_blocking_thread(move || exchange.ask(&address, &posted))
                        .await
                        .flatten();
                    Self::conclude(issuer, endpoint, token, active, expires_at, now)
                }
            }
        })
    }
}
