//! REC-3.3: the context of the traces that the client names in the header `traceparent`.

#![cfg(test)]

mod common;

use common::memory::{Door, paused};
use common::parents::Parents;
use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const FIRST: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
const SECOND: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-00";

#[test]
fn rec_3_3_the_span_of_a_request_receives_the_context_of_its_header() {
    paused().block_on(async {
        let (parents, _guard) = Parents::start();
        let door = Door::open(Mode::Upstream(None)).await;
        // Several values name no parent, and the program ignores one that is not a context.
        for (sent, received) in [
            (&[][..], &[][..]),
            (&[FIRST], &[FIRST]),
            (&["other"], &["other"]),
            (&[FIRST, SECOND], &[]),
        ] {
            let context = sent.iter().map(|value| format!("traceparent: {value}\r\n"));
            let head = format!(
                "GET /v1/capabilities HTTP/1.1\r\nhost: accipiter.test.example\r\n\
                 authorization: {}\r\nconnection: close\r\n{}\r\n",
                bearer(QUERY_TOKEN),
                context.collect::<String>()
            );
            let mut stream = door.connect();
            stream.write_all(head.as_bytes()).await.unwrap();
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).await.unwrap();
            assert!(answer.starts_with(b"HTTP/1.1 200"), "{sent:?}");
            assert_eq!(parents.last(), received, "{sent:?}");
        }
    });
}
