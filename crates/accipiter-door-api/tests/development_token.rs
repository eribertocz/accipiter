//! `POST /dev/token` in development mode, and its absence without it (IDN-12.7).

#![cfg(test)]

mod common;

use std::sync::Arc;

use accipiter_core::{
    AccessToken, DevelopmentIssueFailed, DevelopmentToken, DevelopmentTokenIssuer,
    DevelopmentTokenRequest, IssuerId, Randomness, UtcTimestamp,
};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

/// Issues `token-for-<subject>`.
struct TestIssuer(IssuerId);

impl DevelopmentTokenIssuer for TestIssuer {
    fn issuer_id(&self) -> &IssuerId {
        &self.0
    }

    fn knows_resource(&self, resource: &str) -> bool {
        resource == "https://m.test.example/mcp"
    }

    fn issue(
        &self,
        request: &DevelopmentTokenRequest,
        _now: UtcTimestamp,
        _randomness: &dyn Randomness,
    ) -> Result<DevelopmentToken, DevelopmentIssueFailed> {
        Ok(DevelopmentToken {
            access_token: AccessToken::new(format!("token-for-{}", request.subject)),
            expires_in_seconds: request.lifetime_seconds,
        })
    }
}

fn development_door() -> Harness {
    let id = IssuerId::new("dev".to_owned()).unwrap();
    Harness::start_development(Arc::new(TestIssuer(id)))
}

fn post(door: &Harness, body: &str) -> Reply {
    let headers = [("content-type", "application/json")];
    door.send(request("POST", "/dev/token", &headers, body))
}

#[test]
fn idn_12_7_a_valid_request_answers_a_token_without_requiring_one() {
    let door = development_door();
    let reply = post(&door, r#"{"subject":"alice","lifetime_seconds":60}"#);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(
        reply.body,
        br#"{"access_token":"token-for-alice","expires_in":60,"token_type":"Bearer"}"#
    );
    let reply = post(&door, r#"{"subject":"bob"}"#);
    let document: Value = serde_json::from_slice(&reply.body).unwrap();
    assert_eq!(document["expires_in"], json!(300));
}

#[test]
fn mcp_2_4b_the_resource_of_a_door_is_an_optional_member() {
    let body = r#"{"subject":"alice","resource":"https://m.test.example/mcp"}"#;
    assert_eq!(post(&development_door(), body).status, StatusCode::OK);
}

#[test]
fn idn_12_7_each_invalid_body_answers_400() {
    let door = development_door();
    for body in [
        "",
        "{}",
        r#"{"subject":"a","scopes":"accipiter:query"}"#,
        r#"{"subject":"a","roles":"r"}"#,
        r#"{"subject":"a","attributes":1}"#,
        r#"{"subject":"a","unknown":1}"#,
        r#"{"subject":"a","resource":"https://other.test.example"}"#,
    ] {
        let reply = post(&door, body);
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.code(), "ACC_IDN_DEV_REQUEST_INVALID", "{body}");
    }
    let records = door.events.records();
    assert_eq!(records.len(), 7);
    assert!(records.iter().all(|record| {
        record.code == "ACC_IDN_DEV_REQUEST_INVALID"
            && record.issuer_id.as_ref().map(IssuerId::as_str) == Some("dev")
    }));
}

#[test]
fn idn_12_7_lifetime_seconds_above_3600_answers_400() {
    let door = development_door();
    let reply = post(&door, r#"{"subject":"alice","lifetime_seconds":3601}"#);
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.code(), "ACC_IDN_DEV_REQUEST_INVALID");
    let reply = post(&door, r#"{"subject":"alice","lifetime_seconds":3600}"#);
    assert_eq!(reply.status, StatusCode::OK);
}

#[test]
fn idn_12_7_other_methods_require_a_token_then_answer_405() {
    let door = development_door();
    let all = bearer(ALL_TOKEN);
    let reply = door.get("/dev/token", &[("authorization", &all)]);
    assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(reply.header("allow"), Some("POST"));
}

#[test]
fn idn_12_7_without_development_mode_the_path_does_not_exist() {
    let door = Harness::start(Mode::Upstream(None));
    let reply = post(&door, r#"{"subject":"alice"}"#);
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(door.events.codes(), ["ACC_IDN_TOKEN_MISSING"]);
    let all = bearer(ALL_TOKEN);
    let headers = [("authorization", all.as_str())];
    let reply = door.send(request("POST", "/dev/token", &headers, ""));
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.code(), "ACC_API_NOT_FOUND");
}

#[test]
fn idn_1_4_no_route_keeps_passwords_or_manages_users_and_only_development_mode_issues_tokens() {
    for route in accipiter_door_api::routes::ROUTES {
        let named = format!("{} {}", route.operation(), route.path().as_str()).to_lowercase();
        for word in ["user", "password", "login", "signup", "account", "token"] {
            assert!(!named.contains(word), "{named}");
        }
    }
    let all = bearer(ALL_TOKEN);
    let headers = [
        ("authorization", all.as_str()),
        ("content-type", "application/json"),
    ];
    let body = r#"{"subject":"alice","password":"secret"}"#;
    let reply =
        Harness::start(Mode::Upstream(None)).send(request("POST", "/dev/token", &headers, body));
    assert_eq!(
        reply.status,
        StatusCode::NOT_FOUND,
        "no token is issued outside development mode"
    );
    let reply = post(&development_door(), r#"{"subject":"alice"}"#);
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "the test issuer of development mode"
    );
    let reply = post(&development_door(), body);
    assert_eq!(
        reply.status,
        StatusCode::BAD_REQUEST,
        "no password is taken"
    );
}
