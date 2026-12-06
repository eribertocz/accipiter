//! The real HTTPS client: `hyper` over `rustls` with the `aws-lc-rs` provider (TEC-3).
//!
//! Each request runs on its own thread with its own single-threaded runtime, so that the
//! synchronous key source can wait for it from any caller, inside an asynchronous runtime or not.

use std::convert::Infallible;
use std::fmt;
use std::future::poll_fn;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::header::{self, HeaderValue};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;

use super::{
    DevelopmentMode, FetchLimits, FormPost, HttpsResponse, HttpsTransport, TransportFailure,
};

/// The content type of the introspection form (RFC 7662, section 2.1).
const FORM_CONTENT_TYPE: &str = "application/x-www-form-urlencoded";

/// The content type of the introspection response (RFC 7662, section 2.2).
const JSON_CONTENT_TYPE: &str = "application/json";

/// The HTTPS client cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HyperTransportError {
    /// The certificate authorities of the platform cannot be read.
    RootCertificatesUnavailable,
}

impl fmt::Display for HyperTransportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the certificate authorities of the platform cannot be read")
    }
}

impl std::error::Error for HyperTransportError {}

/// The body of a request: empty for `GET`, the encoded form for `POST`.
struct RequestBody(Option<Bytes>);

impl Body for RequestBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.0.take().map(|data| Ok(Frame::data(data))))
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        let length = self.0.as_ref().map_or(0, Bytes::len);
        SizeHint::with_exact(u64::try_from(length).unwrap_or(u64::MAX))
    }
}

/// One request: its method, and for `POST` the form it carries.
enum Outgoing<'a> {
    Get,
    Post(&'a FormPost),
}

/// The HTTPS client of the identity component (ENG-1.6). It follows no redirect: `hyper` never
/// does.
#[derive(Clone)]
pub struct HyperTransport {
    connector: HttpsConnector<HttpConnector>,
    mode: DevelopmentMode,
}

impl fmt::Debug for HyperTransport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HyperTransport")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl HyperTransport {
    /// Builds the client with the certificate authorities of the platform. In development mode
    /// it also speaks plain HTTP (IDN-2.4).
    ///
    /// # Errors
    ///
    /// [`HyperTransportError`] when the certificate authorities cannot be read.
    pub fn new(mode: DevelopmentMode) -> Result<Self, HyperTransportError> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = HttpsConnectorBuilder::new()
            .with_provider_and_native_roots(provider)
            .map_err(|_| HyperTransportError::RootCertificatesUnavailable)?;
        let builder = match mode {
            DevelopmentMode::Disabled => builder.https_only(),
            DevelopmentMode::Enabled => builder.https_or_http(),
        };
        Ok(Self {
            connector: builder.enable_http1().build(),
            mode,
        })
    }

    /// Runs one exchange on a runtime of its own, bounded by the time limit.
    fn run(
        &self,
        address: &str,
        outgoing: &Outgoing<'_>,
        limits: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| TransportFailure::Connection)?;
        let request = request(address, outgoing)?;
        let exchange = exchange(self.connector.clone(), request, limits.maximum_body_bytes);
        runtime
            .block_on(async { tokio::time::timeout(limits.total_time, exchange).await })
            .map_err(|_| TransportFailure::TimedOut)?
    }
}

/// The request to `address`: a `GET` with no header of its own, or the `POST` of a form with
/// its `Authorization` header, marked sensitive, and its content type.
fn request(
    address: &str,
    outgoing: &Outgoing<'_>,
) -> Result<hyper::Request<RequestBody>, TransportFailure> {
    let uri: hyper::Uri = address.parse().map_err(|_| TransportFailure::Connection)?;
    let request = match outgoing {
        Outgoing::Get => hyper::Request::get(uri).body(RequestBody(None)),
        Outgoing::Post(form) => {
            let mut authorization = HeaderValue::from_str(form.authorization())
                .map_err(|_| TransportFailure::Connection)?;
            authorization.set_sensitive(true);
            hyper::Request::post(uri)
                .header(header::AUTHORIZATION, authorization)
                .header(header::CONTENT_TYPE, FORM_CONTENT_TYPE)
                .header(header::ACCEPT, JSON_CONTENT_TYPE)
                .body(RequestBody(Some(Bytes::copy_from_slice(form.body()))))
        }
    };
    request.map_err(|_| TransportFailure::Connection)
}

/// Sends `request` and reads the response.
async fn exchange(
    connector: HttpsConnector<HttpConnector>,
    request: hyper::Request<RequestBody>,
    maximum_body_bytes: usize,
) -> Result<HttpsResponse, TransportFailure> {
    let client = Client::builder(TokioExecutor::new()).build::<_, RequestBody>(connector);
    let response = client
        .request(request)
        .await
        .map_err(|_| TransportFailure::Connection)?;
    let status = response.status().as_u16();
    let cache_control = response
        .headers()
        .get(header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let date = response
        .headers()
        .get(header::DATE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = read_body(response.into_body(), maximum_body_bytes).await?;
    let response = HttpsResponse::new(status, cache_control, body);
    Ok(match date {
        Some(date) => response.with_date(date),
        None => response,
    })
}

/// Reads the body, and stops as soon as it exceeds `maximum_body_bytes`.
async fn read_body(
    mut body: Incoming,
    maximum_body_bytes: usize,
) -> Result<Vec<u8>, TransportFailure> {
    let mut collected = Vec::new();
    while let Some(frame) = poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await {
        let frame = frame.map_err(|_| TransportFailure::Connection)?;
        if let Ok(data) = frame.into_data() {
            if collected.len().saturating_add(data.len()) > maximum_body_bytes {
                return Err(TransportFailure::TooLarge);
            }
            collected.extend_from_slice(&data);
        }
    }
    Ok(collected)
}

impl HyperTransport {
    /// Runs one exchange on a thread of its own, named `name`.
    fn on_thread(
        &self,
        name: &str,
        address: &str,
        outgoing: &Outgoing<'_>,
        limits: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure> {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name(name.to_owned())
                .spawn_scoped(scope, || self.run(address, outgoing, limits))
                .map_err(|_| TransportFailure::Connection)?
                .join()
                .map_err(|_| TransportFailure::Connection)?
        })
    }
}

impl HttpsTransport for HyperTransport {
    fn get(&self, address: &str, limits: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        self.on_thread("accipiter-issuer-keys", address, &Outgoing::Get, limits)
    }

    fn post_form(
        &self,
        address: &str,
        form: &FormPost,
        limits: FetchLimits,
    ) -> Result<HttpsResponse, TransportFailure> {
        let outgoing = Outgoing::Post(form);
        self.on_thread("accipiter-introspection", address, &outgoing, limits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_4_4_an_address_that_is_not_a_uri_fails_without_a_request() {
        let transport = HyperTransport::new(DevelopmentMode::Disabled).unwrap();
        assert_eq!(
            transport.get("not an address", FetchLimits::ISSUER),
            Err(TransportFailure::Connection)
        );
        assert_eq!(
            format!("{transport:?}"),
            "HyperTransport { mode: Disabled, .. }"
        );
    }

    #[test]
    fn idn_2_4_plain_http_is_refused_by_the_client_outside_development_mode() {
        let transport = HyperTransport::new(DevelopmentMode::Disabled).unwrap();
        assert_eq!(
            transport.get("http://127.0.0.1:9/certs", FetchLimits::ISSUER),
            Err(TransportFailure::Connection)
        );
    }
}
