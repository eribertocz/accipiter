//! Token introspection against an endpoint simulated in memory (IDN-9.1 to IDN-9.5).

#![cfg(test)]

mod common;
mod introspection_endpoint;

use std::collections::BTreeMap;
use std::time::Duration;

use accipiter_identity::{FetchLimits, HttpsResponse, JwtValidator, TransportFailure};
use accipiter_ports::{AccessToken, IdentityRejection, TokenValidator};
use common::*;
use introspection_endpoint::*;
use serde_json::json;

#[test]
fn idn_9_5_the_request_is_a_post_of_the_form_with_basic_authentication() {
    let (validator, endpoint) = with_endpoint(0);
    let token = company_token(&claims());
    assert!(check(&validator, &token).is_ok());
    let posted = endpoint.posted();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].address, ENDPOINT);
    assert!(!posted[0].address.contains(&token));
    assert_eq!(posted[0].authorization, AUTHORIZATION);
    assert_eq!(
        posted[0].body,
        format!("token={token}&token_type_hint=access_token")
    );
    assert_eq!(posted[0].limits, FetchLimits::ISSUER);
}

#[test]
fn idn_9_1_a_token_not_active_is_rejected_as_inactive() {
    let (validator, endpoint) = with_endpoint(0);
    let token = company_token(&claims());
    endpoint.answer(json_answer(&json!({"active": false})));
    assert_eq!(
        check(&validator, &token),
        Err(IdentityRejection::TokenInactive)
    );
    assert_eq!(
        IdentityRejection::TokenInactive.code(),
        "ACC_IDN_TOKEN_INACTIVE"
    );
}

#[test]
fn idn_9_5_an_answer_without_a_boolean_active_counts_as_no_answer() {
    let (validator, endpoint) = with_endpoint(0);
    let token = company_token(&claims());
    for body in [
        json!({"sub": "alice"}),
        json!({"active": "true"}),
        json!({"active": 1}),
        json!([{"active": true}]),
        json!(true),
    ] {
        endpoint.answer(json_answer(&body));
        assert_eq!(
            check(&validator, &token),
            Err(IdentityRejection::IntrospectionUnavailable),
            "{body}"
        );
    }
    let not_json = HttpsResponse::new(200, None, b"active=true".to_vec());
    endpoint.answer(Answer::After(Duration::ZERO, not_json));
    assert_eq!(
        check(&validator, &token),
        Err(IdentityRejection::IntrospectionUnavailable)
    );
}

#[test]
fn idn_9_3_no_answer_rejects_the_token() {
    let (validator, endpoint) = with_endpoint(0);
    let token = company_token(&claims());
    for failure in [
        TransportFailure::Connection,
        TransportFailure::TimedOut,
        TransportFailure::TooLarge,
    ] {
        endpoint.answer(Answer::Fails(failure));
        assert_eq!(
            check(&validator, &token),
            Err(IdentityRejection::IntrospectionUnavailable),
            "{failure:?}"
        );
    }
    assert_eq!(
        IdentityRejection::IntrospectionUnavailable.code(),
        "ACC_IDN_INTROSPECTION_UNAVAILABLE"
    );
}

#[test]
fn idn_9_5_the_limits_of_idn_4_4_apply() {
    let (validator, endpoint) = with_endpoint(0);
    let token = company_token(&claims());
    let active = serde_json::to_vec(&json!({"active": true})).unwrap();
    let mut large = active.clone();
    large.resize(1024 * 1024 + 1, b' ');
    let answers = [
        Answer::After(
            Duration::from_millis(5001),
            HttpsResponse::new(200, None, active.clone()),
        ),
        Answer::After(Duration::ZERO, HttpsResponse::new(200, None, large)),
        Answer::After(
            Duration::ZERO,
            HttpsResponse::new(302, None, active.clone()),
        ),
        Answer::After(
            Duration::ZERO,
            HttpsResponse::new(500, None, active.clone()),
        ),
    ];
    for answer in answers {
        endpoint.answer(answer);
        assert_eq!(
            check(&validator, &token),
            Err(IdentityRejection::IntrospectionUnavailable)
        );
    }
    endpoint.answer(Answer::After(
        Duration::from_secs(5),
        HttpsResponse::new(200, None, active),
    ));
    assert!(check(&validator, &token).is_ok());
}

#[test]
fn idn_9_5_the_call_is_made_only_after_every_check_of_idn_3() {
    let (validator, endpoint) = with_endpoint(0);
    let expired = company_token(&claims_with(&json!({"exp": NOW - 120})));
    assert_eq!(
        check(&validator, &expired),
        Err(IdentityRejection::TokenExpired)
    );
    let foreign = company_token(&claims_with(&json!({"aud": "https://other.test.example"})));
    assert_eq!(
        check(&validator, &foreign),
        Err(IdentityRejection::AudienceMismatch)
    );
    let unsigned = format!("{}x", company_token(&claims()));
    assert!(check(&validator, &unsigned).is_err());
    assert!(endpoint.posted().is_empty());
}

#[test]
fn idn_9_1_an_issuer_without_introspection_is_not_called() {
    let (validator, endpoint) = with_endpoint(0);
    let partner = token(
        &partner_signer(),
        &header("EdDSA", "partner-1"),
        &claims_with(&json!({"iss": PARTNERS, "aud": PARTNERS_AUDIENCE})),
    );
    endpoint.answer(json_answer(&json!({"active": false})));
    assert!(check(&validator, &partner).is_ok());
    assert!(endpoint.posted().is_empty());
}

#[test]
fn idn_9_3_an_issuer_without_its_client_secret_gets_no_answer() {
    let (validator, endpoint) = introspecting(0, &BTreeMap::new());
    assert_eq!(
        check(&validator, &company_token(&claims())),
        Err(IdentityRejection::IntrospectionUnavailable)
    );
    assert!(endpoint.posted().is_empty());
}

#[test]
fn idn_9_2_without_cache_seconds_every_request_calls_the_endpoint() {
    let (validator, endpoint) = with_endpoint(0);
    let token = company_token(&claims());
    assert!(check(&validator, &token).is_ok());
    assert!(check(&validator, &token).is_ok());
    assert_eq!(endpoint.posted().len(), 2);
}

#[test]
fn idn_9_2_an_answer_is_kept_for_cache_seconds() {
    let (validator, endpoint) = with_endpoint(60);
    let token = company_token(&claims());
    assert!(check_at(&validator, &token, NOW).is_ok());
    endpoint.answer(json_answer(&json!({"active": false})));
    assert!(check_at(&validator, &token, NOW + 59).is_ok());
    assert_eq!(endpoint.posted().len(), 1);
    assert_eq!(
        check_at(&validator, &token, NOW + 60),
        Err(IdentityRejection::TokenInactive)
    );
    assert_eq!(
        check_at(&validator, &token, NOW + 61),
        Err(IdentityRejection::TokenInactive)
    );
    assert_eq!(endpoint.posted().len(), 2);
}

#[test]
fn idn_9_5_a_kept_answer_never_outlives_exp() {
    let (validator, endpoint) = with_endpoint(600);
    let token = company_token(&claims_with(&json!({"exp": NOW + 30})));
    assert!(check_at(&validator, &token, NOW).is_ok());
    assert!(check_at(&validator, &token, NOW + 29).is_ok());
    assert_eq!(endpoint.posted().len(), 1);
    endpoint.answer(json_answer(&json!({"active": false})));
    assert_eq!(
        check_at(&validator, &token, NOW + 30),
        Err(IdentityRejection::TokenInactive)
    );
    assert_eq!(endpoint.posted().len(), 2);
}

#[test]
fn idn_9_3_no_answer_is_never_kept() {
    let (validator, endpoint) = with_endpoint(60);
    let token = company_token(&claims());
    endpoint.answer(Answer::Fails(TransportFailure::Connection));
    assert!(check(&validator, &token).is_err());
    endpoint.answer(json_answer(&json!({"active": true})));
    assert!(check(&validator, &token).is_ok());
    assert_eq!(endpoint.posted().len(), 2);
}

#[test]
fn idn_9_1_the_validator_without_introspection_checks_idn_3_alone() {
    let validator = JwtValidator::new(introspected_settings(0), keys());
    let token = AccessToken::new(company_token(&claims()));
    assert!(validator.validate(&token, None, at(NOW)).is_ok());
}

#[test]
fn idn_9_4_without_introspection_a_revoked_access_ends_when_the_token_expires() {
    let (validator, endpoint) = with_endpoint(0);
    endpoint.answer(json_answer(&json!({"active": false})));
    let partner = token(
        &partner_signer(),
        &header("EdDSA", "partner-1"),
        &claims_with(&json!({"iss": PARTNERS, "aud": PARTNERS_AUDIENCE, "exp": NOW + 600})),
    );
    assert!(check_at(&validator, &partner, NOW).is_ok());
    assert!(
        check_at(&validator, &partner, NOW + 600 + 59).is_ok(),
        "accepted until its exp, with the tolerance of IDN-3.8"
    );
    assert_eq!(
        check_at(&validator, &partner, NOW + 600 + 60),
        Err(IdentityRejection::TokenExpired)
    );
    assert!(
        endpoint.posted().is_empty(),
        "the partners declare no introspection"
    );
    let company = company_token(&claims());
    assert_eq!(
        check(&validator, &company),
        Err(IdentityRejection::TokenInactive),
        "with introspection the revocation is seen at once"
    );
}
