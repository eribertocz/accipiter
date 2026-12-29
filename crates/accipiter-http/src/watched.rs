//! What a connection notes in its [`Activity`] of each request: from its headers to the end of its
//! response, and whether its body was read whole (API-2.12); and what its client takes of each
//! answer over HTTP/2 (LIM-7.3).

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use axum::http::{Request, Response, Version};
use hyper::body::{Frame, Incoming, SizeHint};

use crate::activity::{Activity, OpenRequest};
use crate::content::Content;
use crate::open_answer::{HeldPlace, SlowClient};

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
            request.map(|body| Body::new(StreamBody(body)))
        } else {
            let activity = Arc::clone(&self.activity);
            request.map(|body| Body::new(Received::new(body, activity)))
        };
        let response = self.inner.call(request);
        Box::pin(async move {
            let mut response = response.await?;
            let kept = response.extensions_mut();
            let place = kept.remove::<HeldPlace>().map(|HeldPlace(place)| place);
            let told = kept.remove::<SlowClient>();
            Ok(response.map(|body| {
                let content = Content::new(body);
                open.answers(told, place, content.clone());
                Body::new(Tracked { content, open })
            }))
        })
    }
}

/// The body of an HTTP/2 request. A client may cancel its stream saying that nothing failed, which
/// `hyper` gives as the end of the body: here it is a body that broke off (API-2.12).
struct StreamBody(Incoming);

/// The client cancelled the stream of a request before the end of its body.
#[derive(Debug)]
struct BrokenOff;

impl fmt::Display for BrokenOff {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the client cancelled the stream before the end of the body")
    }
}

impl std::error::Error for BrokenOff {}

impl HttpBody for StreamBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let frame = Pin::new(&mut self.0).poll_frame(context);
        if matches!(frame, Poll::Ready(None)) && !self.0.is_end_stream() {
            return Poll::Ready(Some(Err(axum::Error::new(BrokenOff))));
        }
        frame.map_err(axum::Error::new)
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.0.size_hint()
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
    content: Content,
    open: OpenRequest,
}

impl HttpBody for Tracked {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let multiplexed = self.open.is_multiplexed();
        let part = self.content.poll_frame(context, multiplexed);
        if multiplexed {
            self.open.handed(matches!(part, Poll::Ready(Some(Ok(_)))));
        }
        part
    }

    fn is_end_stream(&self) -> bool {
        self.content.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.content.size_hint()
    }
}
