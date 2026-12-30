use axum::body::to_bytes;

use super::*;

/// The body of `response`, read to its end on this thread.
fn body_of(response: Response) -> Result<Bytes, axum::Error> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(to_bytes(response.into_body(), usize::MAX))
}

#[test]
fn api_3_7_a_stream_that_its_task_leaves_is_cut() {
    let (stream, response) = AnswerStream::new("text/plain");
    stream.push(Bytes::from_static(b"a"));
    drop(stream);
    assert!(body_of(response).is_err());
    let (stream, response) = AnswerStream::new("text/plain");
    stream.push(Bytes::from_static(b"a"));
    stream.end(Bytes::from_static(b"b"), None);
    assert_eq!(body_of(response).unwrap(), "ab");
}

#[test]
fn rec_12_1_a_dropped_body_is_a_client_that_went_away() {
    let (stream, response) = AnswerStream::new("text/plain");
    assert!(!stream.is_abandoned());
    drop(response);
    assert!(stream.is_abandoned());
}
