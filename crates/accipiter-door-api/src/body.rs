//! Reading a request body up to the largest size the door accepts, without reading past it, so
//! that an oversized request is answered after its token is checked (REC-2.5, REC-4.1).

use std::future::poll_fn;
use std::pin::Pin;

use axum::body::{Body, HttpBody};

/// The largest request body the door reads, in bytes: the size limit of a request (REC-2.5).
pub(crate) const MAXIMUM_BODY: usize = 1024 * 1024;

/// What the door read of a request body.
pub(crate) enum ReadBody {
    /// The whole body, of at most [`MAXIMUM_BODY`] bytes.
    Complete(Vec<u8>),
    /// The body passed [`MAXIMUM_BODY`] bytes: reading stopped there.
    TooLarge,
    /// The body could not be read.
    Failed,
}

/// Reads `body` until its end or until it passes `limit` bytes.
pub(crate) async fn read_body(mut body: Body, limit: usize) -> ReadBody {
    let mut bytes = Vec::new();
    loop {
        let frame = poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await;
        match frame {
            None => return ReadBody::Complete(bytes),
            Some(Err(_)) => return ReadBody::Failed,
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    if bytes.len().saturating_add(data.len()) > limit {
                        return ReadBody::TooLarge;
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
    }

    #[test]
    fn rec_2_5_a_body_over_the_limit_is_not_read_past_it() {
        assert!(matches!(read("12345", 5), ReadBody::Complete(bytes) if bytes == b"12345"));
        assert!(matches!(read("123456", 5), ReadBody::TooLarge));
        assert!(matches!(read("", 5), ReadBody::Complete(bytes) if bytes.is_empty()));
    }
}
