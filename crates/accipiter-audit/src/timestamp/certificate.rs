//! The certificate declared for a time-stamp service (AUD-7.7): pinned, its public key is the
//! only one a time stamp of that service verifies with, and no chain is built.

use std::fmt;

use der::Decode;
use der::asn1::ObjectIdentifier;
use x509_cert::Certificate;

/// `rsaEncryption` (RFC 8017).
const RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
/// `id-ecPublicKey` (RFC 5480).
const EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
/// `secp256r1` (RFC 5480).
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
/// `secp384r1` (RFC 5480).
const P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");

/// The kind of a pinned public key: the keys of AUD-7.7.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyKind {
    /// An RSA key.
    Rsa,
    /// An ECDSA key on P-256.
    EcdsaP256,
    /// An ECDSA key on P-384.
    EcdsaP384,
}

/// The public key of the certificate of a time-stamp service.
#[derive(Clone, PartialEq, Eq)]
pub struct PinnedCertificate {
    pub(crate) kind: KeyKind,
    /// The bytes of `subjectPublicKey`: an `RSAPublicKey`, or an uncompressed point.
    pub(crate) key: Vec<u8>,
}

/// The certificate is not an X.509 certificate in DER with an RSA, P-256 or P-384 key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CertificateRejected;

impl fmt::Display for CertificateRejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("not a certificate with an RSA, P-256 or P-384 key")
    }
}

impl std::error::Error for CertificateRejected {}

impl PinnedCertificate {
    /// The key of the certificate in `der`, read with `x509-cert` (TEC-3).
    ///
    /// # Errors
    ///
    /// [`CertificateRejected`] when it is not a certificate, or its key is of another kind.
    pub fn from_der(der: &[u8]) -> Result<Self, CertificateRejected> {
        let certificate = Certificate::from_der(der).map_err(|_| CertificateRejected)?;
        let info = certificate.tbs_certificate.subject_public_key_info;
        let curve = info
            .algorithm
            .parameters
            .as_ref()
            .and_then(|parameters| parameters.decode_as::<ObjectIdentifier>().ok());
        let kind = match (info.algorithm.oid, curve) {
            (RSA, _) => KeyKind::Rsa,
            (EC, Some(P256)) => KeyKind::EcdsaP256,
            (EC, Some(P384)) => KeyKind::EcdsaP384,
            _ => return Err(CertificateRejected),
        };
        let key = info
            .subject_public_key
            .as_bytes()
            .ok_or(CertificateRejected)?
            .to_vec();
        Ok(Self { kind, key })
    }
}

impl fmt::Debug for PinnedCertificate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PinnedCertificate")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}
