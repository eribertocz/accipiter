//! The transport of the API door, on an in-process server: `spec/doors/api/transport.md`
//! cases 1 to 9, 13 and 14, and the health checks.

#![cfg(test)]

mod common;

use std::net::TcpListener as StdListener;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_door_api::{DoorSwitch, start};
use accipiter_http::AllowedOrigins;
use axum::http::StatusCode;
use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[test]
fn api_2_1_a_tls_1_2_connection_is_rejected() {
    let door = Harness::start(Mode::Direct);
    runtime().block_on(async {
        let stream = TcpStream::connect(door.address).await.unwrap();
        let refused = connect_tls(stream, &[&rustls::version::TLS12], &[b"http/1.1"]).await;
        assert!(refused.is_err());
    });
}

#[test]
fn api_2_1_tls_1_3_offers_http_2_and_http_1_1() {
    let door = Harness::start(Mode::Direct);
    runtime().block_on(async {
        let stream = TcpStream::connect(door.address).await.unwrap();
        let stream = connect_tls(stream, &[&rustls::version::TLS13], &[b"h2", b"http/1.1"])
            .await
            .unwrap();
        assert_eq!(stream.get_ref().1.alpn_protocol(), Some(&b"h2"[..]));
        let reply = http2(
            stream,
            request("GET", "https://accipiter.test.example/healthz", &[], ""),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
    });
    assert_eq!(door.get("/healthz", &[]).status, StatusCode::OK);
}

#[test]
fn api_2_2_an_unencrypted_connection_in_direct_mode_is_rejected() {
    let door = Harness::start(Mode::Direct);
    runtime().block_on(async {
        let mut stream = TcpStream::connect(door.address).await.unwrap();
        stream
            .write_all(b"GET /healthz HTTP/1.1\r\nhost: accipiter.test.example\r\n\r\n")
            .await
            .unwrap();
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer).await;
        assert!(!answer.starts_with(b"HTTP/"));
    });
}

#[test]
fn api_2_2_upstream_mode_listens_unencrypted_on_the_interface_given() {
    let door = Harness::start(Mode::Upstream(None));
    assert!(door.address.ip().is_loopback());
    assert_eq!(door.get("/healthz", &[]).status, StatusCode::OK);
}

#[test]
fn api_2_9_a_nonexistent_path_without_a_token_answers_401_not_404() {
    let door = Harness::start(Mode::Direct);
    for path in ["/v1/nothing", "/v1/query/", "/elsewhere"] {
        let reply = door.get(path, &[]);
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(reply.code(), "ACC_IDN_TOKEN_MISSING");
        assert_eq!(
            reply.header("www-authenticate"),
            Some(format!("Bearer resource_metadata=\"{METADATA_ADDRESS}\"").as_str())
        );
    }
}

#[test]
fn api_2_9_unknown_paths_and_methods_answer_after_a_valid_token() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(QUERY_TOKEN);
    let reply = door.get("/v1/nothing", &[("authorization", &token)]);
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.code(), "ACC_API_NOT_FOUND");
    let reply = door.send(request(
        "PUT",
        "/v1/query",
        &[("authorization", &token)],
        "",
    ));
    assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(reply.code(), "ACC_API_METHOD_NOT_ALLOWED");
    assert_eq!(reply.header("allow"), Some("POST"));
    let reply = door.send(request("POST", "/healthz", &[], ""));
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[test]
fn api_2_3_a_session_ticket_in_the_query_string_is_rejected() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(QUERY_TOKEN);
    let headers = [
        ("authorization", token.as_str()),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request("POST", "/v1/query?session=st.abc", &headers, "{}"));
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.code(), "ACC_API_UNKNOWN_PARAMETER");
}

#[test]
fn api_2_5_unknown_query_parameters_are_rejected() {
    let door = Harness::start(Mode::Direct);
    let reply = door.get("/healthz?verbose=1", &[]);
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body, b"");
    let reply = door.get("/.well-known/oauth-protected-resource?x=1", &[]);
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.code(), "ACC_API_UNKNOWN_PARAMETER");
}

#[test]
fn api_2_4_a_search_text_in_the_url_is_rejected() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(ALL_TOKEN);
    let reply = door.get("/v1/catalog?search=revenue", &[("authorization", &token)]);
    assert_eq!(reply.code(), "ACC_API_UNKNOWN_PARAMETER");
}

#[test]
fn api_2_6_allowed_origins_with_a_wildcard_do_not_start() {
    let refused = AllowedOrigins::new(vec!["*".to_owned()]).unwrap_err();
    assert_eq!(refused.code().text(), "ACC_ADM_CONFIG_INVALID");
    assert_eq!(refused.key(), "doors.api.allowed_origins[0]");
}

#[test]
fn api_2_8_a_text_plain_body_answers_415() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(QUERY_TOKEN);
    let headers = [
        ("authorization", token.as_str()),
        ("content-type", "text/plain"),
    ];
    let reply = door.send(request("POST", "/v1/query", &headers, "select 1"));
    assert_eq!(reply.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(reply.code(), "ACC_API_UNSUPPORTED_MEDIA_TYPE");
    let headers = [("content-type", "text/plain")];
    let reply = door.send(request("GET", "/healthz", &headers, "x"));
    assert_eq!(reply.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(reply.body, b"");
}

#[test]
fn api_1_3_every_response_carries_the_request_id() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(QUERY_TOKEN);
    let replies = [
        door.get("/healthz", &[]),
        door.get("/v1/nothing", &[]),
        door.get("/v1/nothing", &[("authorization", &token)]),
        door.get("/.well-known/oauth-protected-resource", &[]),
        door.send(request(
            "POST",
            "/v1/query",
            &[("authorization", &token)],
            "",
        )),
    ];
    let mut identifiers = Vec::new();
    for reply in &replies {
        let identifier = reply.header("accipiter-request-id").unwrap().to_owned();
        if reply.header("content-type") == Some("application/problem+json") {
            assert_eq!(reply.problem()["request_id"], identifier.as_str());
        }
        identifiers.push(identifier);
    }
    identifiers.dedup();
    assert_eq!(identifiers.len(), replies.len());
}

#[test]
fn api_2_7_every_response_carries_no_store_and_nosniff() {
    let door = Harness::start(Mode::Direct);
    let token = bearer(QUERY_TOKEN);
    let replies = [
        door.get("/healthz", &[]),
        door.get("/readyz", &[]),
        door.get("/.well-known/oauth-protected-resource", &[]),
        door.get("/v1/catalog", &[]),
        door.get("/v1/catalog", &[("authorization", &token)]),
        door.send(request(
            "POST",
            "/v1/query",
            &[("authorization", &token)],
            "",
        )),
    ];
    for reply in replies {
        assert_eq!(reply.header("cache-control"), Some("no-store"));
        assert_eq!(reply.header("x-content-type-options"), Some("nosniff"));
        assert!(reply.header("set-cookie").is_none());
    }
}

#[test]
fn api_9_1_healthz_answers_200_without_a_token() {
    let door = Harness::start(Mode::Direct);
    let reply = door.get("/healthz", &[]);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, b"");
}

#[test]
fn api_9_2b_readyz_answers_200_whenever_healthz_does() {
    let door = Harness::start(Mode::Direct);
    assert_eq!(door.get("/readyz", &[]).status, StatusCode::OK);
}

#[test]
fn api_9_2_readyz_answers_503_once_a_dependency_is_lost_and_healthz_still_200() {
    let door = Harness::start(Mode::Direct);
    assert_eq!(door.get("/readyz", &[]).status, StatusCode::OK);
    door.data.dependency.0.store(false, Ordering::SeqCst);
    assert_eq!(
        door.get("/readyz", &[]).status,
        StatusCode::OK,
        "the answer of the last check, until the next one"
    );
    door.clock.advance(Duration::from_secs(5));
    let mut status = StatusCode::OK;
    for _ in 0..100 {
        status = door.get("/readyz", &[]).status;
        if status == StatusCode::SERVICE_UNAVAILABLE {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(door.get("/readyz", &[]).body, b"");
    assert_eq!(door.get("/healthz", &[]).status, StatusCode::OK);
}

#[test]
fn api_9_3_readyz_without_a_token_answers_only_the_status_code() {
    let door = Harness::start(Mode::Direct);
    for path in ["/readyz", "/healthz"] {
        let reply = door.get(path, &[]);
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, b"");
        assert!(reply.header("content-type").is_none());
    }
}

#[test]
fn api_1_4_a_door_turned_off_does_not_listen() {
    let free = StdListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    let path = query_path();
    runtime().block_on(async {
        let door = start(DoorSwitch::Off, Arc::clone(&path)).await.unwrap();
        assert!(door.is_none());
        assert!(TcpStream::connect(address).await.is_err());
    });
}

#[test]
fn rdm_4_2_a_door_that_does_not_exist_does_not_listen() {
    let free = StdListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    let path = query_path();
    let door = runtime().block_on(start(DoorSwitch::Off, path)).unwrap();
    assert!(door.is_none());
    assert!(std::net::TcpStream::connect(address).is_err());
}

#[test]
fn api_1_2_paths_outside_v1_are_only_the_listed_ones() {
    for route in accipiter_door_api::routes::ROUTES {
        let path = route.path().as_str();
        assert!(
            path.starts_with("/v1/")
                || path.starts_with("/.well-known/")
                || path == "/healthz"
                || path == "/readyz",
            "{path}"
        );
    }
}

#[test]
fn adm_1_6_the_door_serves_no_screen() {
    let door = Harness::start(Mode::Direct);
    let all = bearer(ALL_TOKEN);
    for path in [
        "/",
        "/index.html",
        "/admin",
        "/ui",
        "/v1",
        "/v1/openapi.json",
    ] {
        for headers in [
            vec![("accept", "text/html")],
            vec![("accept", "text/html"), ("authorization", all.as_str())],
        ] {
            let reply = door.get(path, &headers);
            let content_type = reply.header("content-type").unwrap_or_default();
            assert!(!content_type.contains("html"), "{path}: {content_type}");
            let body = String::from_utf8_lossy(&reply.body).to_lowercase();
            assert!(
                !body.contains("<html") && !body.contains("<!doctype"),
                "{path}"
            );
        }
    }
}
