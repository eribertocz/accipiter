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

use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;

use super::{DevelopmentMode, FetchLimits, HttpsResponse, HttpsTransport, TransportFailure};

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

/// The empty body of a `GET` request.
struct EmptyBody;

impl Body for EmptyBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(None)
    }

    fn is_end_stream(&self) -> bool {
        true
    }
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
    fn run(&self, address: &str, limits: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| TransportFailure::Connection)?;
        let exchange = exchange(self.connector.clone(), address, limits.maximum_body_bytes);
        runtime
            .block_on(async { tokio::time::timeout(limits.total_time, exchange).await })
            .map_err(|_| TransportFailure::TimedOut)?
    }
}

/// Sends the `GET` request, with no header of its own, and reads the response.
async fn exchange(
    connector: HttpsConnector<HttpConnector>,
    address: &str,
    maximum_body_bytes: usize,
) -> Result<HttpsResponse, TransportFailure> {
    let uri: hyper::Uri = address.parse().map_err(|_| TransportFailure::Connection)?;
    let request = hyper::Request::get(uri)
        .body(EmptyBody)
        .map_err(|_| TransportFailure::Connection)?;
    let client = Client::builder(TokioExecutor::new()).build::<_, EmptyBody>(connector);
    let response = client
        .request(request)
        .await
        .map_err(|_| TransportFailure::Connection)?;
    let status = response.status().as_u16();
    let cache_control = response
        .headers()
        .get(hyper::header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = read_body(response.into_body(), maximum_body_bytes).await?;
    Ok(HttpsResponse::new(status, cache_control, body))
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

impl HttpsTransport for HyperTransport {
    fn get(&self, address: &str, limits: FetchLimits) -> Result<HttpsResponse, TransportFailure> {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("accipiter-issuer-keys".to_owned())
                .spawn_scoped(scope, || self.run(address, limits))
                .map_err(|_| TransportFailure::Connection)?
                .join()
                .map_err(|_| TransportFailure::Connection)?
        })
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
