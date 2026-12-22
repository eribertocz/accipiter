//! `accipiter probe` (ADM-10.2): asks `GET /readyz` of the API door the configuration declares,
//! for a supervisor that has no HTTP client of its own.
//!
//! It exits with status 0 when the answer is 200 and with status 1 in every other case, prints
//! nothing, reads no secret and writes nothing. It connects to the address of the door on this
//! machine, so in `direct` mode it does not verify the certificate: it sends no secret and reads
//! only a status code.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};

use crate::configuration::{
    DoorDeclaration, TlsDeclaration, load_without_secrets, reference_schema,
};
use crate::telemetry::client::FullBody;

/// The longest wait for the answer, connection included (ADM-10.2).
const PROBE_TIME: Duration = Duration::from_secs(4);

/// The status of the probe of the door that `files` declare.
pub fn run(files: &[PathBuf]) -> u8 {
    u8::from(ready(files) != Some(true))
}

/// Whether the door answers 200; `None` when it cannot be asked.
fn ready(files: &[PathBuf]) -> Option<bool> {
    let configuration = load_without_secrets(files, &reference_schema().schema).ok()?;
    let DoorDeclaration::On(door) = &configuration.door else {
        return None;
    };
    let scheme = match door.tls {
        TlsDeclaration::Direct { .. } => "https",
        TlsDeclaration::Upstream { .. } => "http",
    };
    let address = format!("{scheme}://{}/readyz", reachable(door.listen));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let status = runtime
        .block_on(async { tokio::time::timeout(PROBE_TIME, status(&address)).await })
        .ok()??;
    Some(status == hyper::StatusCode::OK)
}

/// `address`, with the loopback address of its family in place of an unspecified one.
const fn reachable(address: SocketAddr) -> SocketAddr {
    let ip = match address.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, address.port())
}

/// The status of the answer to `GET` of `address`; `None` when there is none.
async fn status(address: &str) -> Option<hyper::StatusCode> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
        .with_no_client_auth();
    let connector = HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_or_http()
        .enable_http1()
        .build();
    let request = hyper::Request::get(address).body(FullBody(None)).ok()?;
    let client = Client::builder(TokioExecutor::new()).build::<_, FullBody>(connector);
    let answer = client.request(request).await.ok()?;
    Some(answer.status())
}

/// Accepts any certificate: the probe sends no secret and reads only a status code (ADM-10.2).
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_10_2_an_unspecified_address_becomes_the_loopback_of_its_family() {
        for (declared, asked) in [
            ("0.0.0.0:8443", "127.0.0.1:8443"),
            ("[::]:8443", "[::1]:8443"),
            ("192.0.2.7:8443", "192.0.2.7:8443"),
            ("[2001:db8::7]:1", "[2001:db8::7]:1"),
        ] {
            let declared: SocketAddr = declared.parse().unwrap();
            assert_eq!(reachable(declared).to_string(), asked);
        }
    }
}
