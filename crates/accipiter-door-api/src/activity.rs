//! The time limits of one connection (API-2.12).
//!
//! Each connection has an [`Activity`]: the requests it is answering, and whether it must be
//! closed. Before its first request, the connection waits for the headers of a request at most
//! [`HEADERS_LIMIT`] from its start. After a response, while it answers no other request, it
//! waits for the headers of a new request at most [`IDLE_LIMIT`] from the end of that response,
//! on HTTP/1.1 and HTTP/2 alike. The body of a request is read at most [`BODY_LIMIT`] after its
//! headers. Past a limit, [`Activity::expired`] ends, and
//! the server drops the connection: it is closed without a response.

use std::future::{Future, pending, poll_fn};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};
use axum::http::{Request, Response, Version};
use hyper::body::{Frame, Incoming, SizeHint};
use tokio::sync::Notify;

/// The time the TLS handshake of a connection may take (API-2.12) **[Default]**.
pub(crate) const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);

/// The time the headers of the first request of a connection may take, from the start of the
/// connection (API-2.12) **[Default]**.
pub(crate) const HEADERS_LIMIT: Duration = Duration::from_secs(10);

/// The time the body of a request may take, from the end of its headers (API-2.12)
/// **[Default]**.
pub(crate) const BODY_LIMIT: Duration = Duration::from_secs(30);

/// The time the headers of a new request may take after a response, while the connection
/// answers no other request (API-2.12) **[Default]**.
pub(crate) const IDLE_LIMIT: Duration = Duration::from_secs(60);

/// The requests of one connection, and whether it must be closed.
#[derive(Default)]
pub(crate) struct Activity {
    state: Mutex<State>,
    changed: Notify,
}

/// What [`Activity`] knows of its connection.
#[derive(Default)]
struct State {
    /// The requests received and not yet answered to their end.
    open_requests: usize,
    /// Whether a request was answered.
    answered: bool,
    /// Whether a limit was passed.
    closing: bool,
    /// Whether the last HTTP/1.1 request was answered, or given up, before its whole body was
    /// read.
    body_left_unread: bool,
}

/// What the connection waits for, given its [`State`].
enum Waiting {
    /// Nothing: a limit was passed.
    Closed,
    /// The end of its open requests, without a limit.
    Responses,
    /// A request, at most this long.
    Request(Duration),
}

impl Activity {
    /// The state, even after a panic of another thread that held it.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that a request was received, until the returned guard is dropped: at
    /// the end of its response, or when it is given up.
    fn begin(self: &Arc<Self>) -> OpenRequest {
        let mut state = self.state();
        state.open_requests = state.open_requests.saturating_add(1);
        drop(state);
        self.changed.notify_one();
        OpenRequest(Arc::clone(self))
    }

    /// Notes that the connection must be closed without a response, and never returns: the
    /// server drops the request with its connection (API-2.12).
    pub(crate) async fn abandon<T>(&self) -> T {
        self.state().closing = true;
        self.changed.notify_one();
        pending().await
    }

    /// Whether the body of the last HTTP/1.1 request was not read whole, so that its client may
    /// still be sending it.
    pub(crate) fn body_left_unread(&self) -> bool {
        self.state().body_left_unread
    }

    /// What the connection waits for now.
    fn waiting(&self) -> Waiting {
        let state = self.state();
        if state.closing {
            Waiting::Closed
        } else if state.open_requests > 0 {
            Waiting::Responses
        } else if state.answered {
            Waiting::Request(IDLE_LIMIT)
        } else {
            Waiting::Request(HEADERS_LIMIT)
        }
    }

    /// Ends when the connection passes a limit of API-2.12.
    pub(crate) async fn expired(&self) {
        loop {
            let changed = self.changed.notified();
            match self.waiting() {
                Waiting::Closed => return,
                Waiting::Responses => changed.await,
                Waiting::Request(limit) => {
                    if first_of(tokio::time::sleep(limit), changed).await == First::Left {
                        return;
                    }
                }
            }
        }
    }
}

/// A request received on a connection and not yet answered to its end.
struct OpenRequest(Arc<Activity>);

impl Drop for OpenRequest {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.open_requests = state.open_requests.saturating_sub(1);
        state.answered = true;
        drop(state);
        self.0.changed.notify_one();
    }
}

/// The service of a connection, `inner`, that notes in `activity` each request until the end of
/// its response.
pub(crate) struct Watched<S> {
    pub(crate) inner: S,
    pub(crate) activity: Arc<Activity>,
}

impl<S> hyper::service::Service<Request<Incoming>> for Watched<S>
where
    S: hyper::service::Service<Request<Body>, Response = Response<Body>>,
    S::Future: Send + 'static,
{
    type Response = Response<Body>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Body>, S::Error>> + Send>>;

    fn call(&self, request: Request<Incoming>) -> Self::Future {
        let open = self.activity.begin();
        // Over HTTP/2 only the stream of the request ends, and the connection goes on.
        let request = if request.version() == Version::HTTP_2 {
            request.map(Body::new)
        } else {
            let activity = Arc::clone(&self.activity);
            request.map(|body| Body::new(Received::new(body, activity)))
        };
        let response = self.inner.call(request);
        Box::pin(async move {
            let response = response.await?;
            Ok(response.map(|body| Body::new(Tracked { body, _open: open })))
        })
    }
}

/// The body of an HTTP/1.1 request, which notes in `activity` whether it was read whole when it
/// is dropped.
struct Received {
    body: Incoming,
    ended: bool,
    activity: Arc<Activity>,
}

impl Received {
    const fn new(body: Incoming, activity: Arc<Activity>) -> Self {
        Self {
            body,
            ended: false,
            activity,
        }
    }
}

impl HttpBody for Received {
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, hyper::Error>>> {
        let frame = Pin::new(&mut self.body).poll_frame(context);
        self.ended = matches!(frame, Poll::Ready(None));
        frame
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl Drop for Received {
    fn drop(&mut self) {
        let unread = !self.ended && !self.body.is_end_stream();
        self.activity.state().body_left_unread = unread;
    }
}

/// The body of a response, which ends its request when it is dropped.
struct Tracked {
    body: Body,
    _open: OpenRequest,
}

impl HttpBody for Tracked {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut self.body).poll_frame(context)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// Which of two futures ended first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum First {
    /// The first one.
    Left,
    /// The second one.
    Right,
}

/// Waits for the first of `left` and `right` to end, and drops the other; `left` is polled
/// first.
pub(crate) async fn first_of(
    left: impl Future<Output = ()>,
    right: impl Future<Output = ()>,
) -> First {
    let mut left = pin!(left);
    let mut right = pin!(right);
    poll_fn(|context| {
        if left.as_mut().poll(context).is_ready() {
            return Poll::Ready(First::Left);
        }
        right.as_mut().poll(context).map(|()| First::Right)
    })
    .await
}
