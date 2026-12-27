//! The TLS of the door: TLS 1.3 only, HTTP/2 and HTTP/1.1 (API-2.1).

use std::fmt;
use std::sync::Arc;

use rustls::ServerConfig;
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::TlsAcceptor;

use crate::settings::TlsIdentity;

/// The protocols the door offers in ALPN, HTTP/2 first.
const PROTOCOLS: [&[u8]; 2] = [b"h2", b"http/1.1"];

/// The certificate or the private key of the door cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsError {
    /// The certificate chain is not one or more PEM certificates.
    Certificate,
    /// The private key is not one PEM private key.
    PrivateKey,
    /// The key does not match the certificate, or TLS cannot be configured with them.
    Configuration,
}

impl fmt::Display for TlsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Certificate => "the TLS certificate chain cannot be read",
            Self::PrivateKey => "the TLS private key cannot be read",
            Self::Configuration => "TLS cannot be configured with this certificate and key",
        })
    }
}

impl std::error::Error for TlsError {}

/// The acceptor of TLS 1.3 connections with `identity`, with the `aws-lc-rs` provider only
/// (TEC-3.1). Earlier versions are refused (API-2.1).
pub(crate) fn acceptor(identity: &TlsIdentity) -> Result<TlsAcceptor, TlsError> {
    let chain = CertificateDer::pem_slice_iter(identity.certificate_chain())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| TlsError::Certificate)?;
    if chain.is_empty() {
        return Err(TlsError::Certificate);
    }
    let key =
        PrivateKeyDer::from_pem_slice(identity.private_key()).map_err(|_| TlsError::PrivateKey)?;
    let mut config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| TlsError::Configuration)?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|_| TlsError::Configuration)?;
    config.alpn_protocols = PROTOCOLS.iter().map(|protocol| protocol.to_vec()).collect();
    Ok(TlsAcceptor::from(Arc::new(config)))
}
