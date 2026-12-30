//! The encoded batches of a streamed result that wait for its client.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use axum::body::{Bytes, HttpBody};
use hyper::body::Frame;
use tokio::sync::Notify;

use super::Cut;

/// The chunks that one task pushes and the body of a response takes.
#[derive(Default)]
pub struct Queue {
    state: Mutex<State>,
    /// Told whenever the body takes a chunk, asks for one that is not there, or is dropped.
    taken: Notify,
}

#[derive(Default)]
struct State {
    chunks: VecDeque<Bytes>,
    /// The bytes of `chunks`.
    bytes: usize,
    /// Whether the body asked for a chunk after the last one, which its client then took.
    is_empty: bool,
    /// Whether the body is over: nothing follows `chunks`, or the cut comes before them.
    end: Option<Result<(), Cut>>,
    /// Whether the body was dropped.
    abandoned: bool,
    reader: Option<Waker>,
}

impl State {
    fn wake(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.wake();
        }
    }
}

impl Queue {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds `chunk` after the others.
    pub fn push(&self, chunk: Bytes) {
        let mut state = self.state();
        state.bytes = state.bytes.saturating_add(chunk.len());
        state.chunks.push_back(chunk);
        state.is_empty = false;
        state.wake();
    }

    /// Ends the body: with its last chunk, or cut at once, whatever still waits (API-3.7).
    pub fn end(&self, last: Result<Bytes, Cut>) {
        match last {
            Ok(chunk) => {
                self.push(chunk);
                self.state().end = Some(Ok(()));
            }
            Err(cut) => {
                let mut state = self.state();
                state.chunks.clear();
                state.end = Some(Err(cut));
            }
        }
        self.state().wake();
    }

    /// The bytes that wait.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.state().bytes
    }

    /// Whether the client took every chunk.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.state().is_empty
    }

    /// Whether the client went away.
    #[must_use]
    pub fn is_abandoned(&self) -> bool {
        self.state().abandoned
    }

    /// Ends once the client took something, or went away, since the last call.
    pub async fn taken(&self) {
        self.taken.notified().await;
    }
}

/// The body of a streamed result: each chunk as it comes, and an error for the cut.
pub struct QueueBody(Arc<Queue>);

impl QueueBody {
    /// The body that takes the chunks of `queue`.
    #[must_use]
    pub const fn new(queue: Arc<Queue>) -> Self {
        Self(queue)
    }
}

impl HttpBody for QueueBody {
    type Data = Bytes;
    type Error = Cut;

    fn poll_frame(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Cut>>> {
        let mut state = self.0.state();
        if let Some(Err(cut)) = state.end {
            return Poll::Ready(Some(Err(cut)));
        }
        if let Some(chunk) = state.chunks.pop_front() {
            state.bytes = state.bytes.saturating_sub(chunk.len());
            drop(state);
            self.0.taken.notify_one();
            return Poll::Ready(Some(Ok(Frame::data(chunk))));
        }
        if state.end.is_some() {
            return Poll::Ready(None);
        }
        state.reader = Some(context.waker().clone());
        let first = !std::mem::replace(&mut state.is_empty, true);
        drop(state);
        if first {
            self.0.taken.notify_one();
        }
        Poll::Pending
    }
}

impl Drop for QueueBody {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.abandoned = true;
        state.chunks.clear();
        drop(state);
        self.0.taken.notify_one();
    }
}
