//! Identity at the API door: the attack catalog rows 1, 2, 3, 34, 35 and 36, the responses of
//! IDN-11 and the protected resource metadata.

#![cfg(test)]

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use common::*;
use serde_json::json;

/// The `WWW-Authenticate` of a request with an invalid token.
fn invalid_challenge() -> String {
    format!("Bearer error=\"invalid_token\", resource_metadata=\"{METADATA_ADDRESS}\"")
}

#[test]
fn idn_1_1_a_request_with_no_token_answers_401_with_resource_metadata() {
    let door = Harness::start(Mode::Direct);
    let reply = door.send(request("POST", "/v1/query", &[], ""));
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        reply.header("www-authenticate"),
        Some(
            format!("Bearer resource_metadata=\"{METADATA_ADDRESS}\", scope=\"accipiter:query\"")
                .as_str()
        )
    );
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_IDN_TOKEN_MISSING");
    assert_eq!(problem["class"], "unauthenticated");
    assert_eq!(problem["status"], 401);
    assert_eq!(door.events.codes(), ["ACC_IDN_TOKEN_MISSING"]);
}

#[test]
fn idn_11_3_scopes_follow_the_order_of_the_description() {
    let door = Harness::start(Mode::Direct);
    let reply = door.send(request("POST", "/v1/values", &[], ""));
    let challenge = reply.header("www-authenticate").unwrap();
    assert!(challenge.ends_with(", scope=\"accipiter:discover accipiter:query\""));
    let reply = door.get("/v1/capabilities", &[]);
    assert_eq!(
        reply.header("www-authenticate"),
        Some(format!("Bearer resource_metadata=\"{METADATA_ADDRESS}\"").as_str())
    );
}

#[test]
fn idn_1_5_a_token_in_the_query_string_is_rejected() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(QUERY_TOKEN);
    let path = format!("/v1/requests/abc?access_token={QUERY_TOKEN}");
    let reply = door.get(&path, &[("authorization", &token)]);
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_INVALID");
    assert_eq!(
        reply.header("www-authenticate"),
        Some(invalid_challenge().as_str())
    );
    assert_eq!(door.events.codes(), ["ACC_IDN_TOKEN_LOCATION"]);
}

#[test]
fn idn_1_5_a_token_in_a_cookie_is_rejected() {
    let door = Harness::start(Mode::Direct);
    let cookie = format!("access_token={QUERY_TOKEN}");
    let reply = door.get("/v1/requests/abc", &[("cookie", &cookie)]);
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_INVALID");
    assert_eq!(door.events.codes(), ["ACC_IDN_TOKEN_LOCATION"]);
}

#[test]
fn idn_1_5_a_token_in_the_body_is_rejected() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(QUERY_TOKEN);
    let body = format!("{{\"access_token\":\"{QUERY_TOKEN}\"}}");
    let headers = [
        ("authorization", token.as_str()),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request("POST", "/v1/query", &headers, &body));
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_INVALID");
    let form = format!("access_token={QUERY_TOKEN}");
    let headers = [("content-type", "application/x-www-form-urlencoded")];
    let reply = door.send(request("POST", "/v1/query", &headers, &form));
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_INVALID");
}

#[test]
fn idn_1_5_the_dpop_scheme_carries_the_token() {
    let door = Harness::start(Mode::Direct);
    let token = format!("DPoP {QUERY_TOKEN}");
    let reply = door.send(request(
        "POST",
        "/v1/query",
        &[("authorization", &token)],
        "",
    ));
    assert_eq!(
        reply.code(),
        "ACC_REC_REQUEST_MALFORMED",
        "the token was accepted"
    );
}

#[test]
fn idn_1_6_no_cookie_is_ever_set() {
    let door = Harness::start(Mode::Direct);
    let cookie = "theme=dark";
    let token = bearer(QUERY_TOKEN);
    for reply in [
        door.get("/healthz", &[("cookie", cookie)]),
        door.get(
            "/v1/requests/abc",
            &[("cookie", cookie), ("authorization", &token)],
        ),
    ] {
        assert!(reply.header("set-cookie").is_none());
        assert_ne!(reply.status, StatusCode::UNAUTHORIZED);
    }
}

#[test]
fn idn_11_4_a_token_invalid_by_signature_and_one_invalid_by_audience_answer_alike() {
    let door = Harness::start(Mode::Direct);
    let replies: Vec<Reply> = [FORGED_SIGNATURE, OTHER_AUDIENCE]
        .into_iter()
        .map(|token| door.get("/v1/catalog", &[("authorization", &bearer(token))]))
        .collect();
    for reply in &replies {
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            reply.header("www-authenticate"),
            Some(invalid_challenge().as_str())
        );
    }
    let mut problems: Vec<_> = replies.iter().map(Reply::problem).collect();
    for problem in &mut problems {
        assert_eq!(problem["code"], "ACC_IDN_TOKEN_INVALID");
        problem.as_object_mut().unwrap().remove("request_id");
    }
    assert_eq!(problems[0], problems[1]);
    let mut headers: Vec<_> = replies.iter().map(|reply| reply.headers.clone()).collect();
    for headers in &mut headers {
        headers.remove("accipiter-request-id");
        headers.remove("date");
    }
    assert_eq!(headers[0], headers[1]);
    assert_eq!(
        door.events.codes(),
        ["ACC_IDN_SIGNATURE_INVALID", "ACC_IDN_AUDIENCE_MISMATCH"]
    );
}

#[test]
fn idn_11_5_a_token_without_the_scope_answers_403_with_every_scope() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(QUERY_TOKEN);
    let reply = door.send(request(
        "POST",
        "/v1/values",
        &[("authorization", &token)],
        "",
    ));
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    assert_eq!(
        reply.header("www-authenticate"),
        Some(
            format!(
                "Bearer error=\"insufficient_scope\", scope=\"accipiter:discover \
                 accipiter:query\", resource_metadata=\"{METADATA_ADDRESS}\""
            )
            .as_str()
        )
    );
    let records = door.events.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].code, "ACC_IDN_SCOPE_INSUFFICIENT");
    assert_eq!(records[0].issuer_id.as_ref().unwrap().as_str(), "company");
}

#[test]
fn err_3_4_unauthenticated_and_forbidden_responses_follow_idn_11() {
    let door = Harness::start(Mode::Direct);
    let no_scope = bearer(NO_SCOPE_TOKEN);
    let forbidden = door.get("/v1/catalog", &[("authorization", &no_scope)]);
    assert_eq!(forbidden.problem()["class"], "forbidden");
    assert!(
        forbidden
            .header("www-authenticate")
            .unwrap()
            .contains("insufficient_scope")
    );
    let unauthenticated = door.get("/v1/catalog", &[("authorization", "Bearer x")]);
    assert_eq!(unauthenticated.problem()["class"], "unauthenticated");
    assert_eq!(
        unauthenticated.header("www-authenticate"),
        Some(invalid_challenge().as_str())
    );
}

#[test]
fn idn_11_7_twenty_one_invalid_tokens_from_one_origin_answer_429_with_retry_after() {
    let door = Harness::start(Mode::Direct);
    let forged = bearer(FORGED_SIGNATURE);
    for _ in 0..20 {
        let reply = door.get("/v1/catalog", &[("authorization", &forged)]);
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    door.clock.advance(Duration::from_millis(2_500));
    let valid = bearer(QUERY_TOKEN);
    let reply = door.get("/v1/catalog", &[("authorization", &valid)]);
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(reply.header("retry-after"), Some("58"));
    assert!(reply.header("www-authenticate").is_none());
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_IDN_TOO_MANY_FAILURES");
    assert_eq!(problem["retry_after_seconds"], 58);
    assert_eq!(
        door.events.codes().last(),
        Some(&"ACC_IDN_TOO_MANY_FAILURES")
    );
    assert_eq!(door.get("/healthz", &[]).status, StatusCode::OK);
    door.clock.advance(Duration::from_secs(58));
    let reply = door.get("/v1/catalog", &[("authorization", &bearer(ALL_TOKEN))]);
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
}

#[test]
fn idn_1_7_the_token_appears_in_no_log_and_no_response() {
    let door = Harness::start(Mode::Direct);
    let secret = "eyJhbGciOiJFUzI1NiJ9.eyJzdWIiOiJhbGljZSJ9.c2lnbmF0dXJl";
    let token = bearer(secret);
    let cookie = format!("access_token={secret}");
    let query = format!("/v1/catalog?access_token={secret}");
    let replies = [
        door.get("/v1/catalog", &[("authorization", &token)]),
        door.get("/v1/catalog", &[("cookie", &cookie)]),
        door.get(&query, &[]),
        door.get(
            "/v1/catalog",
            &[("authorization", &bearer(FORGED_SIGNATURE))],
        ),
    ];
    let records = format!("{:?}", door.events.records());
    assert!(!records.contains(secret) && !records.contains(FORGED_SIGNATURE));
    for record in door.events.records() {
        assert_eq!(record.code.split('_').nth(1), Some("IDN"));
    }
    for reply in replies {
        let text = format!(
            "{:?}{}",
            reply.headers,
            String::from_utf8_lossy(&reply.body)
        );
        assert!(!text.contains(secret) && !text.contains(FORGED_SIGNATURE));
    }
}

#[test]
fn idn_11_9_every_rejection_reaches_the_event_sink_with_the_request_id() {
    let door = Harness::start(Mode::Direct);
    let reply = door.get("/v1/catalog", &[("authorization", &bearer(OTHER_AUDIENCE))]);
    let records = door.events.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].code, "ACC_IDN_AUDIENCE_MISMATCH");
    assert_eq!(
        records[0].request_id.to_string(),
        reply.header("accipiter-request-id").unwrap()
    );
}

#[test]
fn idn_11_1_the_metadata_document_is_served_without_a_token() {
    let door = Harness::start(Mode::Direct);
    let reply = door.get("/.well-known/oauth-protected-resource", &[]);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(door.events.records(), []);
}

#[test]
fn idn_11_2_the_metadata_document_has_the_members_of_the_rule() {
    let door = Harness::start(Mode::Direct);
    let reply = door.get("/.well-known/oauth-protected-resource", &[]);
    let document: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
    assert_eq!(
        document,
        json!({
            "resource": RESOURCE,
            "authorization_servers": ["https://login.company.example"],
            "scopes_supported": ["accipiter:discover", "accipiter:query"],
            "bearer_methods_supported": ["header"],
            "resource_name": "Accipiter test",
        })
    );
}

#[test]
fn idn_11_2_resource_name_defaults_to_accipiter() {
    let door = Harness::start_for(Mode::Direct, RESOURCE, None);
    let reply = door.get("/.well-known/oauth-protected-resource", &[]);
    let document: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
    assert_eq!(document["resource_name"], "Accipiter");
}

#[test]
fn idn_11_3_a_resource_with_a_path_serves_and_names_the_rfc_9728_address() {
    let resource = format!("{RESOURCE}/data");
    let door = Harness::start_for(Mode::Direct, &resource, None);
    let address = format!("{METADATA_ADDRESS}/data");
    let reply = door.get("/v1/catalog", &[]);
    assert_eq!(
        reply.header("www-authenticate"),
        Some(
            format!("Bearer resource_metadata=\"{address}\", scope=\"accipiter:discover\"")
                .as_str()
        )
    );
    for path in [
        "/.well-known/oauth-protected-resource/data",
        "/.well-known/oauth-protected-resource",
    ] {
        let reply = door.get(path, &[]);
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        let document: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(document["resource"], resource.as_str());
    }
    let reply = door.get("/.well-known/oauth-protected-resource/other", &[]);
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        door.events.codes(),
        ["ACC_IDN_TOKEN_MISSING", "ACC_IDN_TOKEN_MISSING"]
    );
}

#[test]
fn api_2_10_the_forwarded_header_names_the_origin_in_upstream_mode_only() {
    let upstream = Harness::start(Mode::Upstream(Some("X-Forwarded-For")));
    let forged = bearer(FORGED_SIGNATURE);
    for _ in 0..20 {
        let headers = [
            ("authorization", forged.as_str()),
            ("x-forwarded-for", "203.0.113.5"),
        ];
        upstream.get("/v1/catalog", &headers);
    }
    let valid = bearer(QUERY_TOKEN);
    let braked = [
        ("authorization", valid.as_str()),
        ("x-forwarded-for", "198.51.100.1, 203.0.113.5"),
    ];
    assert_eq!(
        upstream.get("/v1/catalog", &braked).status,
        StatusCode::TOO_MANY_REQUESTS
    );
    let other = [
        ("authorization", valid.as_str()),
        ("x-forwarded-for", "203.0.113.6"),
    ];
    assert_eq!(
        upstream.get("/v1/catalog", &other).status,
        StatusCode::FORBIDDEN
    );

    let direct = Harness::start(Mode::Direct);
    for index in 0..20 {
        let address = format!("203.0.113.{index}");
        let headers = [
            ("authorization", forged.as_str()),
            ("x-forwarded-for", address.as_str()),
        ];
        direct.get("/v1/catalog", &headers);
    }
    let headers = [
        ("authorization", valid.as_str()),
        ("x-forwarded-for", "198.51.100.200"),
    ];
    assert_eq!(
        direct.get("/v1/catalog", &headers).status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[test]
fn idn_10_3_the_door_passes_the_scheme_the_proof_the_method_and_the_uri() {
    let door = Harness::start(Mode::Direct);
    let authorization = format!("DPoP {DPOP_TOKEN}");
    let headers = [
        ("authorization", authorization.as_str()),
        ("dpop", DPOP_PROOF),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request("POST", "/v1/query", &headers, "{}"));
    assert_ne!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(door.events.codes(), Vec::<&str>::new());
}

#[test]
fn idn_10_1_an_invalid_proof_answers_as_an_invalid_token() {
    let door = Harness::start(Mode::Direct);
    let authorization = format!("DPoP {DPOP_TOKEN}");
    let headers = [
        ("authorization", authorization.as_str()),
        ("dpop", "another-proof"),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request("POST", "/v1/query", &headers, "{}"));
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_INVALID");
    assert_eq!(
        reply.header("www-authenticate"),
        Some(invalid_challenge().as_str())
    );
    assert_eq!(door.events.codes(), ["ACC_IDN_SENDER_PROOF_INVALID"]);
    let reply = door.send(request("GET", "/v1/requests/abc", &headers, ""));
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[test]
fn idn_1_2_nothing_is_compiled_read_or_told_before_the_token_is_validated() {
    let door = Harness::start(Mode::Direct);
    let untyped = [("content-type", "text/plain")];
    let reply = door.send(request("POST", "/v1/query?x=1", &untyped, "x"));
    assert_eq!(
        reply.code(),
        "ACC_IDN_TOKEN_MISSING",
        "the token is the first stage"
    );
    let question = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {"metrics": ["sales.n"]}, "result_format": "json"}"#;
    for token in ["forged", FORGED_SIGNATURE, OTHER_AUDIENCE] {
        let headers = [
            ("authorization", bearer(token)),
            ("content-type", "application/json".to_owned()),
        ];
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        for (method, path, body) in [
            ("POST", "/v1/query", question),
            ("GET", "/v1/openapi.json", ""),
            (
                "GET",
                "/v1/receipts/0193a1b0-1111-7222-8333-444455556666",
                "",
            ),
            ("GET", "/v1/sessions/current", ""),
        ] {
            let reply = door.send(request(method, path, &headers, body));
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {path}");
            let shown = String::from_utf8_lossy(&reply.body).into_owned();
            for hidden in ["aaaaaaaa", "sales", "orders", "warehouse"] {
                assert!(!shown.contains(hidden), "{method} {path}: {shown}");
            }
        }
    }
    assert_eq!(
        door.data.reads.counts(),
        [0, 0, 0],
        "no model read, no catalog read, no compilation"
    );
    assert_eq!(
        door.data
            .executor
            .executions
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "no read of the data store"
    );
}
