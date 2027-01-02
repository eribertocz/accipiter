//! Who may enter: the origins, the token and the metadata of the door (MCP-2.4, MCP-2.4a,
//! MCP-2.4b, MCP-2.5).

#![cfg(test)]

mod common;

use axum::http::Request;
use common::*;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[cfg(test)]
fn discover() -> Ask {
    Ask::new("server/discover", json!({}))
}

/// `GET target`, without a token.
#[cfg(test)]
fn get(target: &str) -> Ask {
    let mut ask = discover().without_header("authorization");
    ask = ask.without_header("content-type").with_body("");
    ask.http_method = "GET".to_owned();
    target.clone_into(&mut ask.target);
    ask
}

// Covers: doors/mcp.md#7
#[test]
fn mcp_2_4_a_request_without_a_token_learns_where_the_metadata_is() {
    with_door(async |door| {
        let reply = door.ask(&discover().without_header("authorization")).await;
        assert_eq!(reply.status, 401);
        let challenge = format!("Bearer resource_metadata=\"{METADATA_ADDRESS}\"");
        assert_eq!(reply.header("www-authenticate"), Some(challenge.as_str()));
        let method = reply.json()["code"].clone();
        assert_eq!(method, json!("ACC_IDN_TOKEN_MISSING"));
    });
}

// Covers: doors/mcp.md#8
#[test]
fn mcp_2_4b_a_token_for_the_api_door_is_not_valid() {
    with_door(async |door| {
        let ask = discover().with_header("authorization", &format!("Bearer {API_TOKEN}"));
        let reply = door.ask(&ask).await;
        assert_eq!(reply.answered(), (401, "ACC_IDN_TOKEN_INVALID".to_owned()));
        let challenge = reply.header("www-authenticate").unwrap();
        assert!(challenge.contains(&format!("resource_metadata=\"{METADATA_ADDRESS}\"")));
        let recorded = "ACC_IDN_AUDIENCE_MISMATCH".to_owned();
        assert_eq!(door.records()[0].0, recorded);
    });
}

#[test]
fn idn_11_6_no_answer_says_why_a_token_is_not_valid() {
    with_door(async |door| {
        let mut answers = Vec::new();
        for token in [API_TOKEN, "not.a.token"] {
            let ask = discover().with_header("authorization", &format!("Bearer {token}"));
            let reply = door.ask(&ask).await;
            let challenge = reply.header("www-authenticate").map(str::to_owned);
            let mut document = reply.json();
            document["request_id"].take();
            answers.push((reply.status, challenge, document));
        }
        assert_eq!(answers[0], answers[1]);
        assert_eq!(answers[0].0, 401);
    });
}

// Covers: doors/mcp.md#27
#[test]
fn mcp_2_4a_the_two_addresses_of_the_metadata_need_no_token() {
    with_door(async |door| {
        let well_known = "/.well-known/oauth-protected-resource";
        let first = door.ask(&get(&format!("{well_known}/mcp"))).await;
        let second = door.ask(&get(well_known)).await;
        assert_eq!(first.status, 200);
        assert_eq!(first.header("content-type"), Some("application/json"));
        assert_eq!(first.body, second.body);
        assert_eq!(first.json()["resource"], json!(RESOURCE));
        assert_eq!(door.records(), []);
        let refused = [
            (get(&format!("{well_known}?a=1")), 400),
            (get(well_known).with_body("{}"), 415),
            (get(&format!("{well_known}/other")), 401),
        ];
        for (ask, status) in refused {
            assert_eq!(door.ask(&ask).await.status, status, "{ask:?}");
        }
        let mut post = discover();
        well_known.clone_into(&mut post.target);
        let reply = door.ask(&post).await;
        assert_eq!(reply.status, 405);
        assert_eq!(reply.header("allow"), Some("GET"));
        let mut large = get(well_known).with_header("content-type", "application/json");
        large.padding = 1024 * 1024 + 1;
        assert_eq!(door.ask(&large).await.status, 413);
    });
}

// Covers: doors/mcp.md#23
#[test]
fn mcp_2_5_another_origin_is_rejected_at_every_path() {
    with_door(async |door| {
        for ask in [discover(), get("/.well-known/oauth-protected-resource")] {
            for origin in ["https://attacker.example", "null", ""] {
                let reply = door.ask(&ask.clone().with_header("origin", origin)).await;
                let refused = (403, "ACC_MCP_ORIGIN_NOT_ALLOWED".to_owned());
                assert_eq!(reply.answered(), refused);
                assert_eq!(reply.header("access-control-allow-origin"), None);
            }
        }
        let allowed = discover().with_header("origin", ALLOWED_ORIGIN);
        let reply = door.ask(&allowed).await;
        assert_eq!(reply.status, 200);
        let origin = reply.header("access-control-allow-origin");
        assert_eq!(origin, Some(ALLOWED_ORIGIN));
        assert!(reply.header("access-control-expose-headers").is_some());
        assert_eq!(reply.header("access-control-allow-credentials"), None);
    });
}

// Covers: doors/mcp.md#35
#[test]
fn mcp_2_5_a_preflight_allows_the_headers_of_the_protocol() {
    let preflight = |origin: &str, path: &str| {
        Request::builder()
            .method("OPTIONS")
            .uri(path)
            .header("host", "accipiter.test.example")
            .header("origin", origin)
            .header("access-control-request-method", "POST")
            .body(String::new())
            .unwrap()
    };
    with_door(async |door| {
        let reply = door.send(preflight(ALLOWED_ORIGIN, "/mcp")).await;
        assert_eq!(reply.status, 204);
        assert_eq!(reply.header("access-control-allow-methods"), Some("POST"));
        let expected = "Authorization, Content-Type, DPoP, Accipiter-Session, If-None-Match, \
                        Idempotency-Key, Prefer, MCP-Protocol-Version, Mcp-Method, Mcp-Name";
        let allowed = reply.header("access-control-allow-headers");
        assert_eq!(allowed, Some(expected));
        let origin = reply.header("access-control-allow-origin");
        assert_eq!(origin, Some(ALLOWED_ORIGIN));
        let refused = door
            .send(preflight("https://attacker.example", "/mcp"))
            .await;
        assert_eq!(refused.answered().1, "ACC_MCP_ORIGIN_NOT_ALLOWED");
        assert_eq!(refused.header("access-control-allow-headers"), None);
        assert_eq!(door.records(), []);
    });
}

// Covers: doors/api/transport.md#25
#[test]
fn api_2_12_a_body_that_cannot_be_read_closes_the_connection_without_a_response() {
    let token = format!("authorization: Bearer {MCP_TOKEN}\r\n");
    let broken = [
        ("content-length: 9", "{"),
        ("transfer-encoding: chunked", "z\r\n{}\r\n0\r\n\r\n"),
    ];
    with_door(async |door| {
        for token in ["", token.as_str()] {
            for (framing, sent) in broken {
                let mut client = TcpStream::connect(door.address).await.unwrap();
                let request = format!(
                    "POST /mcp HTTP/1.1\r\nhost: accipiter.test.example\r\n\
                     content-type: application/json\r\n{token}{framing}\r\n\r\n{sent}"
                );
                client.write_all(request.as_bytes()).await.unwrap();
                client.shutdown().await.unwrap();
                let mut received = Vec::new();
                // Closing with bytes not read resets the connection.
                let _ = client.read_to_end(&mut received).await;
                assert_eq!(String::from_utf8_lossy(&received), "", "{framing}");
            }
        }
        assert_eq!(door.records(), []);
    });
}
