//! What a token is worth at each door: its audience, its lane, the tokens of the test issuer and
//! what the permission simulator says (MCP-1.4, MCP-2.4b).

#![cfg(test)]

mod common;
mod introspection_endpoint;

use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use accipiter_contracts::common::Door;
use accipiter_identity::{
    DevelopmentIssuer, Environment, IdentitySettings, Introspector, JwtValidator, StaticKeySource,
};
use accipiter_ports::{
    AccessToken, DevelopmentTokenIssuer, DevelopmentTokenRequest, IdentityRejection, Lane,
    PortFuture, ProofContext, SeededRandomness, TestClock, TokenScheme, TokenValidator,
    ValidatedIdentity,
};
use common::*;
use introspection_endpoint::{SharedClock, Transport, introspected_settings, with_endpoint};
use serde_json::json;

const MCP: &str = "https://accipiter.test.example:8444/mcp";

/// Wakes the thread that waits for a validation.
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// What `validator` answers to `token` at `door`, as a door asks it.
#[cfg(test)]
fn at_door(
    validator: &dyn TokenValidator,
    door: Door,
    token: &str,
) -> Result<ValidatedIdentity, IdentityRejection> {
    let token = AccessToken::new(token.to_owned());
    waited(validator.validate_at(door, &token, None, at(NOW)))
}

/// What `validated` gives, awaited on this thread.
#[cfg(test)]
fn waited(
    mut validated: PortFuture<'_, Result<ValidatedIdentity, IdentityRejection>>,
) -> Result<ValidatedIdentity, IdentityRejection> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    loop {
        match validated.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(result) => return result,
            Poll::Pending => thread::park(),
        }
    }
}

#[cfg(test)]
fn with_mcp() -> JwtValidator<StaticKeySource> {
    JwtValidator::new(settings().with_mcp_resource(MCP.to_owned()), keys())
}

/// A token of the company for `audience`.
#[cfg(test)]
fn token_for(audience: &serde_json::Value) -> String {
    company_token(&claims_with(&json!({"aud": audience})))
}

#[cfg(test)]
const MISMATCH: IdentityRejection = IdentityRejection::AudienceMismatch;

#[test]
fn mcp_2_4b_a_token_for_one_door_is_not_valid_at_the_other() {
    let validator = with_mcp();
    let (api, mcp) = (token_for(&json!(RESOURCE)), token_for(&json!(MCP)));
    for door in [Door::Api, Door::Sql] {
        assert!(at_door(&validator, door, &api).is_ok());
        assert_eq!(at_door(&validator, door, &mcp).unwrap_err(), MISMATCH);
    }
    assert!(at_door(&validator, Door::Mcp, &mcp).is_ok());
    assert_eq!(at_door(&validator, Door::Mcp, &api).unwrap_err(), MISMATCH);
    let both = token_for(&json!([MCP, RESOURCE]));
    for door in [Door::Api, Door::Mcp] {
        assert!(at_door(&validator, door, &both).is_ok(), "{door:?}");
    }
}

#[test]
fn mcp_2_4b_a_token_active_at_its_issuer_opens_its_own_door_only() {
    let (_, endpoint) = with_endpoint(300);
    let settings = introspected_settings(300).with_mcp_resource(MCP.to_owned());
    let secret = accipiter_identity::ClientSecret::new("s3cret".to_owned());
    let introspector = Introspector::new(
        &settings,
        &[(issuer_id("company"), secret)].into_iter().collect(),
        Transport(Arc::clone(&endpoint)),
        SharedClock(Arc::new(TestClock::new(at(NOW)))),
        TRANSPORT,
    );
    let validator = JwtValidator::new(settings, keys()).with_introspection(introspector);
    let (api, mcp) = (token_for(&json!(RESOURCE)), token_for(&json!(MCP)));
    // The answers of the issuer are kept by token: neither answer opens the other door.
    for _ in 0..2 {
        assert!(at_door(&validator, Door::Api, &api).is_ok());
        assert!(at_door(&validator, Door::Mcp, &mcp).is_ok());
        assert_eq!(at_door(&validator, Door::Mcp, &api).unwrap_err(), MISMATCH);
        assert_eq!(at_door(&validator, Door::Api, &mcp).unwrap_err(), MISMATCH);
    }
    assert_eq!(endpoint.posted().len(), 2);
}

#[test]
fn mcp_2_4b_an_issuer_with_expected_audience_keeps_it_at_every_door() {
    let validator = with_mcp();
    let partner = |audience: &str| {
        let claims = claims_with(&json!({"iss": PARTNERS, "aud": audience}));
        token(&partner_signer(), &header("EdDSA", "partner-1"), &claims)
    };
    for door in [Door::Api, Door::Mcp] {
        assert!(at_door(&validator, door, &partner(PARTNERS_AUDIENCE)).is_ok());
        for other in [RESOURCE, MCP] {
            let refused = at_door(&validator, door, &partner(other));
            assert_eq!(refused.unwrap_err(), MISMATCH, "{door:?} {other}");
        }
    }
}

#[test]
fn mcp_1_5_without_the_door_no_token_is_valid_at_it() {
    for audience in [RESOURCE, MCP] {
        let refused = at_door(&validator(), Door::Mcp, &token_for(&json!(audience)));
        assert_eq!(refused.unwrap_err(), MISMATCH);
    }
}

#[test]
fn mcp_1_4_the_lane_is_agents_or_external() {
    let lane = |settings: IdentitySettings, door, token: &str| {
        let validator = JwtValidator::new(settings.with_mcp_resource(MCP.to_owned()), keys());
        at_door(&validator, door, token).unwrap().identity.lane
    };
    let both = token_for(&json!([MCP, RESOURCE]));
    assert_eq!(lane(settings(), Door::Api, &both).as_str(), "screen");
    assert_eq!(lane(settings(), Door::Mcp, &both).as_str(), "agents");
    let claims = claims_with(&json!({"iss": PARTNERS, "aud": PARTNERS_AUDIENCE}));
    let partner = token(&partner_signer(), &header("EdDSA", "partner-1"), &claims);
    assert_eq!(lane(settings(), Door::Mcp, &partner).as_str(), "external");
    let sent_there = CONFIGURATION.replacen("lane = \"screen\"", "lane = \"external\"", 1);
    let sent_there = settings_of(&sent_there);
    assert_eq!(lane(sent_there, Door::Mcp, &both).as_str(), "external");
}

#[test]
fn mcp_1_4_the_door_turned_on_uses_the_lane_agents() {
    let agents = Lane::new("agents".to_owned());
    let people = CONFIGURATION.replace("machine_clients = [\"weekly-report\"]", "");
    let uses = |settings: &IdentitySettings| -> Vec<bool> {
        let issuers = settings.issuers().iter();
        issuers.map(|issuer| issuer.uses_lane(&agents)).collect()
    };
    assert_eq!(uses(&settings_of(&people)), [false, false]);
    let on = settings_of(&people).with_mcp_resource(MCP.to_owned());
    assert_eq!(uses(&on), [true, false]);
}

/// The settings of development mode with the MCP door, or without it.
#[cfg(test)]
fn development(mcp: bool) -> IdentitySettings {
    let text = CONFIGURATION.replacen("[identity]\n", "[identity]\ndev_issuer = true\n", 1);
    let settings = IdentitySettings::check(raw(&text), Environment::Test).unwrap();
    if mcp {
        settings.with_mcp_resource(MCP.to_owned())
    } else {
        settings
    }
}

#[test]
fn mcp_2_4b_the_test_issuer_writes_the_resource_asked_for() {
    let settings = development(true);
    let randomness = SeededRandomness::new(1);
    let issuer = DevelopmentIssuer::generate(&settings, &randomness)
        .unwrap()
        .unwrap();
    let validator = JwtValidator::new(settings, issuer.key_source(StaticKeySource::new()));
    let token_of = |member: &str| {
        let body = format!("{{\"subject\":\"alice\"{member}}}");
        let request = DevelopmentTokenRequest::from_json(body.as_bytes()).unwrap();
        issuer.issue(&request, at(NOW), &randomness)
    };
    for (member, door, other) in [
        (String::new(), Door::Api, Door::Mcp),
        (
            format!(",\"resource\":\"{RESOURCE}\""),
            Door::Api,
            Door::Mcp,
        ),
        (format!(",\"resource\":\"{MCP}\""), Door::Mcp, Door::Api),
    ] {
        let token = token_of(&member).unwrap().access_token.expose().to_owned();
        assert!(at_door(&validator, door, &token).is_ok(), "{member}");
        assert_eq!(at_door(&validator, other, &token).unwrap_err(), MISMATCH);
    }
    assert!(token_of(",\"resource\":\"https://other.test.example\"").is_err());
}

#[test]
fn mcp_2_4b_the_test_issuer_knows_the_identifiers_of_the_doors_turned_on() {
    let knows = |mcp, resource: &str| {
        let randomness = SeededRandomness::new(1);
        let issuer = DevelopmentIssuer::generate(&development(mcp), &randomness);
        issuer.unwrap().unwrap().knows_resource(resource)
    };
    assert!(knows(true, RESOURCE) && knows(true, MCP) && knows(false, RESOURCE));
    assert!(!knows(false, MCP));
    assert!(!knows(true, &format!("{MCP}/")));
}

#[test]
fn mcp_2_4b_the_simulator_accepts_either_identifier_and_names_the_door() {
    let explained = |validator: &JwtValidator<StaticKeySource>, token: String| {
        let explained = validator.explain(&AccessToken::new(token), at(NOW));
        (explained.result.map(|_| ()), explained.door)
    };
    let on = with_mcp();
    let explain = |audience| explained(&on, token_for(&json!(audience)));
    assert_eq!(explain(RESOURCE), (Ok(()), Some(Door::Api)));
    assert_eq!(explain(MCP), (Ok(()), Some(Door::Mcp)));
    assert_eq!(explain("https://other").0, Err(MISMATCH));
    let expired = claims_with(&json!({"aud": MCP, "exp": NOW - 600, "iat": NOW - 700}));
    let expired = explained(&on, company_token(&expired));
    let expected = IdentityRejection::TokenExpired;
    assert_eq!(expired, (Err(expected), Some(Door::Mcp)));
    let claims = claims_with(&json!({"iss": PARTNERS, "aud": PARTNERS_AUDIENCE}));
    let partner = token(&partner_signer(), &header("EdDSA", "partner-1"), &claims);
    assert_eq!(explained(&on, partner), (Ok(()), None));
    let off = validator();
    let api = explained(&off, token_for(&json!(RESOURCE)));
    assert_eq!(api, (Ok(()), None));
    assert_eq!(explained(&off, token_for(&json!(MCP))).0, Err(MISMATCH));
}

#[test]
fn idn_10_4_a_door_without_dpop_reads_only_the_scheme_of_the_token() {
    let validator = with_mcp();
    let context = |scheme| ProofContext::new(scheme, Vec::new(), "POST".to_owned(), MCP.to_owned());
    let presented = |door, claims: &serde_json::Value, scheme| {
        let token = AccessToken::new(company_token(&claims_with(claims)));
        let context = context(scheme);
        waited(validator.validate_at(door, &token, Some(&context), at(NOW))).map(|_| ())
    };
    let bound = json!({"aud": [MCP, RESOURCE], "cnf": {"jkt": "x"}});
    let free = json!({"aud": [MCP, RESOURCE]});
    let invalid = Err(IdentityRejection::SenderProofInvalid);
    assert_eq!(presented(Door::Api, &bound, TokenScheme::Bearer), Ok(()));
    for door in [Door::Mcp, Door::Sql] {
        assert_eq!(presented(door, &bound, TokenScheme::Bearer), invalid);
        assert_eq!(presented(door, &free, TokenScheme::Bearer), Ok(()));
        let missing = Err(IdentityRejection::TokenMissing);
        assert_eq!(presented(door, &free, TokenScheme::Dpop), missing);
    }
}
