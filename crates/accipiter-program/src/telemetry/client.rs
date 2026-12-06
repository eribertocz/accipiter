//! The HTTPS client of the OTLP export: `hyper` over `rustls` with the `aws-lc-rs` provider
//! (ENG-1.6, TEC-3.1).
//!
//! The exporters of `opentelemetry-otlp` call it from their own threads, never from the
//! request path. Each exchange runs on a thread of its own with a single-threaded runtime, and
//! is bounded by [`EXCHANGE_TIME`], so that an unreachable or hanging destination only delays
//! the next export (OPS-5.5).

use std::convert::Infallible;
use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use hyper::body::{Body, Frame, Incoming, SizeHint};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use opentelemetry_http::{Bytes, HttpClient, HttpError, Request, Response};

/// The longest time one export may take.
pub const EXCHANGE_TIME: Duration = Duration::from_secs(10);

/// The largest response body read; a collector answers with a short status message.
const MAXIMUM_RESPONSE_BYTES: usize = 64 * 1024;

/// Whether the client speaks plain HTTP as well (development mode only, OPS-5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    /// HTTPS only.
    HttpsOnly,
    /// HTTPS or plain HTTP.
    HttpsOrHttp,
}

/// Why an export obtained no response. No variant carries an address or a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExchangeFailure {
    /// The certificate authorities of the platform cannot be read.
    CertificateAuthorities,
    /// The destination did not answer in time.
    TimedOut,
    /// The destination could not be reached, or the exchange failed.
    Connection,
    /// The response was larger than the client reads.
    TooLarge,
}

impl fmt::Display for ExchangeFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CertificateAuthorities => "the certificate authorities cannot be read",
            Self::TimedOut => "the telemetry destination did not answer in time",
            Self::Connection => "the telemetry destination could not be reached",
            Self::TooLarge => "the answer of the telemetry destination is too large",
        })
    }
}

impl std::error::Error for ExchangeFailure {}

/// The whole body of one request: of an export, and of `accipiter admin` (ADM-1.4).
pub struct FullBody(pub Option<Bytes>);

impl Body for FullBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.0.take().map(|bytes| Ok(Frame::data(bytes))))
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        let length = self.0.as_ref().map_or(0, Bytes::len);
        SizeHint::with_exact(u64::try_from(length).unwrap_or(u64::MAX))
    }
}

/// The client handed to the three OTLP exporters.
#[derive(Clone)]
pub struct TelemetryClient {
    connector: HttpsConnector<HttpConnector>,
    exchange_time: Duration,
}

impl fmt::Debug for TelemetryClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TelemetryClient")
            .finish_non_exhaustive()
    }
}

impl TelemetryClient {
    /// The client with the certificate authorities of the platform, bounded by
    /// `exchange_time`.
    ///
    /// # Errors
    ///
    /// [`ExchangeFailure::CertificateAuthorities`] when they cannot be read.
    pub fn new(scheme: Scheme, exchange_time: Duration) -> Result<Self, ExchangeFailure> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = HttpsConnectorBuilder::new()
            .with_provider_and_native_roots(provider)
            .map_err(|_| ExchangeFailure::CertificateAuthorities)?;
        let builder = match scheme {
            Scheme::HttpsOnly => builder.https_only(),
            Scheme::HttpsOrHttp => builder.https_or_http(),
        };
        Ok(Self {
            connector: builder.enable_http1().build(),
            exchange_time,
        })
    }

    /// Sends `request` on a thread of its own and waits for its response.
    fn send_blocking(&self, request: Request<Bytes>) -> Result<Response<Bytes>, ExchangeFailure> {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("accipiter-telemetry".to_owned())
                .spawn_scoped(scope, || self.run(request))
                .map_err(|_| ExchangeFailure::Connection)?
                .join()
                .map_err(|_| ExchangeFailure::Connection)?
        })
    }

    fn run(&self, request: Request<Bytes>) -> Result<Response<Bytes>, ExchangeFailure> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| ExchangeFailure::Connection)?;
        let exchange = exchange(self.connector.clone(), request);
        runtime
            .block_on(async { tokio::time::timeout(self.exchange_time, exchange).await })
            .map_err(|_| ExchangeFailure::TimedOut)?
    }
}

async fn exchange(
    connector: HttpsConnector<HttpConnector>,
    request: Request<Bytes>,
) -> Result<Response<Bytes>, ExchangeFailure> {
    let client = Client::builder(TokioExecutor::new()).build::<_, FullBody>(connector);
    let request = request.map(|body| FullBody(Some(body)));
    let response = client
        .request(request)
        .await
        .map_err(|_| ExchangeFailure::Connection)?;
    let (parts, body) = response.into_parts();
    let body = read_body(body).await?;
    Ok(Response::from_parts(parts, body))
}

async fn read_body(mut body: Incoming) -> Result<Bytes, ExchangeFailure> {
    let mut collected = Vec::new();
    while let Some(frame) = poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await {
        let frame = frame.map_err(|_| ExchangeFailure::Connection)?;
        if let Ok(data) = frame.into_data() {
            if collected.len().saturating_add(data.len()) > MAXIMUM_RESPONSE_BYTES {
                return Err(ExchangeFailure::TooLarge);
            }
            collected.extend_from_slice(&data);
        }
    }
    Ok(Bytes::from(collected))
}

/// The trait of `opentelemetry-http`, written out as its `async_trait` form, so that the crate
/// `async-trait` is not a dependency of Accipiter (decision 0068).
impl HttpClient for TelemetryClient {
    fn send_bytes<'life0, 'async_trait>(
        &'life0 self,
        request: Request<Bytes>,
    ) -> Pin<Box<dyn Future<Output = Result<Response<Bytes>, HttpError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.send_blocking(request)
                .map_err(|failure| Box::new(failure) as HttpError)
        })
    }
}
