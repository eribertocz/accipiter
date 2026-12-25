//! An introspection endpoint simulated in memory, and a validator that calls it (IDN-9).

#![cfg(test)]
#![allow(
    dead_code,
    reason = "each test file uses only part of the shared helpers"
)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_identity::{
    ClientSecret, FetchLimits, FormPost, HttpsResponse, HttpsTransport, IdentitySettings,
    Introspector, JwtValidator, StaticKeySource, TransportFailure,
};
use accipiter_ports::{
    AccessToken, Clock, IdentityRejection, IssuerId, MonotonicInstant, TestClock, TokenValidator,
    UtcTimestamp, ValidatedIdentity,
};
use serde_json::json;

use super::common::{CONFIGURATION, NOW, TRANSPORT, address, at, issuer_id, keys, settings_of};

pub const ENDPOINT: &str = address(
    "https://login.test.example/realms/internal/introspect",
    "http://localhost:8445/realms/internal/introspect",
);

/// `Basic` and the base64 of `accipiter:s3cret`.
pub const AUTHORIZATION: &str = "Basic YWNjaXBpdGVyOnMzY3JldA==";

/// One request the endpoint received.
#[derive(Clone, Debug)]
pub struct Posted {
    pub address: String,
    pub authorization: String,
    pub body: String,
    pub limits: FetchLimits,
}

/// What the endpoint does with every request.
#[derive(Clone)]
pub enum Answer {
    /// The response, after the clock moved by the delay.
    After(Duration, HttpsResponse),
    /// No response.
    Fails(TransportFailure),
}

/// An introspection endpoint simulated in memory, which records every request.
pub struct FakeEndpoint {
    clock: Arc<TestClock>,
    answer: Mutex<Answer>,
    posted: Mutex<Vec<Posted>>,
}

impl FakeEndpoint {
    pub fn posted(&self) -> Vec<Posted> {
        self.posted.lock().unwrap().clone()
    }

    pub fn answer(&self, answer: Answer) {
        *self.answer.lock().unwrap() = answer;
    }
}

pub struct Transport(pub Arc<FakeEndpoint>);

impl HttpsTransport for Transport {
    fn get(&self, _: &str, _: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        Err(TransportFailure::Connection)
    }

    fn post_form(
        &self,
        address: &str,
        form: &FormPost,
        limits: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure> {
        self.0.posted.lock().unwrap().push(Posted {
            address: address.to_owned(),
            authorization: form.authorization().to_owned(),
            body: String::from_utf8(form.body().to_vec()).unwrap(),
            limits,
        });
        match self.0.answer.lock().unwrap().clone() {
            Answer::After(delay, response) => {
                self.0.clock.advance(delay);
                Ok(response)
            }
            Answer::Fails(failure) => Err(failure),
        }
    }
}

pub struct SharedClock(pub Arc<TestClock>);

impl Clock for SharedClock {
    fn now_utc(&self) -> UtcTimestamp {
        self.0.now_utc()
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        self.0.now_monotonic()
    }
}

pub fn json_answer(body: &serde_json::Value) -> Answer {
    let body = serde_json::to_vec(body).unwrap();
    Answer::After(Duration::ZERO, HttpsResponse::new(200, None, body))
}

/// The company issuer declares introspection, with `cache_seconds`; the partners do not.
pub fn introspected_settings(cache_seconds: u64) -> IdentitySettings {
    let text = CONFIGURATION.replacen(
        "\n[[identity.issuers]]\nid = \"partners\"",
        &format!(
            "\n[identity.issuers.introspection]\nclient_id = \"accipiter\"\n\
             endpoint = \"{ENDPOINT}\"\nclient_secret = \"secret:company_introspection\"\n\
             cache_seconds = {cache_seconds}\n\n[[identity.issuers]]\nid = \"partners\""
        ),
        1,
    );
    settings_of(&text)
}

pub type Validator = JwtValidator<StaticKeySource, Introspector<Transport, SharedClock>>;

/// A validator with the endpoint, which answers `active = true` until told otherwise.
pub fn introspecting(
    cache_seconds: u64,
    secrets: &BTreeMap<IssuerId, ClientSecret>,
) -> (Validator, Arc<FakeEndpoint>) {
    let clock = Arc::new(TestClock::new(at(NOW)));
    let endpoint = Arc::new(FakeEndpoint {
        clock: Arc::clone(&clock),
        answer: Mutex::new(json_answer(&json!({"active": true}))),
        posted: Mutex::new(Vec::new()),
    });
    let settings = introspected_settings(cache_seconds);
    let introspector = Introspector::new(
        &settings,
        secrets,
        Transport(Arc::clone(&endpoint)),
        SharedClock(clock),
        TRANSPORT,
    );
    let validator = JwtValidator::new(settings, keys()).with_introspection(introspector);
    (validator, endpoint)
}

pub fn secrets() -> BTreeMap<IssuerId, ClientSecret> {
    BTreeMap::from([(issuer_id("company"), ClientSecret::new("s3cret".to_owned()))])
}

pub fn with_endpoint(cache_seconds: u64) -> (Validator, Arc<FakeEndpoint>) {
    introspecting(cache_seconds, &secrets())
}

pub fn check_at(
    validator: &Validator,
    token: &str,
    seconds: i64,
) -> Result<ValidatedIdentity, IdentityRejection> {
    validator.validate(&AccessToken::new(token.to_owned()), None, at(seconds))
}

pub fn check(validator: &Validator, token: &str) -> Result<ValidatedIdentity, IdentityRejection> {
    check_at(validator, token, NOW)
}
