//! The bodies of the exchanges: the whole payload of a request, and a response read whole.

use std::convert::Infallible;
use std::future::poll_fn;
use std::pin::Pin;
use std::task::{Context, Poll};

use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};

/// The body of a request: the payload in one frame.
pub(super) struct RequestBody {
    payload: Option<Bytes>,
    size: u64,
}

impl RequestBody {
    pub(super) fn new(payload: Bytes) -> Self {
        let size = u64::try_from(payload.len()).unwrap_or(u64::MAX);
        Self {
            payload: (!payload.is_empty()).then_some(payload),
            size,
        }
    }
}

impl Body for RequestBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.payload.take().map(|payload| Ok(Frame::data(payload))))
    }

    fn is_end_stream(&self) -> bool {
        self.payload.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.size)
    }
}

/// The body of a response, read whole.
pub(super) async fn read_body(mut body: Incoming) -> Result<Vec<u8>, hyper::Error> {
    let mut collected = Vec::new();
    while let Some(frame) = poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await {
        if let Ok(data) = frame?.into_data() {
            collected.extend_from_slice(&data);
        }
    }
    Ok(collected)
}
