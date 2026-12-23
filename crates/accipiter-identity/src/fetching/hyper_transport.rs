//! The real HTTPS client: `hyper` over `rustls` with the `aws-lc-rs` provider (TEC-3).
//!
//! It trusts the certificate authorities of the platform and, when `identity.tls_trust_bundle`
//! names a file, those of the file too, in one root store (IDN-2.4a). Every check of `rustls`
//! applies in every mode: chain, validity, the name of the address and the name constraints of
//! the authority.
//!
//! Each request runs on its own thread with its own single-threaded runtime, so that the
//! synchronous key source can wait for it from any caller, inside an asynchronous runtime or not.

use std::convert::Infallible;
use std::fmt;
use std::future::poll_fn;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use accipiter_contracts::codes::StartupCode;
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::header::{self, HeaderValue};
use hyper::{Response, Uri};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};

use super::loopback::{LoopbackTarget, Resolve, resolved_targets, system};
use super::trust_bundle;
use super::{FetchLimits, FormPost, HttpsResponse, HttpsTransport, TransportFailure};
use crate::installation_transport::{InstallationTransport, is_plain_http};

/// The content type of the introspection form (RFC 7662, section 2.1).
const FORM_CONTENT_TYPE: &str = "application/x-www-form-urlencoded";

/// The content type of the introspection response (RFC 7662, section 2.2).
const JSON_CONTENT_TYPE: &str = "application/json";

/// The HTTPS client cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HyperTransportError {
    /// The certificate authorities of the platform cannot be read.
    RootCertificatesUnavailable,
    /// The file of `identity.tls_trust_bundle` is missing, cannot be read, or holds anything
    /// but certificates of authorities (IDN-2.4a).
    TrustBundleInvalid,
}

impl HyperTransportError {
    /// The code that stops the start, if the registry has one: `ACC_IDN_TRUST_BUNDLE_INVALID`
    /// for the file of the operator (IDN-2.4a); none for the authorities of the platform.
    #[must_use]
    pub const fn startup_code(self) -> Option<StartupCode> {
        match self {
            Self::RootCertificatesUnavailable => None,
            Self::TrustBundleInvalid => Some(StartupCode::IdnTrustBundleInvalid),
        }
    }
}

impl fmt::Display for HyperTransportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::RootCertificatesUnavailable => {
                "the certificate authorities of the platform cannot be read"
            }
            Self::TrustBundleInvalid => "the file of trusted authorities is not valid",
        })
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
    mode: InstallationTransport,
    resolve: Resolve,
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
    /// Builds the client with the certificate authorities of the platform and, with
    /// `trust_bundle`, those of that file (IDN-2.4a). It speaks plain HTTP only to the addresses
    /// `mode` permits (IDN-2.4), and with plain HTTP on one computer only to a loopback address
    /// (IDN-2.4c); every certificate check still applies to HTTPS.
    ///
    /// # Errors
    ///
    /// [`HyperTransportError::TrustBundleInvalid`] when the file of `trust_bundle` is not valid,
    /// checked first; [`HyperTransportError::RootCertificatesUnavailable`] when the
    /// certificate authorities of the platform cannot be read.
    pub fn new(
        mode: InstallationTransport,
        trust_bundle: Option<&Path>,
    ) -> Result<Self, HyperTransportError> {
        let roots = root_store(trust_bundle)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let configuration = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| HyperTransportError::RootCertificatesUnavailable)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let builder = HttpsConnectorBuilder::new().with_tls_config(configuration);
        let builder = match mode {
            InstallationTransport::Https => builder.https_only(),
            InstallationTransport::OneComputer | InstallationTransport::Development => {
                builder.https_or_http()
            }
        };
        Ok(Self {
            connector: builder.enable_http1().build(),
            mode,
            resolve: system,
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
        let exchange = self.exchange(address, outgoing, limits.maximum_body_bytes);
        runtime
            .block_on(async { tokio::time::timeout(limits.total_time, exchange).await })
            .map_err(|_| TransportFailure::TimedOut)?
    }

    /// Sends the request to the first destination of `address` that accepts the connection, and
    /// reads the response.
    async fn exchange(
        &self,
        address: &str,
        outgoing: &Outgoing<'_>,
        maximum_body_bytes: usize,
    ) -> Result<HttpsResponse, TransportFailure> {
        for destination in self.destinations(address).await? {
            let request = request(&destination, outgoing)?;
            let client = Client::builder(TokioExecutor::new())
                .build::<_, RequestBody>(self.connector.clone());
            match client.request(request).await {
                Ok(response) => return received(response, maximum_body_bytes).await,
                Err(failure) if failure.is_connect() => {}
                Err(_) => return Err(TransportFailure::Connection),
            }
        }
        Err(TransportFailure::Connection)
    }

    /// Where a request to `address` may connect: nowhere when the transport of the installation
    /// does not permit the address (IDN-2.4), and only to loopback addresses when it is plain
    /// HTTP on one computer (IDN-2.4c).
    async fn destinations(&self, address: &str) -> Result<Vec<Destination>, TransportFailure> {
        if !self.mode.permits(address) {
            return Err(TransportFailure::Connection);
        }
        if self.mode == InstallationTransport::OneComputer && is_plain_http(address) {
            let targets = resolved_targets(address, self.resolve).await;
            return Ok(targets.into_iter().map(Destination::from).collect());
        }
        let uri = address.parse().map_err(|_| TransportFailure::Connection)?;
        Ok(vec![Destination { uri, host: None }])
    }
}

/// Where one request goes: its address, and its `Host` header when it differs from it.
struct Destination {
    uri: Uri,
    host: Option<HeaderValue>,
}

impl From<LoopbackTarget> for Destination {
    fn from(target: LoopbackTarget) -> Self {
        Self {
            uri: target.uri,
            host: Some(target.host),
        }
    }
}

/// One root store: the authorities of the platform, read as `hyper-rustls` reads them, and
/// those of `trust_bundle`, if any (IDN-2.4a).
fn root_store(trust_bundle: Option<&Path>) -> Result<RootCertStore, HyperTransportError> {
    let operator: Vec<CertificateDer<'static>> = match trust_bundle {
        Some(path) => {
            trust_bundle::read(path).map_err(|_| HyperTransportError::TrustBundleInvalid)?
        }
        None => Vec::new(),
    };
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if roots.is_empty() {
        return Err(HyperTransportError::RootCertificatesUnavailable);
    }
    for certificate in operator {
        roots
            .add(certificate)
            .map_err(|_| HyperTransportError::TrustBundleInvalid)?;
    }
    Ok(roots)
}

/// The request to `destination`: a `GET` with no header of its own, or the `POST` of a form with
/// its `Authorization` header, marked sensitive, and its content type.
fn request(
    destination: &Destination,
    outgoing: &Outgoing<'_>,
) -> Result<hyper::Request<RequestBody>, TransportFailure> {
    let uri = destination.uri.clone();
    let mut request = match outgoing {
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
    }
    .map_err(|_| TransportFailure::Connection)?;
    if let Some(host) = &destination.host {
        request.headers_mut().insert(header::HOST, host.clone());
    }
    Ok(request)
}

/// Reads `response`.
async fn received(
    response: Response<Incoming>,
    maximum_body_bytes: usize,
) -> Result<HttpsResponse, TransportFailure> {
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
mod tests;
