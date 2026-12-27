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

    /// A body of `remaining` chunks of one mebibyte that counts the chunks read from it.
    struct Chunks {
        remaining: usize,
        read: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl HttpBody for Chunks {
        type Data = axum::body::Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
            if self.remaining == 0 {
                return std::task::Poll::Ready(None);
            }
            self.remaining -= 1;
            self.read.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let chunk = axum::body::Bytes::from(vec![b'm'; 1024 * 1024]);
            std::task::Poll::Ready(Some(Ok(hyper::body::Frame::data(chunk))))
        }
    }

    #[test]
    fn adm_3_1a_row_16_a_registration_body_is_not_read_past_twenty_one_mebibytes() {
        let read = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let body = Body::new(Chunks {
            remaining: 22 * 4,
            read: std::sync::Arc::clone(&read),
        });
        let limit = crate::admin_models::MAXIMUM_REGISTRATION_BODY;
        let outcome = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(read_body(body, limit));
        assert!(matches!(outcome, ReadBody::TooLarge));
        assert_eq!(read.load(std::sync::atomic::Ordering::SeqCst), 22);
    }
}
