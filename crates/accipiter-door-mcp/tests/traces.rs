//! MCP-2.6: the context of the traces that the client names in `_meta`, before the header.

#![cfg(test)]

mod common;

use common::parents::Parents;
use common::*;
use serde_json::json;

const HEADER: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
const META: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-00";

#[test]
fn mcp_2_6_rec_3_3_the_context_in_the_meta_of_the_request_replaces_that_of_the_header() {
    with_door(async |door| {
        let (parents, _guard) = Parents::start();
        let ask = Ask::new("server/discover", json!({}));
        // The program keeps the last value that is a context.
        for (ask, received) in [
            (ask.clone(), &[][..]),
            (ask.clone().with_header("traceparent", HEADER), &[HEADER]),
            (
                ask.clone().with_meta("traceparent", Some(json!(META))),
                &[META],
            ),
            (
                ask.clone()
                    .with_header("traceparent", HEADER)
                    .with_meta("traceparent", Some(json!(META))),
                &[HEADER, META],
            ),
            (
                ask.clone()
                    .with_header("traceparent", HEADER)
                    .with_meta("traceparent", Some(json!(7))),
                &[HEADER],
            ),
        ] {
            assert_eq!(door.ask(&ask).await.status, 200, "{ask:?}");
            assert_eq!(parents.last(), received, "{ask:?}");
        }
    });
}
