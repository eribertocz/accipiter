//! Browsers: allowed origins, preflights and their headers (API-2.6).

#![cfg(test)]

mod common;

use axum::http::StatusCode;
use common::*;

/// The headers that a page of an allowed origin reads (API-2.6).
const EXPOSED: &str = "Accipiter-Request-Id, Content-Language, ETag, Accipiter-Total-Rows, \
                       Accipiter-Total-Pages, Location, Preference-Applied";

fn access_control_headers(reply: &Reply) -> Vec<String> {
    reply
        .headers
        .keys()
        .map(|name| name.as_str().to_owned())
        .filter(|name| name.starts_with("access-control-"))
        .collect()
}

#[test]
fn api_2_6_a_request_from_an_origin_not_allowed_has_no_cross_origin_headers() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(ALL_TOKEN);
    let origin = ("origin", "https://evil.example");
    let reply = door.get("/v1/admin/requests", &[origin, ("authorization", &token)]);
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(access_control_headers(&reply), Vec::<String>::new());
    let reply = door.get("/healthz", &[origin]);
    assert_eq!(access_control_headers(&reply), Vec::<String>::new());
}

#[test]
fn api_2_6_a_preflight_from_an_origin_not_allowed_answers_403() {
    let door = Harness::start(Mode::Direct);
    let headers = [
        ("origin", "https://evil.example"),
        ("access-control-request-method", "POST"),
    ];
    let reply = door.send(request("OPTIONS", "/v1/query", &headers, ""));
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.code(), "ACC_API_ORIGIN_NOT_ALLOWED");
    assert_eq!(access_control_headers(&reply), Vec::<String>::new());
}

#[test]
fn api_2_6_a_preflight_from_an_allowed_origin_answers_204_without_a_token() {
    let door = Harness::start(Mode::Direct);
    let headers = [
        ("origin", ALLOWED_ORIGIN),
        ("access-control-request-method", "DELETE"),
    ];
    let reply = door.send(request("OPTIONS", "/v1/requests/abc", &headers, ""));
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(
        reply.header("access-control-allow-origin"),
        Some(ALLOWED_ORIGIN)
    );
    assert_eq!(
        reply.header("access-control-allow-methods"),
        Some("GET, DELETE")
    );
    assert_eq!(
        reply.header("access-control-allow-headers"),
        Some(
            "Authorization, Content-Type, DPoP, Accipiter-Session, If-None-Match, Idempotency-Key, \
              Prefer"
        )
    );
    assert_eq!(reply.header("access-control-max-age"), Some("600"));
    assert_eq!(reply.header("access-control-expose-headers"), Some(EXPOSED));
    assert!(reply.header("access-control-allow-credentials").is_none());
    assert!(reply.header("accipiter-request-id").is_some());
    assert_eq!(reply.body, b"");
    assert_eq!(door.events.records(), []);
}

#[test]
fn api_2_6_a_preflight_to_a_path_outside_the_table_has_no_allowed_methods() {
    let door = Harness::start(Mode::Direct);
    let headers = [
        ("origin", ALLOWED_ORIGIN),
        ("access-control-request-method", "GET"),
    ];
    let reply = door.send(request("OPTIONS", "/v1/nothing", &headers, ""));
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert!(reply.header("access-control-allow-methods").is_none());
    assert_eq!(
        reply.header("access-control-allow-origin"),
        Some(ALLOWED_ORIGIN)
    );
}

#[test]
fn api_2_6_every_response_to_an_allowed_origin_exposes_its_headers() {
    let door = Harness::start(Mode::Direct);
    let origin = ("origin", ALLOWED_ORIGIN);
    for reply in [
        door.get("/healthz", &[origin]),
        door.get("/v1/catalog", &[origin]),
    ] {
        assert_eq!(
            reply.header("access-control-allow-origin"),
            Some(ALLOWED_ORIGIN)
        );
        assert_eq!(reply.header("access-control-expose-headers"), Some(EXPOSED));
        assert!(reply.header("access-control-allow-credentials").is_none());
        assert!(reply.header("access-control-allow-methods").is_none());
    }
}
