//! The order of the checks and the answer of each (MCP-2.2a).

#![cfg(test)]

mod common;

use accipiter_core::ClientLimits;
use common::*;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

/// A valid call but for its tool, which does not exist in this version.
#[cfg(test)]
fn call() -> Ask {
    Ask::new("tools/call", json!({"name": "query", "arguments": {}}))
}

#[test]
fn mcp_2_2a_each_check_has_its_answer() {
    with_door(async |door| {
        for row in Row::ALL {
            let reply = door.ask(&row.spoil(call())).await;
            assert_eq!(reply.answered(), row.answer(), "{row:?}");
        }
    });
}

#[test]
fn mcp_2_2a_of_two_failed_checks_the_first_one_answers() {
    with_door(async |door| {
        let mut seen = 0;
        for first in Row::ALL {
            for next in Row::ALL {
                if first.is_seen_before(next) {
                    // The later one is applied first, so that the first one is never undone.
                    let reply = door.ask(&first.spoil(next.spoil(call()))).await;
                    assert_eq!(reply.answered(), first.answer(), "{first:?} {next:?}");
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 89);
    });
}

#[test]
fn mcp_2_2a_the_brake_comes_after_the_origin_and_before_the_rest() {
    with_door(async |door| {
        let wrong = call().with_header("authorization", "Bearer forged");
        for _ in 0..20 {
            assert_eq!(door.ask(&wrong).await.status, 401);
        }
        let braked = (429, "ACC_IDN_TOO_MANY_FAILURES".to_owned());
        assert_eq!(door.ask(&call()).await.answered(), braked);
        for row in Row::ALL {
            let expected = match row {
                Row::Origin => row.answer(),
                _ => braked.clone(),
            };
            let reply = door.ask(&row.spoil(call())).await;
            assert_eq!(reply.answered(), expected, "{row:?}");
        }
    });
}

#[test]
fn mcp_2_2a_a_token_out_of_place_is_rejected_before_the_message() {
    with_door(async |door| {
        let missing = (401, "ACC_IDN_TOKEN_INVALID".to_owned());
        let in_body = call().with_body(r#"{"access_token":"a"}"#);
        let mut in_query = call();
        in_query.target.push_str("?access_token=a");
        for ask in [in_body, in_query] {
            assert_eq!(door.ask(&ask).await.answered(), missing, "{ask:?}");
        }
    });
}

#[test]
fn mcp_2_2a_over_the_maximum_of_requests_nothing_else_is_checked() {
    let limits = ClientLimits {
        max_in_flight_requests: 16,
        ..ClientLimits::default()
    };
    with_limits(limits, async |door| {
        let mut open = Vec::new();
        for _ in 0..16 {
            let mut stream = TcpStream::connect(door.address).await.unwrap();
            let head = "POST /mcp HTTP/1.1\r\nhost: a\r\ncontent-length: 10\r\n\r\n";
            stream.write_all(head.as_bytes()).await.unwrap();
            open.push(stream);
        }
        let overloaded = (503, "ACC_LIM_OVERLOADED".to_owned());
        let refused = async || {
            for row in Row::ALL {
                let reply = door.ask(&row.spoil(call())).await;
                if reply.answered() != overloaded {
                    return false;
                }
            }
            true
        };
        // The door reads the sixteen heads in its own time.
        while !refused().await {
            tokio::task::yield_now().await;
        }
        assert!(refused().await);
        drop(open);
    });
}
