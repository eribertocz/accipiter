//! Discovery, fetching and caching of issuer keys (IDN-2.4, IDN-4), on an issuer simulated in
//! memory and the test clock.

#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_identity::{
    Environment, FetchLimits, FetchedKeySource, FormPost, HttpsResponse, HttpsTransport,
    InstallationTransport, JwtValidator, TransportFailure,
};
use accipiter_ports::{
    AccessToken, Clock, IdentityRejection, MonotonicInstant, TestClock, TokenValidator,
    UtcTimestamp,
};
use common::*;
use serde_json::{Value, json};

const ISSUER: &str = COMPANY;
const DISCOVERY: &str = address(
    "https://login.test.example/realms/internal/.well-known/openid-configuration",
    "http://localhost:8445/realms/internal/.well-known/openid-configuration",
);
const AUTHORIZATION_SERVER: &str = address(
    "https://login.test.example/realms/internal/.well-known/oauth-authorization-server",
    "http://localhost:8445/realms/internal/.well-known/oauth-authorization-server",
);
const CERTS: &str = address(
    "https://login.test.example/realms/internal/certs",
    "http://localhost:8445/realms/internal/certs",
);
const DECLARED_CERTS: &str = "https://keys.test.example/partners/certs";

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// One configured answer of the simulated issuer.
#[derive(Clone)]
enum Answer {
    /// The response, after the clock moved by the delay.
    After(Duration, HttpsResponse),
    /// No answer at all.
    Down,
}

/// An issuer simulated in memory: it answers by address and records every request.
struct FakeIssuer {
    clock: Arc<TestClock>,
    answers: Mutex<BTreeMap<String, Answer>>,
    requests: Mutex<Vec<String>>,
    limits: Mutex<Vec<FetchLimits>>,
}

impl FakeIssuer {
    fn new(clock: &Arc<TestClock>) -> Arc<Self> {
        Arc::new(Self {
            clock: Arc::clone(clock),
            answers: Mutex::new(BTreeMap::new()),
            requests: Mutex::new(Vec::new()),
            limits: Mutex::new(Vec::new()),
        })
    }

    fn answer(&self, address: &str, answer: Answer) {
        self.answers
            .lock()
            .unwrap()
            .insert(address.to_owned(), answer);
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    fn count(&self, address: &str) -> usize {
        self.requests()
            .iter()
            .filter(|seen| *seen == address)
            .count()
    }
}

struct Transport(Arc<FakeIssuer>);

impl HttpsTransport for Transport {
    fn get(&self, address: &str, limits: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        self.0.requests.lock().unwrap().push(address.to_owned());
        self.0.limits.lock().unwrap().push(limits);
        let answer = self.0.answers.lock().unwrap().get(address).cloned();
        match answer {
            Some(Answer::After(delay, response)) => {
                self.0.clock.advance(delay);
                Ok(response)
            }
            Some(Answer::Down) | None => Err(TransportFailure::Connection),
        }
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

struct SharedClock(Arc<TestClock>);

impl Clock for SharedClock {
    fn now_utc(&self) -> UtcTimestamp {
        self.0.now_utc()
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        self.0.now_monotonic()
    }
}

fn ok(cache_control: Option<&str>, body: &Value) -> Answer {
    let body = serde_json::to_vec(body).unwrap();
    Answer::After(
        Duration::ZERO,
        HttpsResponse::new(200, cache_control.map(str::to_owned), body),
    )
}

fn discovery(jwks_uri: &str) -> Answer {
    ok(None, &json!({"issuer": ISSUER, "jwks_uri": jwks_uri}))
}

fn company_keys(cache_control: Option<&str>) -> Answer {
    ok(
        cache_control,
        &json!({"keys": [company_signer().jwk("ed-1")]}),
    )
}

/// The issuer `company`, by discovery, and `partners`, by a declared `jwks_uri`.
fn configuration(partner_keys: &str) -> String {
    format!(
        r#"
[identity]
resource = "{RESOURCE}"

[[identity.issuers]]
id = "company"
issuer = "{ISSUER}"
user_type = "internal"
lane = "screen"
advertise = true
max_scopes = ["accipiter:query"]

[[identity.issuers]]
id = "partners"
issuer = "{PARTNERS}"
user_type = "external"
lane = "external"
advertise = false
algorithms = ["EdDSA"]
max_scopes = ["accipiter:query"]
jwks_uri = "{partner_keys}"
expected_audience = "{PARTNERS_AUDIENCE}"
"#
    )
}

struct World {
    clock: Arc<TestClock>,
    issuer: Arc<FakeIssuer>,
    validator: JwtValidator<FetchedKeySource<Transport, SharedClock>>,
}

impl World {
    fn new(partner_keys: &str, mode: InstallationTransport) -> Self {
        let clock = Arc::new(TestClock::new(at(NOW)));
        let issuer = FakeIssuer::new(&clock);
        // An HTTP address is refused by the configuration outside development mode (IDN-2.4);
        // the key source must refuse it on its own too, so the configuration allows it here.
        let mut text = configuration(partner_keys);
        if partner_keys.starts_with("http://") {
            text = text.replacen("[identity]\n", "[identity]\ndev_issuer = true\n", 1);
        }
        let settings = checked(raw(&text), Environment::Test).unwrap();
        let source = FetchedKeySource::new(
            &settings,
            Transport(Arc::clone(&issuer)),
            SharedClock(Arc::clone(&clock)),
            mode,
        );
        Self {
            clock,
            issuer,
            validator: JwtValidator::new(settings, source),
        }
    }

    fn production() -> Self {
        Self::new(DECLARED_CERTS, TRANSPORT)
    }

    fn validate(&self, token: &str) -> Result<(), IdentityRejection> {
        let token = AccessToken::new(token.to_owned());
        self.validator
            .validate(&token, None, self.clock.now_utc())
            .map(|_| ())
    }
}

/// Claims of `issuer` valid for 30 days, so that the tests can move the clock by hours.
fn lasting_claims(issuer: &str, audience: &str) -> Value {
    claims_with(&json!({"iss": issuer, "aud": audience, "exp": NOW + 30 * 86_400, "iat": null}))
}

fn company_token_with_kid(kid: &str) -> String {
    let claims = lasting_claims(ISSUER, RESOURCE);
    token(&company_signer(), &header("EdDSA", kid), &claims)
}

fn valid_company_token() -> String {
    company_token_with_kid("ed-1")
}

fn partner_token(signer: &Signer, kid: &str) -> String {
    let claims = lasting_claims(PARTNERS, PARTNERS_AUDIENCE);
    token(signer, &header("EdDSA", kid), &claims)
}

#[test]
fn idn_2_4_keys_are_read_from_the_discovery_document_and_then_its_jwks_uri() {
    let world = World::production();
    world.issuer.answer(DISCOVERY, discovery(CERTS));
    world.issuer.answer(CERTS, company_keys(None));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    assert_eq!(world.issuer.requests(), [DISCOVERY, CERTS]);
}

#[test]
fn idn_2_4_the_rfc_8414_document_is_read_when_openid_discovery_fails() {
    let world = World::production();
    let missing = HttpsResponse::new(404, None, Vec::new());
    world
        .issuer
        .answer(DISCOVERY, Answer::After(Duration::ZERO, missing));
    world.issuer.answer(AUTHORIZATION_SERVER, discovery(CERTS));
    world.issuer.answer(CERTS, company_keys(None));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    assert_eq!(
        world.issuer.requests(),
        [DISCOVERY, AUTHORIZATION_SERVER, CERTS]
    );
}

#[test]
fn idn_2_4_a_declared_jwks_uri_is_read_without_discovery() {
    let world = World::production();
    let keys = json!({"keys": [partner_signer().jwk("partner-1")]});
    world.issuer.answer(DECLARED_CERTS, ok(None, &keys));
    assert_eq!(
        world.validate(&partner_token(&partner_signer(), "partner-1")),
        Ok(())
    );
    assert_eq!(world.issuer.requests(), [DECLARED_CERTS]);
}

#[test]
fn idn_2_4_an_http_address_is_refused_outside_development_mode() {
    let insecure = "http://keys.test.example/partners/certs";
    let keys = json!({"keys": [partner_signer().jwk("partner-1")]});
    let token = partner_token(&partner_signer(), "partner-1");

    let production = World::new(insecure, TRANSPORT);
    production.issuer.answer(insecure, ok(None, &keys));
    assert_eq!(
        production.validate(&token),
        Err(IdentityRejection::KeysUnavailable)
    );
    assert_eq!(production.issuer.requests(), Vec::<String>::new());

    let development = World::new(insecure, InstallationTransport::Development);
    development.issuer.answer(insecure, ok(None, &keys));
    assert_eq!(development.validate(&token), Ok(()));
}

#[test]
fn idn_2_4_an_http_jwks_uri_in_the_discovery_document_is_refused() {
    let world = World::production();
    let insecure = "http://login.test.example/realms/internal/certs";
    world.issuer.answer(DISCOVERY, discovery(insecure));
    world.issuer.answer(insecure, company_keys(None));
    assert_eq!(
        world.validate(&valid_company_token()),
        Err(IdentityRejection::KeysUnavailable)
    );
    assert_eq!(world.issuer.count(insecure), 0);
}

/// The instants, after the first fetch, at which the keys are fetched again, for a response
/// with `cache_control`, watched minute by minute for 25 hours.
fn refreshes(cache_control: Option<&str>) -> Vec<u64> {
    let world = World::production();
    world.issuer.answer(DISCOVERY, discovery(CERTS));
    world.issuer.answer(CERTS, company_keys(cache_control));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    let mut seen = Vec::new();
    for minute in 1..=25 * 60 {
        world.clock.advance(MINUTE);
        let before = world.issuer.count(CERTS);
        assert_eq!(world.validate(&valid_company_token()), Ok(()));
        if world.issuer.count(CERTS) > before {
            seen.push(minute);
        }
    }
    seen
}

#[test]
fn idn_4_1_cache_control_max_age_sets_the_refresh_within_5_minutes_and_24_hours() {
    let every = |step: u64| (1..).map(move |n| n * step).take_while(|m| *m <= 25 * 60);
    assert_eq!(
        refreshes(Some("public, max-age=600")),
        every(10).collect::<Vec<_>>()
    );
    assert_eq!(refreshes(Some("max-age=10")), every(5).collect::<Vec<_>>());
    assert_eq!(
        refreshes(Some("max-age=200000")),
        every(24 * 60).collect::<Vec<_>>()
    );
    assert_eq!(refreshes(None), every(5).collect::<Vec<_>>());
    assert_eq!(refreshes(Some("no-store")), every(5).collect::<Vec<_>>());
}

#[test]
fn idn_4_1_the_keys_are_kept_in_memory_until_they_are_due() {
    let world = World::production();
    world.issuer.answer(DISCOVERY, discovery(CERTS));
    world
        .issuer
        .answer(CERTS, company_keys(Some("max-age=3600")));
    for _ in 0..100 {
        assert_eq!(world.validate(&valid_company_token()), Ok(()));
    }
    world.clock.advance(Duration::from_secs(3599));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    assert_eq!(world.issuer.count(CERTS), 1);
}

fn world_with_keys_then_down() -> World {
    let world = World::production();
    world.issuer.answer(DISCOVERY, discovery(CERTS));
    world
        .issuer
        .answer(CERTS, company_keys(Some("max-age=300")));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    world.issuer.answer(DISCOVERY, Answer::Down);
    world.issuer.answer(AUTHORIZATION_SERVER, Answer::Down);
    world.issuer.answer(CERTS, Answer::Down);
    world
}

#[test]
fn idn_4_2_row_30_an_issuer_that_does_not_answer_with_stored_keys_still_valid() {
    let world = world_with_keys_then_down();
    world.clock.advance(HOUR);
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    world.clock.advance(22 * HOUR);
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    assert!(world.issuer.count(DISCOVERY) > 1);
}

#[test]
fn idn_4_2_row_31_an_issuer_that_does_not_answer_with_stored_keys_expired() {
    let world = world_with_keys_then_down();
    world.clock.advance(24 * HOUR + Duration::from_secs(1));
    assert_eq!(
        world.validate(&valid_company_token()),
        Err(IdentityRejection::KeysUnavailable)
    );
    assert_eq!(
        world.validate(&company_token_with_kid("ed-2")),
        Err(IdentityRejection::KeysUnavailable)
    );
}

#[test]
fn idn_4_2_after_a_failed_refresh_the_next_attempt_waits_30_seconds() {
    let world = world_with_keys_then_down();
    world.clock.advance(Duration::from_secs(300));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    assert_eq!(world.issuer.count(DISCOVERY), 2);
    for _ in 0..1000 {
        world.clock.advance(Duration::from_millis(29));
        assert_eq!(world.validate(&valid_company_token()), Ok(()));
    }
    assert_eq!(world.issuer.count(DISCOVERY), 2);
    world.clock.advance(Duration::from_secs(1));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    assert_eq!(world.issuer.count(DISCOVERY), 3);
}

#[test]
fn idn_4_2_a_first_fetch_that_fails_is_retried_after_30_seconds() {
    let world = World::production();
    for _ in 0..100 {
        assert_eq!(
            world.validate(&valid_company_token()),
            Err(IdentityRejection::KeysUnavailable)
        );
    }
    assert_eq!(world.issuer.count(DISCOVERY), 1);
    world.issuer.answer(DISCOVERY, discovery(CERTS));
    world.issuer.answer(CERTS, company_keys(None));
    world.clock.advance(Duration::from_secs(30));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    assert_eq!(world.issuer.count(DISCOVERY), 2);
}

#[test]
fn idn_4_2_an_issuer_never_reached_rejects_every_token() {
    let world = World::production();
    assert_eq!(
        world.validate(&valid_company_token()),
        Err(IdentityRejection::KeysUnavailable)
    );
}

#[test]
fn idn_4_3_row_9_a_thousand_unknown_kids_cause_at_most_one_refresh_in_30_seconds() {
    let world = World::production();
    world.issuer.answer(DISCOVERY, discovery(CERTS));
    world
        .issuer
        .answer(CERTS, company_keys(Some("max-age=3600")));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    world.clock.advance(MINUTE);
    for index in 0..1000 {
        let forged = company_token_with_kid(&format!("forged-{index}"));
        assert_eq!(world.validate(&forged), Err(IdentityRejection::KeyUnknown));
        world.clock.advance(Duration::from_millis(29));
    }
    assert_eq!(world.issuer.count(CERTS), 2);
    world.clock.advance(Duration::from_secs(1));
    let forged = company_token_with_kid("forged-again");
    assert_eq!(world.validate(&forged), Err(IdentityRejection::KeyUnknown));
    assert_eq!(world.issuer.count(CERTS), 3);
}

#[test]
fn idn_4_3_a_new_key_is_found_by_the_refresh_on_an_unknown_kid() {
    let world = World::production();
    world.issuer.answer(DISCOVERY, discovery(CERTS));
    world
        .issuer
        .answer(CERTS, company_keys(Some("max-age=3600")));
    assert_eq!(world.validate(&valid_company_token()), Ok(()));
    let rotated = json!({"keys": [company_signer().jwk("ed-1"), company_signer().jwk("ed-2")]});
    world
        .issuer
        .answer(CERTS, ok(Some("max-age=3600"), &rotated));
    assert_eq!(
        world.validate(&company_token_with_kid("ed-2")),
        Err(IdentityRejection::KeyUnknown)
    );
    world.clock.advance(Duration::from_secs(30));
    assert_eq!(world.validate(&company_token_with_kid("ed-2")), Ok(()));
}

fn partner_world(answer: Answer) -> World {
    let world = World::production();
    world.issuer.answer(DECLARED_CERTS, answer);
    world
}

fn partner_keys_document() -> Vec<u8> {
    serde_json::to_vec(&json!({"keys": [partner_signer().jwk("partner-1")]})).unwrap()
}

#[test]
fn idn_4_4_a_slow_response_is_refused() {
    let token = partner_token(&partner_signer(), "partner-1");
    let response = HttpsResponse::new(200, None, partner_keys_document());
    let slow = partner_world(Answer::After(Duration::from_millis(5001), response.clone()));
    assert_eq!(
        slow.validate(&token),
        Err(IdentityRejection::KeysUnavailable)
    );
    let in_time = partner_world(Answer::After(Duration::from_secs(5), response));
    assert_eq!(in_time.validate(&token), Ok(()));
    let limits = in_time.issuer.limits.lock().unwrap().clone();
    assert_eq!(
        limits,
        [FetchLimits {
            total_time: Duration::from_secs(5),
            maximum_body_bytes: 1024 * 1024,
        }]
    );
}

#[test]
fn idn_4_4_a_response_over_1_mib_is_refused() {
    let token = partner_token(&partner_signer(), "partner-1");
    let mut document = partner_keys_document();
    document.pop();
    let padding = 1024 * 1024 - document.len() - 1;
    let mut at_limit = document.clone();
    at_limit.extend(std::iter::repeat_n(b' ', padding));
    at_limit.push(b'}');
    assert_eq!(at_limit.len(), 1024 * 1024);
    let mut over = at_limit.clone();
    over.insert(over.len() - 1, b' ');
    let answer = |body| Answer::After(Duration::ZERO, HttpsResponse::new(200, None, body));
    assert_eq!(partner_world(answer(at_limit)).validate(&token), Ok(()));
    assert_eq!(
        partner_world(answer(over)).validate(&token),
        Err(IdentityRejection::KeysUnavailable)
    );
    let refused = partner_world(Answer::Down);
    assert_eq!(
        refused.validate(&token),
        Err(IdentityRejection::KeysUnavailable)
    );
}

#[test]
fn idn_4_4_a_redirect_is_refused() {
    for status in [301, 302, 303, 307, 308] {
        let redirect = HttpsResponse::new(status, None, partner_keys_document());
        let world = partner_world(Answer::After(Duration::ZERO, redirect));
        let token = partner_token(&partner_signer(), "partner-1");
        assert_eq!(
            world.validate(&token),
            Err(IdentityRejection::KeysUnavailable)
        );
        assert_eq!(world.issuer.requests(), [DECLARED_CERTS]);
    }
}

#[test]
fn idn_4_5_an_encryption_key_and_a_key_of_the_wrong_type_are_ignored() {
    let encryption = ed25519(7);
    let mut encryption_jwk = encryption.jwk("enc-1");
    encryption_jwk["use"] = json!("enc");
    let mut signing_jwk = partner_signer().jwk("partner-1");
    signing_jwk["use"] = json!("sig");
    let keys = json!({"keys": [encryption_jwk, es256().jwk("ec-1"), signing_jwk]});
    let world = partner_world(ok(None, &keys));
    assert_eq!(
        world.validate(&partner_token(&partner_signer(), "partner-1")),
        Ok(())
    );
    assert_eq!(
        world.validate(&partner_token(&encryption, "enc-1")),
        Err(IdentityRejection::KeyUnknown)
    );
    assert_eq!(
        world.validate(&partner_token(es256(), "ec-1")),
        Err(IdentityRejection::KeyUnknown)
    );
}
