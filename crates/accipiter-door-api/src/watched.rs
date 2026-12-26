//! What a connection notes in its [`Activity`] of each request: from its headers to the end of its
//! response, and whether its body was read whole (API-2.12); and what its client takes of each
//! answer over HTTP/2 (LIM-7.3).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use axum::http::{Request, Response, Version};
use hyper::body::{Frame, Incoming, SizeHint};

use crate::activity::{Activity, OpenRequest};
use crate::handler::HeldPlace;
use crate::open_answer::SlowClient;

/// The most bytes of one frame handed over at once over HTTP/2, so that what the client takes is
/// seen as it takes it.
const FRAME: usize = 16 * 1024;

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
        // Over HTTP/2 only the stream of the request ends, and the connection goes on.
        let multiplexed = request.version() == Version::HTTP_2;
        let open = self.activity.begin(multiplexed);
        let request = if multiplexed {
            request.map(Body::new)
        } else {
            let activity = Arc::clone(&self.activity);
            request.map(|body| Body::new(Received::new(body, activity)))
        };
        let response = self.inner.call(request);
        Box::pin(async move {
            let mut response = response.await?;
            let kept = response.extensions_mut();
            let place = kept.remove::<HeldPlace>().map(|HeldPlace(place)| place);
            open.answers(kept.remove::<SlowClient>(), place);
            let tracked = |body| Tracked {
                body,
                rest: Bytes::new(),
                open,
            };
            Ok(response.map(|body| Body::new(tracked(body))))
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
    /// What is left of the last chunk of `body`, over HTTP/2.
    rest: Bytes,
    open: OpenRequest,
}

impl Tracked {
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
}

impl HttpBody for Tracked {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        if !self.open.is_multiplexed() {
            return Pin::new(&mut self.body).poll_frame(context);
        }
        let part = self.poll_part(context);
        self.open.handed(matches!(part, Poll::Ready(Some(Ok(_)))));
        part
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty() && self.body.is_end_stream()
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
