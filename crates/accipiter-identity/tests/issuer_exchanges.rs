//! An exchange with an issuer holds only the requests that need it (IDN-4.6): a refresh of keys
//! in progress holds neither the tokens whose keys are in memory nor those of another issuer,
//! the requests that need the same refresh share one exchange, and an introspection does not
//! delay a request that needs none.

#![cfg(test)]

mod common;
mod introspection_endpoint;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use accipiter_identity::{
    Environment, FetchLimits, FetchedKeySource, FormPost, HttpsResponse, HttpsTransport,
    IdentitySettings, InstallationTransport, Introspector, JwtValidator, TransportFailure,
};
use accipiter_ports::{AccessToken, IdentityRejection, TestClock, TokenValidator};
use common::*;
use introspection_endpoint::{SharedClock, introspected_settings, secrets};
use serde_json::json;

/// The longest a request that needs no exchange may take in these tests: far less than an
/// exchange held open by the issuer.
const PROMPT: Duration = Duration::from_secs(2);

/// The longest the tests wait for a request held by the issuer.
const HELD: Duration = Duration::from_secs(10);

/// A door that stays closed until the test opens it.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    fn wait(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }
}

/// An issuer that counts its exchanges, tells the test when one starts, and answers each only
/// once the gate opens: `GET` with the key set `keys`, `POST` with `active = true`.
struct HeldIssuer {
    gate: Gate,
    exchanges: AtomicUsize,
    started: Mutex<mpsc::Sender<()>>,
    keys: Vec<u8>,
}

impl HeldIssuer {
    fn new(keys: &serde_json::Value) -> (Arc<Self>, mpsc::Receiver<()>) {
        let (sender, receiver) = mpsc::channel();
        let issuer = Arc::new(Self {
            gate: Gate::default(),
            exchanges: AtomicUsize::new(0),
            started: Mutex::new(sender),
            keys: serde_json::to_vec(keys).unwrap(),
        });
        (issuer, receiver)
    }

    fn hold(&self, body: Vec<u8>) -> HttpsResponse {
        self.exchanges.fetch_add(1, Ordering::SeqCst);
        let _ = self.started.lock().unwrap().send(());
        self.gate.wait();
        HttpsResponse::new(200, Some("max-age=600".to_owned()), body)
    }
}

/// Opens the gate of the issuer when the test ends, even by a failed assertion, so that the
/// runtime can stop its blocking threads.
struct OpenAtTheEnd(Arc<HeldIssuer>);

impl Drop for OpenAtTheEnd {
    fn drop(&mut self) {
        self.0.gate.open();
    }
}

struct Held(Arc<HeldIssuer>);

impl HttpsTransport for Held {
    fn get(&self, _: &str, _: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        Ok(self.0.hold(self.0.keys.clone()))
    }

    fn post_form(
        &self,
        _: &str,
        _: &FormPost,
        _: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure> {
        let active = serde_json::to_vec(&json!({"active": true})).unwrap();
        Ok(self.0.hold(active))
    }
}

/// Answers `GET` at once with the key set `keys`.
struct Prompt(Vec<u8>);

impl HttpsTransport for Prompt {
    fn get(&self, _: &str, _: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        Ok(HttpsResponse::new(
            200,
            Some("max-age=600".to_owned()),
            self.0.clone(),
        ))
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

/// Sends every `GET` to the held issuer until it is switched to answering at once.
struct Switched {
    held: Held,
    prompt: Prompt,
    holding: Arc<std::sync::atomic::AtomicBool>,
}

impl HttpsTransport for Switched {
    fn get(&self, address: &str, limits: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        if self.holding.load(Ordering::SeqCst) {
            self.held.get(address, limits)
        } else {
            self.prompt.get(address, limits)
        }
    }

    fn post_form(
        &self,
        address: &str,
        form: &FormPost,
        limits: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure> {
        self.held.post_form(address, form, limits)
    }
}

/// The company issuer and the partners, both with a declared `jwks_uri`.
fn settings_with_declared_keys() -> IdentitySettings {
    let text = CONFIGURATION
        .replacen(
            "max_scopes = [\"accipiter:discover\", \"accipiter:query\", \"accipiter:admin\"]\n",
            "max_scopes = [\"accipiter:discover\", \"accipiter:query\", \"accipiter:admin\"]\n\
             jwks_uri = \"https://keys.test.example/company\"\n",
            1,
        )
        .replacen(
            "expected_audience",
            "jwks_uri = \"https://keys.test.example/partners\"\nexpected_audience",
            1,
        );
    IdentitySettings::check(raw(&text), Environment::Test).unwrap()
}

/// Switches the issuers to holding every exchange.
struct Holding {
    holding: Arc<std::sync::atomic::AtomicBool>,
    clock: Arc<TestClock>,
}

impl Holding {
    /// From now on every exchange waits for the gate. The clock moves past the 30 seconds that
    /// separate two refreshes of one issuer (IDN-4.3), and the keys stay fresh (IDN-4.1).
    fn start(&self) {
        self.clock.advance(Duration::from_secs(31));
        self.holding.store(true, Ordering::SeqCst);
    }
}

type Validator = JwtValidator<FetchedKeySource<Switched, SharedClock>>;

/// A validator whose issuers answer at once until `holding` is set; from then on, every
/// exchange waits for the gate of the returned issuer, which serves `held_keys`.
fn validator_with_held_issuer(
    held_keys: &serde_json::Value,
) -> (Arc<Validator>, Arc<HeldIssuer>, mpsc::Receiver<()>, Holding) {
    let (issuer, started) = HeldIssuer::new(held_keys);
    let holding = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let keys = json!({"keys": [company_signer().jwk("ed-1"), partner_signer().jwk("partner-1")]});
    let transport = Switched {
        held: Held(Arc::clone(&issuer)),
        prompt: Prompt(serde_json::to_vec(&keys).unwrap()),
        holding: Arc::clone(&holding),
    };
    let clock = Arc::new(TestClock::new(at(NOW)));
    let advanced = Arc::clone(&clock);
    let settings = settings_with_declared_keys();
    let source = FetchedKeySource::new(
        &settings,
        transport,
        SharedClock(clock),
        InstallationTransport::Https,
    );
    let validator = Arc::new(JwtValidator::new(settings, source));
    (
        validator,
        issuer,
        started,
        Holding {
            holding,
            clock: advanced,
        },
    )
}

fn partner_token() -> String {
    let claims = claims_with(&json!({"iss": PARTNERS, "aud": PARTNERS_AUDIENCE}));
    token(&partner_signer(), &header("EdDSA", "partner-1"), &claims)
}

/// A company token signed with an unknown key `kid`: it makes the source refresh the keys of
/// the company (IDN-4.3).
fn unknown_key_token(kid: &str) -> String {
    token(&ed25519(9), &header("EdDSA", kid), &claims())
}

/// Validates `token` on a thread of its own; the result arrives on the returned channel.
fn validate_on_thread<V: TokenValidator + 'static>(
    validator: &Arc<V>,
    token: String,
) -> mpsc::Receiver<Result<String, IdentityRejection>> {
    let validator = Arc::clone(validator);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let validated = validator
            .validate(&AccessToken::new(token), None, at(NOW))
            .map(|validated| validated.identity.issuer_id.as_str().to_owned());
        let _ = sender.send(validated);
    });
    receiver
}

#[test]
fn idn_4_6_a_refresh_in_progress_does_not_hold_tokens_whose_keys_are_in_memory() {
    let (validator, issuer, started, holding) = validator_with_held_issuer(&json!({"keys": []}));
    let company = company_token(&claims());
    let partner = partner_token();
    for token in [&company, &partner] {
        assert!(
            validate_on_thread(&validator, token.clone())
                .recv()
                .unwrap()
                .is_ok()
        );
    }
    holding.start();
    let refreshing = validate_on_thread(&validator, unknown_key_token("unknown-1"));
    started.recv_timeout(HELD).unwrap();
    for (token, issuer_id) in [(company, "company"), (partner, "partners")] {
        let answered = validate_on_thread(&validator, token).recv_timeout(PROMPT);
        assert_eq!(answered, Ok(Ok(issuer_id.to_owned())));
    }
    issuer.gate.open();
    assert_eq!(
        refreshing.recv_timeout(HELD).unwrap(),
        Err(IdentityRejection::KeyUnknown)
    );
}

#[test]
fn idn_4_6_requests_that_need_the_same_refresh_wait_for_one_exchange() {
    let rotated = json!({"keys": [ed25519(9).jwk("rotated-1")]});
    let (validator, issuer, started, holding) = validator_with_held_issuer(&rotated);
    assert!(
        validate_on_thread(&validator, company_token(&claims()))
            .recv()
            .unwrap()
            .is_ok()
    );
    holding.start();
    let first = validate_on_thread(&validator, unknown_key_token("rotated-1"));
    started.recv_timeout(HELD).unwrap();
    let second = validate_on_thread(&validator, unknown_key_token("rotated-1"));
    assert!(
        second.recv_timeout(Duration::from_millis(200)).is_err(),
        "the second request waits for the refresh in progress"
    );
    issuer.gate.open();
    for waiting in [first, second] {
        assert_eq!(waiting.recv_timeout(HELD), Ok(Ok("company".to_owned())));
    }
    assert_eq!(issuer.exchanges.load(Ordering::SeqCst), 1);
}

/// A validator whose company issuer declares introspection, answered by the held issuer, and
/// whose partners declare none.
type IntrospectingValidator =
    JwtValidator<accipiter_identity::StaticKeySource, Introspector<Held, SharedClock>>;

fn introspecting_validator() -> (
    Arc<IntrospectingValidator>,
    Arc<HeldIssuer>,
    mpsc::Receiver<()>,
) {
    let (issuer, started) = HeldIssuer::new(&json!({"keys": []}));
    let settings = introspected_settings(0);
    let introspector = Introspector::new(
        &settings,
        &secrets(),
        Held(Arc::clone(&issuer)),
        SharedClock(Arc::new(TestClock::new(at(NOW)))),
        InstallationTransport::Https,
    );
    let validator = JwtValidator::new(settings, keys()).with_introspection(introspector);
    (Arc::new(validator), issuer, started)
}

/// A runtime with one asynchronous thread and two blocking threads: a request that held a
/// thread while it waits for an issuer would stop every other request.
fn small_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .max_blocking_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

/// Validates `token` in a task of `runtime`, as a door does; the issuer of the identity, or
/// the rejection, arrives on the returned channel.
fn validate_in_task<V: TokenValidator + 'static>(
    runtime: &tokio::runtime::Runtime,
    validator: &Arc<V>,
    token: String,
) -> mpsc::Receiver<Result<String, IdentityRejection>> {
    let validator = Arc::clone(validator);
    let (sender, receiver) = mpsc::channel();
    runtime.spawn(async move {
        let token = AccessToken::new(token);
        let validated = validator
            .validate_awaiting(&token, None, at(NOW))
            .await
            .map(|validated| validated.identity.issuer_id.as_str().to_owned());
        let _ = sender.send(validated);
    });
    receiver
}

#[test]
fn idn_4_6_a_thousand_requests_waiting_for_one_refresh_hold_no_thread() {
    let rotated = json!({"keys": [ed25519(9).jwk("rotated-1")]});
    let (validator, issuer, started, holding) = validator_with_held_issuer(&rotated);
    let runtime = small_runtime();
    let _opened_at_the_end = OpenAtTheEnd(Arc::clone(&issuer));
    let company = company_token(&claims());
    for (token, issuer_id) in [(company.clone(), "company"), (partner_token(), "partners")] {
        let first = validate_in_task(&runtime, &validator, token).recv_timeout(HELD);
        assert_eq!(first, Ok(Ok(issuer_id.to_owned())));
    }
    holding.start();
    let waiting: Vec<_> = (0..1000)
        .map(|_| validate_in_task(&runtime, &validator, unknown_key_token("rotated-1")))
        .collect();
    started.recv_timeout(HELD).unwrap();
    for (token, issuer_id) in [(company, "company"), (partner_token(), "partners")] {
        let answered = validate_in_task(&runtime, &validator, token).recv_timeout(PROMPT);
        assert_eq!(answered, Ok(Ok(issuer_id.to_owned())));
    }
    issuer.gate.open();
    for waited in waiting {
        assert_eq!(waited.recv_timeout(HELD), Ok(Ok("company".to_owned())));
    }
    assert_eq!(issuer.exchanges.load(Ordering::SeqCst), 1);
}

#[test]
fn idn_4_6_an_introspection_does_not_delay_a_request_that_needs_none() {
    let (validator, issuer, started) = introspecting_validator();
    let runtime = small_runtime();
    let _opened_at_the_end = OpenAtTheEnd(Arc::clone(&issuer));
    let introspected = validate_in_task(&runtime, &validator, company_token(&claims()));
    started.recv_timeout(HELD).unwrap();
    let unintrospected = validate_in_task(&runtime, &validator, partner_token());
    let answered = unintrospected.recv_timeout(PROMPT);
    issuer.gate.open();
    assert_eq!(
        answered,
        Ok(Ok("partners".to_owned())),
        "the request that needs no introspection is answered while the other waits"
    );
    assert_eq!(
        introspected.recv_timeout(HELD),
        Ok(Ok("company".to_owned()))
    );
    assert_eq!(issuer.exchanges.load(Ordering::SeqCst), 1);
}
