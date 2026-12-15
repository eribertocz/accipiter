//! The first stage of the request path, with test implementations of the interfaces.

#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_core::{
    AccessToken, AuthenticationFailure, Components, DroppedScope, EventSink, Identity,
    IdentityRecord, IdentityRejection, IssuerId, Lane, PresentedToken, ProofContext, RequestPath,
    Scope, SecurityEvent, SeededRandomness, Subject, TestClock, TokenScheme, TokenValidator,
    UserType, UtcTimestamp, ValidatedIdentity,
};

const ORIGIN: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
const VALID: &str = "valid-token";
const ABOVE_CEILING: &str = "token-above-ceiling";
/// A token with `cnf`: valid only with a proof context (IDN-10.4).
const BOUND: &str = "token-with-cnf";
/// A token of an issuer without `DPoP`, presented with the `DPoP` scheme.
const DPOP_WITHOUT_DPOP: &str = "dpop-scheme-without-dpop";

/// Accepts [`VALID`] and [`ABOVE_CEILING`], and [`BOUND`] with a proof context; rejects every
/// other token by signature.
struct TestValidator;

impl TokenValidator for TestValidator {
    fn validate(
        &self,
        token: &AccessToken,
        proof: Option<&ProofContext>,
        _now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        let events = match token.expose() {
            VALID => Vec::new(),
            BOUND if proof.is_some() => Vec::new(),
            BOUND => return Err(IdentityRejection::SenderProofInvalid),
            DPOP_WITHOUT_DPOP => return Err(IdentityRejection::TokenMissing),
            ABOVE_CEILING => vec![SecurityEvent::ScopeAboveCeiling(DroppedScope::Foreign)],
            _ => return Err(IdentityRejection::SignatureInvalid),
        };
        Ok(ValidatedIdentity {
            identity: identity(&[Scope::Query]),
            events,
        })
    }
}

#[derive(Default)]
struct Recorded(Mutex<Vec<IdentityRecord>>);

impl EventSink for Recorded {
    fn record(&self, record: &IdentityRecord) {
        self.0.lock().unwrap().push(record.clone());
    }
}

impl Recorded {
    fn codes(&self) -> Vec<&'static str> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|record| record.code)
            .collect()
    }
}

fn identity(scopes: &[Scope]) -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("alice".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: scopes.iter().copied().collect(),
        roles: BTreeSet::new(),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(0),
    }
}

struct Fixture {
    path: RequestPath,
    clock: Arc<TestClock>,
    events: Arc<Recorded>,
}

fn fixture() -> Fixture {
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(
        1_800_000_000_000_000_000,
    )));
    let events = Arc::new(Recorded::default());
    let path = RequestPath::new(Components {
        clock: clock.clone(),
        randomness: Arc::new(SeededRandomness::new(4)),
        validator: Arc::new(TestValidator),
        events: events.clone(),
        development: None,
    });
    Fixture {
        path,
        clock,
        events,
    }
}

fn header(text: &str) -> PresentedToken {
    PresentedToken::Header {
        token: AccessToken::new(text.to_owned()),
        proof: None,
    }
}

fn header_with_proof(text: &str) -> PresentedToken {
    PresentedToken::Header {
        token: AccessToken::new(text.to_owned()),
        proof: Some(ProofContext::new(
            TokenScheme::Dpop,
            vec!["proof".to_owned()],
            "POST".to_owned(),
            "https://accipiter.test.example/v1/query".to_owned(),
        )),
    }
}

/// Runs [`RequestPath::authenticate`] to its end on a current-thread runtime.
trait AuthenticateNow {
    fn authenticate_now(
        &self,
        request_id: &accipiter_core::RequestId,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure>;
}

impl AuthenticateNow for RequestPath {
    fn authenticate_now(
        &self,
        request_id: &accipiter_core::RequestId,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(self.authenticate(request_id, origin, presented))
    }
}

#[test]
fn rec_3_1_request_id_comes_from_the_injected_clock_and_randomness() {
    let first = fixture().path.start().unwrap();
    let second = fixture().path.start().unwrap();
    assert_eq!(first, second);
    assert_eq!(first.unix_milliseconds(), 1_800_000_000_000);
}

#[test]
fn idn_11_9_valid_token_gives_the_identity_and_its_events() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    let identity = fixture
        .path
        .authenticate_now(&request, ORIGIN, header(ABOVE_CEILING))
        .unwrap();
    assert_eq!(identity.subject.as_str(), "alice");
    let records = fixture.events.0.lock().unwrap().clone();
    assert_eq!(
        records,
        [IdentityRecord {
            code: "ACC_IDN_SCOPE_ABOVE_CEILING",
            issuer_id: Some(IssuerId::new("company".to_owned()).unwrap()),
            request_id: request,
        }]
    );
}

#[test]
fn idn_11_9_every_rejection_goes_to_the_sink_with_its_exact_code() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    let cases = [
        (PresentedToken::Absent, AuthenticationFailure::TokenMissing),
        (header("forged"), AuthenticationFailure::TokenInvalid),
        (
            PresentedToken::Misplaced,
            AuthenticationFailure::TokenInvalid,
        ),
        (
            PresentedToken::Unreadable,
            AuthenticationFailure::TokenInvalid,
        ),
    ];
    for (presented, expected) in cases {
        let failure = fixture.path.authenticate_now(&request, ORIGIN, presented);
        assert_eq!(failure.unwrap_err(), expected);
    }
    assert_eq!(
        fixture.events.codes(),
        [
            "ACC_IDN_TOKEN_MISSING",
            "ACC_IDN_SIGNATURE_INVALID",
            "ACC_IDN_TOKEN_LOCATION",
            "ACC_IDN_TOKEN_MALFORMED",
        ]
    );
}

#[test]
fn idn_1_5_a_misplaced_token_is_rejected_even_with_a_valid_header() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    let failure = fixture
        .path
        .authenticate_now(&request, ORIGIN, PresentedToken::Misplaced);
    assert_eq!(failure.unwrap_err(), AuthenticationFailure::TokenInvalid);
}

#[test]
fn idn_11_7_twenty_invalid_tokens_brake_the_origin_and_record_the_event() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    for _ in 0..10 {
        let _ = fixture
            .path
            .authenticate_now(&request, ORIGIN, PresentedToken::Misplaced);
        let _ = fixture
            .path
            .authenticate_now(&request, ORIGIN, header("forged"));
        let _ = fixture
            .path
            .authenticate_now(&request, ORIGIN, PresentedToken::Absent);
    }
    fixture.clock.advance(Duration::from_millis(1_500));
    let braked = fixture
        .path
        .authenticate_now(&request, ORIGIN, header(VALID));
    assert_eq!(
        braked.unwrap_err(),
        AuthenticationFailure::TooManyFailures {
            retry_after_seconds: 59
        }
    );
    assert_eq!(
        fixture.events.codes().last(),
        Some(&"ACC_IDN_TOO_MANY_FAILURES")
    );
    let other = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 8));
    assert!(
        fixture
            .path
            .authenticate_now(&request, other, header(VALID))
            .is_ok()
    );
    fixture.clock.advance(Duration::from_secs(59));
    assert!(
        fixture
            .path
            .authenticate_now(&request, ORIGIN, header(VALID))
            .is_ok()
    );
}

#[test]
fn idn_11_7_21_invalid_tokens_from_21_ipv6_addresses_of_one_64_are_braked() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    let address = |host: u16| IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 4, 2, host, 0, 0, 1));
    for host in 0..20 {
        let rejected = fixture
            .path
            .authenticate_now(&request, address(host), header("forged"));
        assert_eq!(rejected.unwrap_err(), AuthenticationFailure::TokenInvalid);
    }
    fixture.clock.advance(Duration::from_millis(1_500));
    let braked = fixture
        .path
        .authenticate_now(&request, address(20), header("forged"));
    assert_eq!(
        braked.unwrap_err(),
        AuthenticationFailure::TooManyFailures {
            retry_after_seconds: 59
        }
    );
    let other_network = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 4, 3, 0, 0, 0, 1));
    assert!(
        fixture
            .path
            .authenticate_now(&request, other_network, header(VALID))
            .is_ok()
    );
}

#[test]
fn idn_11_7_ipv4_mapped_addresses_are_braked_as_their_ipv4_address() {
    let mapped = |host: u8| IpAddr::V6(Ipv4Addr::new(192, 0, 2, host).to_ipv6_mapped());
    for twenty_first in [mapped(1), IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))] {
        let fixture = fixture();
        let request = fixture.path.start().unwrap();
        for _ in 0..20 {
            let _ = fixture
                .path
                .authenticate_now(&request, mapped(1), header("forged"));
        }
        fixture.clock.advance(Duration::from_millis(1_500));
        assert!(
            fixture
                .path
                .authenticate_now(&request, mapped(2), header(VALID))
                .is_ok()
        );
        let braked = fixture
            .path
            .authenticate_now(&request, twenty_first, header("forged"));
        assert_eq!(
            braked.unwrap_err(),
            AuthenticationFailure::TooManyFailures {
                retry_after_seconds: 59
            }
        );
    }
}

#[test]
fn idn_11_7_missing_tokens_and_braked_requests_do_not_count() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    for _ in 0..19 {
        let _ = fixture
            .path
            .authenticate_now(&request, ORIGIN, header("forged"));
    }
    for _ in 0..30 {
        let _ = fixture
            .path
            .authenticate_now(&request, ORIGIN, PresentedToken::Absent);
    }
    assert!(
        fixture
            .path
            .authenticate_now(&request, ORIGIN, header(VALID))
            .is_ok()
    );
    let _ = fixture
        .path
        .authenticate_now(&request, ORIGIN, header("forged"));
    fixture.clock.advance(Duration::from_secs(30));
    for _ in 0..5 {
        let braked = fixture
            .path
            .authenticate_now(&request, ORIGIN, header(VALID));
        assert_eq!(
            braked.unwrap_err(),
            AuthenticationFailure::TooManyFailures {
                retry_after_seconds: 30
            }
        );
    }
}

#[test]
fn idn_6_6_every_listed_scope_is_required_and_the_refusal_is_recorded() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    let holder = identity(&[Scope::Query]);
    assert!(
        fixture
            .path
            .require_scopes(&request, &holder, &[Scope::Query])
            .is_ok()
    );
    let refused = fixture
        .path
        .require_scopes(&request, &holder, &[Scope::Query, Scope::Discover])
        .unwrap_err();
    assert_eq!(refused.required, Scope::Discover);
    let records = fixture.events.0.lock().unwrap().clone();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].code, "ACC_IDN_SCOPE_INSUFFICIENT");
    assert_eq!(records[0].issuer_id.as_ref().unwrap().as_str(), "company");
}

#[test]
fn idn_10_4_a_dpop_bound_token_at_a_door_other_than_the_api_is_rejected() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    let failure = fixture
        .path
        .authenticate_now(&request, ORIGIN, header(BOUND));
    assert_eq!(failure.unwrap_err(), AuthenticationFailure::TokenInvalid);
    assert_eq!(fixture.events.codes(), ["ACC_IDN_SENDER_PROOF_INVALID"]);
    let at_api = fixture
        .path
        .authenticate_now(&request, ORIGIN, header_with_proof(BOUND));
    assert!(at_api.is_ok());
}

#[test]
fn idn_10_2_the_dpop_scheme_without_dpop_is_no_token_and_does_not_count() {
    let fixture = fixture();
    let request = fixture.path.start().unwrap();
    for _ in 0..25 {
        let failure =
            fixture
                .path
                .authenticate_now(&request, ORIGIN, header_with_proof(DPOP_WITHOUT_DPOP));
        assert_eq!(failure.unwrap_err(), AuthenticationFailure::TokenMissing);
    }
    assert_eq!(fixture.events.codes()[0], "ACC_IDN_TOKEN_MISSING");
    assert!(
        fixture
            .path
            .authenticate_now(&request, ORIGIN, header(VALID))
            .is_ok()
    );
}
