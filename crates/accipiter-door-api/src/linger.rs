//! The end of an HTTP/1.1 connection whose last request was answered before its whole body was
//! read (REC-2.5, ADM-3.1a).
//!
//! A client may still be sending that body. If the door closed the connection at once, the
//! system would answer the bytes that arrive later by resetting the connection, and the client
//! could lose the answer. So the door ends its own side only, then reads and discards what
//! arrives until the client ends its side too, for at most [`LINGER_LIMIT`] and [`LINGER_BYTES`],
//! and not once the door stops (ADM-10.3).
//!
//! The same transport notes in the [`Activity`] of its connection what its client takes (LIM-7.3).

use std::future::Future;
use std::io;
use std::mem::MaybeUninit;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::activity::{Activity, first_of};
use crate::connections::{Phase, Phases};

/// The longest time a connection stays open to discard what its client still sends
/// **[Default]**.
pub(crate) const LINGER_LIMIT: Duration = Duration::from_secs(5);

/// The most bytes a connection discards before it closes **[Default]**.
pub(crate) const LINGER_BYTES: usize = 16 * 1024 * 1024;

/// The bytes discarded by one read, on the stack: nothing discarded is kept.
const DISCARDED_AT_ONCE: usize = 8 * 1024;

/// The transport of a connection, whose shutdown also discards what the client still sends when
/// [`Activity`] says that the body of the last request was not read whole. Under TLS it is the
/// transport of the encrypted bytes, which are discarded without being decrypted.
pub(crate) struct Lingering<S> {
    stream: S,
    activity: Arc<Activity>,
    phases: Phases,
    state: State,
}

/// How far the shutdown of the transport went.
enum State {
    /// The door has not ended its side.
    Open,
    /// The door ended its side, and discards at most `remaining` bytes until `end` ends.
    Discarding {
        end: Pin<Box<dyn Future<Output = ()> + Send>>,
        remaining: usize,
    },
    /// Nothing is left to do.
    Ended,
}

impl<S> Lingering<S> {
    /// The transport `stream` of the connection of `activity`, in a door that follows `phases`.
    pub(crate) const fn new(stream: S, activity: Arc<Activity>, phases: Phases) -> Self {
        Self {
            stream,
            activity,
            phases,
            state: State::Open,
        }
    }

    /// What follows the end of the side of the door.
    fn after_shutdown(&self) -> State {
        if !self.activity.body_left_unread() {
            return State::Ended;
        }
        let phases = self.phases.clone();
        let end = async move {
            let limit = tokio::time::sleep(LINGER_LIMIT);
            first_of(phases.reached(Phase::Finishing), limit).await;
        };
        State::Discarding {
            end: Box::pin(end),
            remaining: LINGER_BYTES,
        }
    }
}

/// Reads and discards what `stream` received; ends when the client ended its side, the
/// connection failed, or `remaining` bytes were discarded.
fn poll_discard<S: AsyncRead + Unpin>(
    stream: &mut S,
    remaining: &mut usize,
    context: &mut Context<'_>,
) -> Poll<()> {
    let mut space = [MaybeUninit::uninit(); DISCARDED_AT_ONCE];
    while *remaining > 0 {
        let mut discarded = ReadBuf::uninit(&mut space);
        let read = ready!(Pin::new(&mut *stream).poll_read(context, &mut discarded));
        let count = discarded.filled().len();
        if read.is_err() || count == 0 {
            break;
        }
        *remaining = remaining.saturating_sub(count);
    }
    Poll::Ready(())
}

impl<S: AsyncRead + Unpin> AsyncRead for Lingering<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Lingering<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write(context, bytes);
        self.activity.wrote(&written);
        written
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let flushed = Pin::new(&mut self.stream).poll_flush(context);
        if matches!(flushed, Poll::Ready(Ok(()))) {
            self.activity.flushed();
        }
        flushed
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            match &mut this.state {
                State::Open => {
                    ready!(Pin::new(&mut this.stream).poll_shutdown(context))?;
                    this.state = this.after_shutdown();
                }
                State::Discarding { end, remaining } => {
                    if poll_discard(&mut this.stream, remaining, context).is_pending() {
                        ready!(end.as_mut().poll(context));
                    }
                    this.state = State::Ended;
                }
                State::Ended => return Poll::Ready(Ok(())),
            }
        }
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        slices: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write_vectored(context, slices);
        self.activity.wrote(&written);
        written
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
}
