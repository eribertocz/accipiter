//! OPS-5.4: an answer that streams is counted when it ends, once, with the class of its end, which
//! is the one of its record in the audit log.

#![cfg(test)]

mod common;

use std::time::Duration;

use accipiter_contracts::codes::ExecutionCode;
use accipiter_core::interfaces::{AuditEvent, ExecutionFailure, Status};
use common::counts::Counts;
use common::memory::{Door, paused};
use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

/// The rows of a batch of 1 MiB, and the batches that pass the held margin of the door.
const ROWS: usize = 131_072;
const BATCHES: usize = 12;

/// A connection to `door` that asked for an `arrow` result.
#[cfg(test)]
async fn asked(door: &Door) -> DuplexStream {
    let body = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
                   "query": {"metrics": ["sales.n"]}, "result_format": "arrow"}"#;
    let head = format!(
        "POST /v1/query HTTP/1.1\r\nhost: accipiter.test.example\r\n\
         authorization: {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
        bearer(QUERY_TOKEN),
        body.len()
    );
    let mut stream = door.connect();
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body.as_bytes()).await.unwrap();
    let mut status = [0_u8; 12];
    stream.read_exact(&mut status).await.unwrap();
    assert_eq!(&status, b"HTTP/1.1 200");
    stream
}

/// How the one request of `door` ended, by its record.
#[cfg(test)]
fn recorded(door: &Door) -> Status {
    let ends = door.data.audit.events().into_iter().filter_map(|event| {
        let AuditEvent::RequestEnd(end) = event else {
            return None;
        };
        Some(end.status)
    });
    let [end] = <[Status; 1]>::try_from(ends.collect::<Vec<_>>()).unwrap();
    end
}

#[test]
fn ops_5_4_a_stream_that_breaks_after_its_headers_counts_with_the_class_of_its_error() {
    paused().block_on(async {
        let (counts, _guard) = Counts::start();
        let door = Door::open(Mode::Upstream(None)).await;
        let limit = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
        door.data.set(Behavior::ManyThenFail {
            count: BATCHES,
            rows: ROWS,
            failure: limit,
        });
        let mut stream = asked(&door).await;
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest).await;
        door.pass(Duration::from_secs(1)).await;
        assert_eq!(counts.outcomes(), ["timeout"]);
        assert!(matches!(recorded(&door), Status::Error { code } if code == "REXE-02"));
    });
}

#[test]
fn ops_5_4_a_stream_counts_when_it_ends_and_not_when_its_headers_leave() {
    paused().block_on(async {
        let (counts, _guard) = Counts::start();
        let door = Door::open(Mode::Upstream(None)).await;
        door.data.set(Behavior::Many {
            count: BATCHES,
            rows: ROWS,
        });
        let mut stream = asked(&door).await;
        door.pass(Duration::from_secs(5)).await;
        assert_eq!(counts.outcomes(), Vec::<String>::new());
        let mut taken = vec![0_u8; BATCHES << 20];
        stream.read_exact(&mut taken).await.unwrap();
        let mut rest = vec![0_u8; 1 << 16];
        let quiet = Duration::from_millis(300);
        while tokio::time::timeout(quiet, stream.read(&mut rest))
            .await
            .is_ok()
        {}
        assert_eq!(counts.outcomes(), ["ok"]);
        assert_eq!(recorded(&door), Status::Ok);
    });
}

#[test]
fn ops_5_4_a_client_that_leaves_or_stops_taking_a_stream_counts_once() {
    paused().block_on(async {
        for leaves in [true, false] {
            let (counts, _guard) = Counts::start();
            let door = Door::open(Mode::Upstream(None)).await;
            door.data.set(Behavior::Many {
                count: BATCHES,
                rows: ROWS,
            });
            let stream = asked(&door).await;
            let kept = (!leaves).then_some(stream);
            door.pass(Duration::from_secs(62)).await;
            assert_eq!(counts.outcomes(), ["cancelled"], "leaves: {leaves}");
            let code = if leaves {
                "ACC_REC_CANCELLED"
            } else {
                "ACC_LIM_SLOW_CLIENT"
            };
            let end = recorded(&door);
            assert!(
                matches!(&end, Status::Cancelled { code: ended, .. } if ended == code),
                "{end:?}"
            );
            drop(kept);
        }
    });
}
