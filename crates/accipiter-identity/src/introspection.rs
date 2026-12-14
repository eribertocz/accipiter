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

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{Clock, IdentityRejection, IssuerId, UtcTimestamp};

use crate::configuration::{IdentitySettings, IssuerSettings};
use crate::fetching::{DevelopmentMode, HttpsTransport, post_form};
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
/// `kind = introspection` (OPS-5.4).
#[derive(Debug)]
pub struct Introspector<T, C> {
    endpoints: BTreeMap<IssuerId, Endpoint>,
    transport: T,
    clock: C,
    mode: DevelopmentMode,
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
        mode: DevelopmentMode,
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
            transport,
            clock,
            mode,
        }
    }

    /// Asks `endpoint` about `token`: `None` when it gives no answer.
    fn ask(&self, endpoint: &Endpoint, token: &str) -> Option<bool> {
        let authorization = endpoint.authorization.as_ref()?;
        let posted = form(authorization, token);
        let body = post_form(
            &self.transport,
            &self.clock,
            self.mode,
            &endpoint.address,
            &posted,
        )
        .ok()?;
        response::active(&body)
    }
}

impl<T: HttpsTransport, C: Clock> Introspection for Introspector<T, C> {
    fn check(
        &self,
        issuer: &IssuerSettings,
        token: &str,
        expires_at: UtcTimestamp,
        now: UtcTimestamp,
    ) -> Result<(), IdentityRejection> {
        if issuer.introspection.is_none() {
            return Ok(());
        }
        let Some(endpoint) = self.endpoints.get(issuer.id()) else {
            record_failure(issuer.id());
            return Err(IdentityRejection::IntrospectionUnavailable);
        };
        let key = token_key(token);
        let kept = endpoint.answers.answer(&key, now);
        let Some(active) = kept.or_else(|| self.ask(endpoint, token)) else {
            record_failure(issuer.id());
            return Err(IdentityRejection::IntrospectionUnavailable);
        };
        if kept.is_none() {
            endpoint.answers.keep(key, active, now, expires_at);
        }
        if active {
            Ok(())
        } else {
            Err(IdentityRejection::TokenInactive)
        }
    }
}
