//! Reading a request body up to the largest size the door accepts, without reading past it, so
//! that an oversized request is answered after its token is checked (REC-2.5, REC-4.1). A body that
//! is late or cannot be read gives its request up without an answer (API-2.12).

use std::future::{pending, poll_fn};
use std::pin::Pin;

use axum::body::{Body, HttpBody};
use axum::http::Version;

use crate::activity::{Activity, BODY_LIMIT};

/// The largest request body the door reads, in bytes: the size limit of a request (REC-2.5).
pub const MAXIMUM_BODY: usize = 1024 * 1024;

/// What the door read of a request body.
pub enum ReadBody {
    /// The whole body, of at most [`MAXIMUM_BODY`] bytes.
    Complete(Vec<u8>),
    /// The body passed [`MAXIMUM_BODY`] bytes: reading stopped there.
    TooLarge,
}

/// Reads the body of a request of the connection of `activity`, at most `limit` bytes of it. The
/// request ends here, without an answer, when its body is not whole within 30 seconds or cannot be
/// read (API-2.12): its connection is closed. Over HTTP/2, where the client or the protocol ends
/// the stream of a body that cannot be read, only that stream ends.
pub async fn receive_body(
    activity: &Activity,
    version: Version,
    body: Body,
    limit: usize,
) -> ReadBody {
    match tokio::time::timeout(BODY_LIMIT, read_body(body, limit)).await {
        Ok(Ok(read)) => read,
        // The server drops the request with its stream, which already ended.
        Ok(Err(_)) if version == Version::HTTP_2 => pending().await,
        Ok(Err(_)) | Err(_) => activity.abandon().await,
    }
}

/// Reads `body` until its end or until it passes `limit` bytes.
///
/// # Errors
///
/// The [`axum::Error`] of a body that breaks off or is not in the form of its transfer.
pub async fn read_body(mut body: Body, limit: usize) -> Result<ReadBody, axum::Error> {
    let mut bytes = Vec::new();
    loop {
        let frame = poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await;
        match frame {
            None => return Ok(ReadBody::Complete(bytes)),
            Some(Err(error)) => return Err(error),
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    if bytes.len().saturating_add(data.len()) > limit {
                        return Ok(ReadBody::TooLarge);
                    }
                    bytes.extend_from_slice(&data);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &'static str, limit: usize) -> ReadBody {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(read_body(Body::from(body), limit))
            .unwrap()
    }

    #[test]
    fn rec_2_5_a_body_over_the_limit_is_not_read_past_it() {
        assert!(matches!(read("12345", 5), ReadBody::Complete(bytes) if bytes == b"12345"));
        assert!(matches!(read("123456", 5), ReadBody::TooLarge));
        assert!(matches!(read("", 5), ReadBody::Complete(bytes) if bytes.is_empty()));
    }
}
