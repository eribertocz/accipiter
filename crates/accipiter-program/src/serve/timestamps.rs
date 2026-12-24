//! The time-stamp services of the seals and the copy of the seals, wired for a replica
//! (AUD-7.5, AUD-7.7, AUD-7.8, OPS-2.12).
//!
//! The certificate of each service of `[[audit.timestamps]]` is read from the secrets directory
//! at start-up and pinned: one that cannot be read, or that is not a certificate with an RSA,
//! P-256 or P-384 key, stops the start with `ACC_OPS_SECRET_INVALID` (OPS-4.1a). Requests go
//! to the `url` of the service as RFC 3161, section 3.4, describes: a `POST` of
//! `application/timestamp-query` accepting `application/timestamp-reply`; any answer but `200`
//! is a failed exchange, and the body of a `200` is checked as AUD-7.7 states. They go over `hyper`
//! and `rustls` with the `aws-lc-rs` provider and the certificate authorities of the platform,
//! within [`EXCHANGE_TIME`]. Only the request leaves: the hash of the seal and a nonce (OPS-2.7).
//! After each seal it stores, the sealer wakes the follower that asks for the time stamps and
//! writes the copy, in the background (AUD-7.5).

use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{
    AuditLog, DeclaredService, ExchangeFailed, PinnedCertificate, TimestampAuthority,
    TimestampExchange,
};
use accipiter_core::SystemRandomness;
use accipiter_core::interfaces::PortFuture;
use accipiter_storage::places::{Place, Places};
use accipiter_storage::secrets::SecretReader;
use hyper::body::Incoming;
use hyper::header::{ACCEPT, CONTENT_TYPE};
use hyper::{Method, Request, StatusCode};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use opentelemetry_http::Bytes;

use super::ServeFailure;
use super::clock::ReplicaClock;
use super::data::ReplicaSealer;
use super::secrets::failure;
use crate::configuration::TimestampServiceSettings;
use crate::telemetry::client::FullBody;

/// The longest time one exchange with a time-stamp service may take.
pub const EXCHANGE_TIME: Duration = Duration::from_secs(10);

/// The media type of a request (RFC 3161, section 3.4).
const QUERY: &str = "application/timestamp-query";
/// The media type of a response (RFC 3161, section 3.4).
const REPLY: &str = "application/timestamp-reply";
/// The largest response read: a time stamp with its certificates.
const MAXIMUM_RESPONSE_BYTES: usize = 64 * 1024;

/// The services of `settings` as verification knows them: each name with its pinned
/// certificate, read from `secrets` (AUD-7.7).
///
/// # Errors
///
/// [`ServeFailure::SecretInvalid`] or [`ServeFailure::SecretsPermissions`] when a certificate
/// cannot be read or is not one of AUD-7.7.
pub fn declared_services(
    settings: &[TimestampServiceSettings],
    secrets: &SecretReader,
) -> Result<Vec<DeclaredService>, ServeFailure> {
    settings
        .iter()
        .map(|service| {
            let der = secrets
                .certificate(&service.certificate)
                .map_err(|error| failure(&error))?;
            let certificate =
                PinnedCertificate::from_der(&der).map_err(|_| ServeFailure::SecretInvalid)?;
            Ok(DeclaredService {
                name: service.name.clone(),
                certificate,
            })
        })
        .collect()
}

/// The services of `settings`, each reached over HTTPS, or HTTP in development mode, which the
/// configuration admits only there (AUD-7.5).
///
/// # Errors
///
/// As [`declared_services`], and [`ServeFailure::CertificateAuthorities`] when the certificate
/// authorities of the platform cannot be read.
pub fn authorities(
    settings: &[TimestampServiceSettings],
    secrets: &SecretReader,
) -> Result<Vec<TimestampAuthority>, ServeFailure> {
    let declared = declared_services(settings, secrets)?;
    let mut found = Vec::with_capacity(declared.len());
    for (declared, service) in declared.into_iter().zip(settings) {
        let exchange = HttpsExchange::new(&service.url)?;
        found.push(TimestampAuthority {
            declared,
            exchange: Arc::new(exchange),
        });
    }
    Ok(found)
}

/// Starts the follower of the seals of `sealer`: the time stamps of `authorities` and the copy
/// of `places`, in the background of the current runtime (AUD-7.5, OPS-2.12). With neither,
/// nothing follows the seals.
///
/// # Errors
///
/// [`ServeFailure::AuditUnavailable`] outside a runtime.
pub(super) fn start_follower(
    audit: &AuditLog<&'static Place, ReplicaClock>,
    places: &'static Places,
    sealer: &ReplicaSealer,
    authorities: Vec<TimestampAuthority>,
) -> Result<(), ServeFailure> {
    if authorities.is_empty() && places.seals_copy().is_none() {
        return Ok(());
    }
    let follower = audit.seal_follower(
        places.seals(),
        places.seals_copy(),
        authorities,
        Arc::new(SystemRandomness::new()),
    );
    Arc::new(follower)
        .start(sealer.notice())
        .map_err(|_| ServeFailure::AuditUnavailable)
}

/// The exchange with one service at its `url` (RFC 3161, section 3.4).
struct HttpsExchange {
    connector: HttpsConnector<HttpConnector>,
    url: String,
}

impl HttpsExchange {
    fn new(url: &str) -> Result<Self, ServeFailure> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let connector = HttpsConnectorBuilder::new()
            .with_provider_and_native_roots(provider)
            .map_err(|_| ServeFailure::CertificateAuthorities)?
            .https_or_http()
            .enable_http1()
            .build();
        Ok(Self {
            connector,
            url: url.to_owned(),
        })
    }

    async fn send(&self, request: &[u8]) -> Result<Vec<u8>, ExchangeFailed> {
        let request = Request::builder()
            .method(Method::POST)
            .uri(&self.url)
            .header(CONTENT_TYPE, QUERY)
            .header(ACCEPT, REPLY)
            .body(FullBody(Some(Bytes::copy_from_slice(request))))
            .map_err(|_| ExchangeFailed)?;
        let client = Client::builder(TokioExecutor::new()).build(self.connector.clone());
        let exchange = async {
            let response = client.request(request).await.map_err(|_| ExchangeFailed)?;
            if response.status() != StatusCode::OK {
                return Err(ExchangeFailed);
            }
            read_body(response.into_body()).await
        };
        tokio::time::timeout(EXCHANGE_TIME, exchange)
            .await
            .map_err(|_| ExchangeFailed)?
    }
}

impl TimestampExchange for HttpsExchange {
    fn exchange<'a>(
        &'a self,
        request: &'a [u8],
    ) -> PortFuture<'a, Result<Vec<u8>, ExchangeFailed>> {
        Box::pin(self.send(request))
    }
}

async fn read_body(mut body: Incoming) -> Result<Vec<u8>, ExchangeFailed> {
    use hyper::body::Body as _;
    let mut collected = Vec::new();
    while let Some(frame) =
        std::future::poll_fn(|context| std::pin::Pin::new(&mut body).poll_frame(context)).await
    {
        let frame = frame.map_err(|_| ExchangeFailed)?;
        if let Ok(data) = frame.into_data() {
            if collected.len().saturating_add(data.len()) > MAXIMUM_RESPONSE_BYTES {
                return Err(ExchangeFailed);
            }
            collected.extend_from_slice(&data);
        }
    }
    Ok(collected)
}
