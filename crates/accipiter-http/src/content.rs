//! What is left of an answer: its body, and over HTTP/2 the rest of its last chunk. The body of
//! the response and the connection share it, so that the connection drops it when the client
//! takes nothing of it (LIM-7.3), whatever the protocol still holds of the response.

use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use hyper::body::{Frame, SizeHint};

/// The most bytes of one frame handed over at once over HTTP/2, so that what the client takes is
/// seen as it takes it.
const FRAME: usize = 16 * 1024;

/// What is left of an answer; nothing once it was given up.
#[derive(Clone)]
pub(crate) struct Content(Arc<Mutex<Option<Left>>>);

/// The part of an answer that was not handed over.
pub(crate) struct Left {
    body: Body,
    /// What is left of the last chunk of `body`, over HTTP/2.
    rest: Bytes,
}

/// The answer was given up: its client took nothing of it for too long (LIM-7.3).
#[derive(Debug)]
struct GivenUp;

impl fmt::Display for GivenUp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the client took no data")
    }
}

impl std::error::Error for GivenUp {}

impl Content {
    /// The whole answer `body`.
    pub(crate) fn new(body: Body) -> Self {
        let rest = Bytes::new();
        Self(Arc::new(Mutex::new(Some(Left { body, rest }))))
    }

    /// Takes what is left, for the caller to drop: the answer ends with an error once the client
    /// asks for more.
    pub(crate) fn give_up(&self) -> Option<Left> {
        self.left().take()
    }

    fn left(&self) -> MutexGuard<'_, Option<Left>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next frame of the body; when the connection is `multiplexed`, of at most [`FRAME`]
    /// bytes if it is data.
    pub(crate) fn poll_frame(
        &self,
        context: &mut Context<'_>,
        multiplexed: bool,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        match self.left().as_mut() {
            None => Poll::Ready(Some(Err(axum::Error::new(GivenUp)))),
            Some(left) if multiplexed => left.poll_part(context),
            Some(left) => Pin::new(&mut left.body).poll_frame(context),
        }
    }

    /// As [`HttpBody::is_end_stream`].
    pub(crate) fn is_end_stream(&self) -> bool {
        let left = self.left();
        left.as_ref()
            .is_some_and(|left| left.rest.is_empty() && left.body.is_end_stream())
    }

    /// As [`HttpBody::size_hint`].
    pub(crate) fn size_hint(&self) -> SizeHint {
        self.left()
            .as_ref()
            .map_or_else(SizeHint::default, Left::size_hint)
    }
}

impl Left {
    /// The next frame of `body`, of at most [`FRAME`] bytes when it is data.
    fn poll_part(
        &mut self,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        if self.rest.is_empty() {
            match Pin::new(&mut self.body).poll_frame(context) {
                Poll::Ready(Some(Ok(frame))) => match frame.into_data() {
                    Ok(data) => self.rest = data,
                    Err(other) => return Poll::Ready(Some(Ok(other))),
                },
                ended => return ended,
            }
        }
        let part = self.rest.split_to(self.rest.len().min(FRAME));
        Poll::Ready(Some(Ok(Frame::data(part))))
    }

    fn size_hint(&self) -> SizeHint {
        let rest = u64::try_from(self.rest.len()).unwrap_or(u64::MAX);
        let body = self.body.size_hint();
        let mut whole = SizeHint::new();
        if let Some(upper) = body.upper() {
            whole.set_upper(upper.saturating_add(rest));
        }
        whole.set_lower(body.lower().saturating_add(rest));
        whole
    }
}
