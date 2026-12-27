//! The tokens of the test issuer through the request path (IDN-12.7, IDN-11.9).

#![cfg(test)]

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use accipiter_core::{
    AccessToken, AuthenticationFailure, Components, DevelopmentIssueFailed, DevelopmentToken,
    DevelopmentTokenFailure, DevelopmentTokenIssuer, DevelopmentTokenRequest, EventSink,
    IdentityRecord, IdentityRejection, IssuerId, PresentedToken, ProofContext, Randomness,
    RequestPath, SeededRandomness, TestClock, TokenValidator, UtcTimestamp, ValidatedIdentity,
};

/// Rejects every token.
struct RejectAll;

impl TokenValidator for RejectAll {
    fn validate(
        &self,
        _token: &AccessToken,
        _proof: Option<&ProofContext>,
        _now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        Err(IdentityRejection::SignatureInvalid)
    }
}

/// The one resource identifier the test issuer knows (MCP-2.4b).
const MCP_RESOURCE: &str = "https://m.test.example/mcp";

/// Issues the subject as the token, with the lifetime asked for.
struct EchoIssuer(IssuerId);

impl DevelopmentTokenIssuer for EchoIssuer {
    fn issuer_id(&self) -> &IssuerId {
        &self.0
    }

    fn knows_resource(&self, resource: &str) -> bool {
        resource == MCP_RESOURCE
    }

    fn issue(
        &self,
        request: &DevelopmentTokenRequest,
        _now: UtcTimestamp,
        randomness: &dyn Randomness,
    ) -> Result<DevelopmentToken, DevelopmentIssueFailed> {
        let mut byte = [0];
        randomness
            .fill(&mut byte)
            .map_err(|_| DevelopmentIssueFailed)?;
        Ok(DevelopmentToken {
            access_token: AccessToken::new(request.subject.clone()),
            expires_in_seconds: request.lifetime_seconds,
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

fn path(development: bool) -> (RequestPath, Arc<Recorded>) {
    let events = Arc::new(Recorded::default());
    let issuer: Arc<dyn DevelopmentTokenIssuer> =
        Arc::new(EchoIssuer(IssuerId::new("dev".to_owned()).unwrap()));
    let path = RequestPath::new(Components {
        clock: Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0))),
        randomness: Arc::new(SeededRandomness::new(1)),
        validator: Arc::new(RejectAll),
        events: events.clone(),
        development: development.then_some(issuer),
    });
    (path, events)
}

/// Runs [`RequestPath::authenticate`] to its end on a current-thread runtime.
trait AuthenticateNow {
    fn authenticate_now(
        &self,
        request_id: &accipiter_core::RequestId,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<accipiter_core::Identity, AuthenticationFailure>;
}

impl AuthenticateNow for RequestPath {
    fn authenticate_now(
        &self,
        request_id: &accipiter_core::RequestId,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<accipiter_core::Identity, AuthenticationFailure> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(self.authenticate(request_id, origin, presented))
    }
}

#[test]
fn idn_12_7_a_valid_body_issues_a_token_of_the_test_issuer() {
    let (path, events) = path(true);
    assert!(path.offers_development_tokens());
    let request_id = path.start().unwrap();
    let issued = path
        .issue_development_token(&request_id, br#"{"subject":"alice","lifetime_seconds":60}"#)
        .unwrap();
    assert_eq!(issued.access_token.expose(), "alice");
    assert_eq!(issued.expires_in_seconds, 60);
    assert!(events.0.lock().unwrap().is_empty());
}

#[test]
fn idn_12_7_an_invalid_body_is_recorded_with_the_test_issuer() {
    let (path, events) = path(true);
    let request_id = path.start().unwrap();
    let refused = path.issue_development_token(&request_id, b"{}");
    assert_eq!(refused.unwrap_err(), DevelopmentTokenFailure::Invalid);
    let recorded = events.0.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].code, "ACC_IDN_DEV_REQUEST_INVALID");
    assert_eq!(recorded[0].issuer_id.as_ref().unwrap().as_str(), "dev");
    assert_eq!(recorded[0].request_id, request_id);
}

#[test]
fn mcp_2_4b_only_a_resource_the_test_issuer_knows_is_a_valid_request() {
    let (path, events) = path(true);
    let request_id = path.start().unwrap();
    let issue = |resource: &str| {
        let body = format!("{{\"subject\":\"alice\",\"resource\":\"{resource}\"}}");
        path.issue_development_token(&request_id, body.as_bytes())
    };
    assert!(issue(MCP_RESOURCE).is_ok());
    assert!(events.0.lock().unwrap().is_empty());
    let refused = issue("https://other.test.example");
    assert_eq!(refused.unwrap_err(), DevelopmentTokenFailure::Invalid);
    let recorded = events.0.lock().unwrap();
    assert_eq!(recorded[0].code, "ACC_IDN_DEV_REQUEST_INVALID");
    assert_eq!(recorded[0].issuer_id.as_ref().unwrap().as_str(), "dev");
}

#[test]
fn idn_12_2_without_development_mode_no_token_is_issued() {
    let (path, _events) = path(false);
    assert!(!path.offers_development_tokens());
    let request_id = path.start().unwrap();
    let refused = path.issue_development_token(&request_id, br#"{"subject":"alice"}"#);
    assert_eq!(refused.unwrap_err(), DevelopmentTokenFailure::Internal);
    let origin = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let token = PresentedToken::Header {
        token: AccessToken::new("alice".to_owned()),
        proof: None,
    };
    let failure = path
        .authenticate_now(&request_id, origin, token)
        .unwrap_err();
    assert_eq!(failure, AuthenticationFailure::TokenInvalid);
}
