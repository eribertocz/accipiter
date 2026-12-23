//! The HTTPS client of `accipiter admin`: `hyper` over `rustls` with the `aws-lc-rs` provider,
//! the one outbound use ENG-1.6 allows the program besides the OTLP export.
//!
//! Plain HTTP is spoken only to a loopback address: the command line checks the address (ADM-1.4),
//! and the client connects to `localhost` only at a loopback address, whatever it resolves to.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::AccessToken;
use accipiter_identity::{LoopbackTarget, loopback_targets};
use hyper::Uri;
use hyper::body::{Body as _, Incoming};
use hyper::header::{AUTHORIZATION, CONTENT_TYPE, HOST, HeaderValue};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use opentelemetry_http::Bytes;

use crate::telemetry::client::FullBody;

/// The longest time one exchange may take, the registration of a large model included.
const EXCHANGE_TIME: Duration = Duration::from_secs(300);

/// The largest answer read.
const MAXIMUM_ANSWER_BYTES: usize = 256 * 1024 * 1024;

/// The method of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpMethod {
    /// `GET`.
    Get,
    /// `POST`.
    Post,
}

/// One request to the API door.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdminRequest {
    /// The method.
    pub method: HttpMethod,
    /// The path, with its segments encoded.
    pub path: String,
    /// The JSON body, if any.
    pub body: Option<Vec<u8>>,
}

/// The answer of the API door: its status and its whole body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The status code.
    pub status: u16,
    /// The body.
    pub body: Vec<u8>,
}

/// Why no answer was obtained. It carries no address, no token and no message of the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExchangeFailure {
    /// The server could not be reached, did not answer in time, or its answer could not be read.
    Unreachable,
}

/// Sends `request` to `address` with `token` and reads the answer.
///
/// # Errors
///
/// [`ExchangeFailure::Unreachable`] when no complete answer is obtained.
pub fn exchange(
    address: &str,
    request: &AdminRequest,
    token: &AccessToken,
) -> Result<Answer, ExchangeFailure> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let connector = HttpsConnectorBuilder::new()
        .with_provider_and_native_roots(provider)
        .map_err(|_| ExchangeFailure::Unreachable)?
        .https_or_http()
        .enable_http1()
        .build();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| ExchangeFailure::Unreachable)?;
    runtime.block_on(async {
        let client = Client::builder(TokioExecutor::new()).build::<_, FullBody>(connector);
        let exchange = async {
            for (uri, host) in destinations(address).await? {
                match client.request(outgoing(uri, host, request, token)?).await {
                    Ok(response) => {
                        let status = response.status().as_u16();
                        let body = read_body(response.into_body()).await?;
                        return Ok(Answer { status, body });
                    }
                    Err(failure) if failure.is_connect() => {}
                    Err(_) => return Err(ExchangeFailure::Unreachable),
                }
            }
            Err(ExchangeFailure::Unreachable)
        };
        tokio::time::timeout(EXCHANGE_TIME, exchange)
            .await
            .map_err(|_| ExchangeFailure::Unreachable)?
    })
}

/// Where a request to `address` may connect, in the order to try, each with its `Host` header when
/// it differs from the address: for plain HTTP, the loopback addresses of its host (ADM-1.4).
async fn destinations(address: &str) -> Result<Vec<(Uri, Option<HeaderValue>)>, ExchangeFailure> {
    if address.starts_with("http://") {
        let named = |target: LoopbackTarget| (target.uri, Some(target.host));
        return Ok(loopback_targets(address)
            .await
            .into_iter()
            .map(named)
            .collect());
    }
    let uri = address.parse().map_err(|_| ExchangeFailure::Unreachable)?;
    Ok(vec![(uri, None)])
}

/// The HTTP request to `uri`: its `Host` header, if given, the token in `Authorization`, marked
/// sensitive, and the media type of a body.
fn outgoing(
    uri: Uri,
    host: Option<HeaderValue>,
    request: &AdminRequest,
    token: &AccessToken,
) -> Result<hyper::Request<FullBody>, ExchangeFailure> {
    let mut authorization = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
        .map_err(|_| ExchangeFailure::Unreachable)?;
    authorization.set_sensitive(true);
    let method = match request.method {
        HttpMethod::Get => hyper::Method::GET,
        HttpMethod::Post => hyper::Method::POST,
    };
    let mut builder = hyper::Request::builder()
        .method(method)
        .uri(uri)
        .header(AUTHORIZATION, authorization);
    if let Some(host) = host {
        builder = builder.header(HOST, host);
    }
    if request.body.is_some() {
        builder = builder.header(CONTENT_TYPE, "application/json");
    }
    let body = request.body.clone().map(Bytes::from);
    builder
        .body(FullBody(body))
        .map_err(|_| ExchangeFailure::Unreachable)
}

async fn read_body(mut body: Incoming) -> Result<Vec<u8>, ExchangeFailure> {
    let mut collected = Vec::new();
    while let Some(frame) =
        std::future::poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await
    {
        let frame = frame.map_err(|_| ExchangeFailure::Unreachable)?;
        if let Ok(data) = frame.into_data() {
            if collected.len().saturating_add(data.len()) > MAXIMUM_ANSWER_BYTES {
                return Err(ExchangeFailure::Unreachable);
            }
            collected.extend_from_slice(&data);
        }
    }
    Ok(collected)
}
