//! What a connection notes in its [`Activity`] of each request: from its headers to the end of its
//! response, and whether its body was read whole (API-2.12).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use axum::http::{Request, Response, Version};
use hyper::body::{Frame, Incoming, SizeHint};

use crate::activity::{Activity, OpenRequest};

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
        self.activity.note_body_left_unread(unread);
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
