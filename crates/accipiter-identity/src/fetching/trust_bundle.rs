//! The authorities of the operator: the PEM file that `identity.tls_trust_bundle` names
//! (IDN-2.4a).
//!
//! The file is read once, when the HTTPS client is built. Each block is parsed as an X.509
//! certificate in DER and kept only if its basic constraints say `cA` true. Nothing here checks
//! a signature: the chain, the validity, the name and the name constraints are checked by
//! `rustls` at every connection.

use std::path::Path;

use der::Decode as _;
use der::oid::AssociatedOid as _;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::{PemObject as _, SectionKind};
use x509_cert::Certificate;
use x509_cert::ext::pkix::BasicConstraints;

/// How every PEM block begins (RFC 7468, section 2).
const BLOCK_START: &[u8] = b"-----BEGIN ";

/// The file of `identity.tls_trust_bundle` is missing, cannot be read, holds no certificate, or
/// holds anything but certificates of authorities (`ACC_IDN_TRUST_BUNDLE_INVALID`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustBundleInvalid;

/// The certificates of the authorities in the file at `path`, in the order of the file.
///
/// Text outside the blocks is ignored, as RFC 7468 allows; every block must be a certificate.
///
/// # Errors
///
/// [`TrustBundleInvalid`] when the file cannot be read, holds no block, holds a block of
/// another kind, a certificate that does not parse, or one that is not of an authority.
pub fn read(path: &Path) -> Result<Vec<CertificateDer<'static>>, TrustBundleInvalid> {
    let content = std::fs::read(path).map_err(|_| TrustBundleInvalid)?;
    let blocks = content
        .split(|byte| *byte == b'\n')
        .filter(|line| line.trim_ascii_start().starts_with(BLOCK_START))
        .count();
    let mut certificates = Vec::with_capacity(blocks);
    for section in <(SectionKind, Vec<u8>)>::pem_slice_iter(&content) {
        let (kind, der) = section.map_err(|_| TrustBundleInvalid)?;
        if kind != SectionKind::Certificate || !is_authority(&der) {
            return Err(TrustBundleInvalid);
        }
        certificates.push(CertificateDer::from(der));
    }
    // A block of a kind `rustls` does not know is skipped by its reader: count them apart.
    if certificates.is_empty() || certificates.len() != blocks {
        return Err(TrustBundleInvalid);
    }
    Ok(certificates)
}

/// Whether `der` is one X.509 certificate whose basic constraints say `cA` true.
fn is_authority(der: &[u8]) -> bool {
    let Ok(certificate) = Certificate::from_der(der) else {
        return false;
    };
    certificate
        .tbs_certificate
        .extensions
        .iter()
        .flatten()
        .find(|extension| extension.extn_id == BasicConstraints::OID)
        .and_then(|extension| BasicConstraints::from_der(extension.extn_value.as_bytes()).ok())
        .is_some_and(|constraints| constraints.ca)
}
