//! What the audit log says of the requests of the door, and the brake it shares (MCP-2.2b).

#![cfg(test)]

mod common;

use std::net::{IpAddr, Ipv4Addr};

use accipiter_core::{AccessToken, AuthenticationFailure, PresentedToken};
use common::*;
use serde_json::json;

// Covers: doors/mcp.md#36
#[test]
fn mcp_2_2b_a_rejection_is_one_record_with_the_function_once_it_is_known() {
    with_door(async |door| {
        let call = || Ask::call("query", json!({}));
        let mut expected = Vec::new();
        for row in Row::ALL {
            door.ask(&row.spoil(call())).await;
            // The rejection by the origin comes before the function and leaves no record.
            let (purpose, action) = match row {
                Row::Scope | Row::Arguments => ("Query", Some("query")),
                _ => ("Discover", None),
            };
            if row != Row::Origin {
                expected.push((row.answer().1, purpose.to_owned(), action));
            }
            assert_eq!(door.records(), expected, "{row:?}");
        }
    });
}

#[test]
fn mcp_2_2b_what_gives_nothing_of_the_company_leaves_no_record() {
    with_door(async |door| {
        let discover = Ask::new("server/discover", json!({}));
        let notification = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        for (ask, status) in [
            (discover.clone(), 200),
            (Ask::new("tools/list", json!({})), 200),
            (discover.with_body(notification), 202),
        ] {
            assert_eq!(door.ask(&ask).await.status, status);
        }
        assert_eq!(door.records(), []);
    });
}

// Covers: doors/mcp.md#37
#[test]
fn mcp_2_2b_the_failures_of_both_doors_add_up_in_one_brake() {
    with_door(async |door| {
        let ours = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let at_the_api_door = async |token: &str| {
            let path = door.path.first_stages();
            let request_id = path.start().unwrap();
            let token = AccessToken::new(token.to_owned());
            let presented = PresentedToken::Header { token, proof: None };
            path.authenticate(&request_id, ours, presented).await
        };
        let forged = Ask::new("server/discover", json!({}));
        let forged = forged.with_header("authorization", "Bearer forged");
        for _ in 0..10 {
            let failure = at_the_api_door("forged").await.unwrap_err();
            assert_eq!(failure, AuthenticationFailure::TokenInvalid);
            assert_eq!(door.ask(&forged).await.status, 401);
        }
        assert_eq!(door.ask(&forged).await.status, 429);
        assert!(matches!(
            at_the_api_door(API_TOKEN).await,
            Err(AuthenticationFailure::TooManyFailures { .. })
        ));
    });
}
