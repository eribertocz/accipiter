//! The checks of a time-stamp response (AUD-7.7), in their order: the status `granted`, the CMS
//! signature with the pinned key, the signed `messageDigest` against the `TSTInfo`, the message
//! imprint and the nonce, and `genTime` against the clock. Signatures are verified with
//! `aws-lc-rs` (TEC-3.1); the formats are read with `der`, `x509-cert` and `cms` (TEC-3).

use aws_lc_rs::digest::{self, Algorithm, SHA256 as DIGEST_SHA256, SHA384 as DIGEST_SHA384};
use aws_lc_rs::signature::{self, UnparsedPublicKey, VerificationAlgorithm};
use cms::signed_data::{SignedData, SignerInfo};
use der::asn1::{ObjectIdentifier, OctetString, Uint};
use der::{Decode, Encode};

use super::certificate::{KeyKind, PinnedCertificate};
use super::format::{
    GRANTED, MESSAGE_DIGEST, SHA256, SHA384, SIGNED_DATA, TST_INFO, TimeStampResp, TstInfo,
    gen_time,
};

/// `rsaEncryption`: PKCS #1 v1.5 with the digest algorithm of the signer.
const RSA_ENCRYPTION: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
/// `sha256WithRSAEncryption`.
const RSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11");
/// `sha384WithRSAEncryption`.
const RSA_SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.12");
/// `id-RSASSA-PSS`, with the digest algorithm of the signer.
const RSA_PSS: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.10");
/// `ecdsa-with-SHA256`.
const ECDSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");
/// `ecdsa-with-SHA384`.
const ECDSA_SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.3");

/// How far `genTime` may be from the replica's clock, in seconds (AUD-7.7).
pub(crate) const CLOCK_TOLERANCE_SECONDS: u64 = 300;

/// Why a response is refused, in the order of the checks. It names no content (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The response or its token does not read as RFC 3161 and CMS describe them.
    Malformed,
    /// The status is not `granted`.
    NotGranted,
    /// The signature does not verify with the pinned key, or uses another algorithm.
    Signature,
    /// The signed `messageDigest` is not the digest of the `TSTInfo`.
    MessageDigest,
    /// The message imprint is not the SHA-256 of the seal.
    Imprint,
    /// The nonce is not the one sent.
    Nonce,
    /// `genTime` is more than 300 seconds from the replica's clock.
    Clock,
}

impl Refusal {
    /// The name of the refusal, for the technical log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::NotGranted => "not_granted",
            Self::Signature => "signature",
            Self::MessageDigest => "message_digest",
            Self::Imprint => "imprint",
            Self::Nonce => "nonce",
            Self::Clock => "clock",
        }
    }
}

/// What a response must match: the SHA-256 of the seal, and, when the response was just asked
/// for, the nonce sent and the replica's clock in seconds since 1970-01-01 UTC. Verification of
/// a stored time stamp checks neither (AUD-7.8).
pub(crate) struct Expected<'a> {
    pub(crate) seal_hash: &'a [u8],
    pub(crate) nonce: Option<u64>,
    pub(crate) now_seconds: Option<u64>,
}

/// Checks the response `bytes` against the key of `certificate` and `expected` (AUD-7.7).
pub(crate) fn check(
    bytes: &[u8],
    certificate: &PinnedCertificate,
    expected: &Expected<'_>,
) -> Result<(), Refusal> {
    let response = TimeStampResp::from_der(bytes).map_err(|_| Refusal::Malformed)?;
    if response.status.status != GRANTED {
        return Err(Refusal::NotGranted);
    }
    let token = response.time_stamp_token.ok_or(Refusal::Malformed)?;
    if token.content_type != SIGNED_DATA {
        return Err(Refusal::Malformed);
    }
    let data: SignedData = token.content.decode_as().map_err(|_| Refusal::Malformed)?;
    if data.encap_content_info.econtent_type != TST_INFO {
        return Err(Refusal::Malformed);
    }
    let content: OctetString = data
        .encap_content_info
        .econtent
        .as_ref()
        .ok_or(Refusal::Malformed)?
        .decode_as()
        .map_err(|_| Refusal::Malformed)?;
    let mut infos = data.signer_infos.0.iter();
    let (Some(signer), None) = (infos.next(), infos.next()) else {
        return Err(Refusal::Malformed);
    };
    verify_signature(signer, certificate)?;
    check_message_digest(signer, content.as_bytes())?;
    let info = TstInfo::from_der(content.as_bytes()).map_err(|_| Refusal::Malformed)?;
    check_info(&info, expected)
}

/// The digest of the object identifier `oid`: SHA-256 or SHA-384.
fn digest_of(oid: ObjectIdentifier) -> Result<&'static Algorithm, Refusal> {
    match oid {
        SHA256 => Ok(&DIGEST_SHA256),
        SHA384 => Ok(&DIGEST_SHA384),
        _ => Err(Refusal::Signature),
    }
}

/// Verifies the signature of `signer` over the DER form of its signed attributes, with the
/// pinned key (RFC 5652, section 5.4).
fn verify_signature(signer: &SignerInfo, certificate: &PinnedCertificate) -> Result<(), Refusal> {
    let attributes = signer.signed_attrs.as_ref().ok_or(Refusal::Malformed)?;
    let message = attributes.to_der().map_err(|_| Refusal::Malformed)?;
    let digest = digest_of(signer.digest_alg.oid)?;
    let algorithm = algorithm(certificate.kind, signer.signature_algorithm.oid, digest)
        .ok_or(Refusal::Signature)?;
    UnparsedPublicKey::new(algorithm, &certificate.key)
        .verify(&message, signer.signature.as_bytes())
        .map_err(|_| Refusal::Signature)
}

/// The algorithm of `aws-lc-rs` for a key of `kind` and the signature algorithm `oid`, whose
/// digest, when it names none, is `digest` (AUD-7.7).
fn algorithm(
    kind: KeyKind,
    oid: ObjectIdentifier,
    digest: &'static Algorithm,
) -> Option<&'static dyn VerificationAlgorithm> {
    let sha384 = digest == &DIGEST_SHA384;
    let chosen: &'static dyn VerificationAlgorithm = match (kind, oid) {
        (KeyKind::Rsa, RSA_SHA384) => &signature::RSA_PKCS1_2048_8192_SHA384,
        (KeyKind::Rsa, RSA_ENCRYPTION) if sha384 => &signature::RSA_PKCS1_2048_8192_SHA384,
        (KeyKind::Rsa, RSA_SHA256 | RSA_ENCRYPTION) => &signature::RSA_PKCS1_2048_8192_SHA256,
        (KeyKind::Rsa, RSA_PSS) if sha384 => &signature::RSA_PSS_2048_8192_SHA384,
        (KeyKind::Rsa, RSA_PSS) => &signature::RSA_PSS_2048_8192_SHA256,
        (KeyKind::EcdsaP256, ECDSA_SHA256) => &signature::ECDSA_P256_SHA256_ASN1,
        (KeyKind::EcdsaP256, ECDSA_SHA384) => &signature::ECDSA_P256_SHA384_ASN1,
        (KeyKind::EcdsaP384, ECDSA_SHA256) => &signature::ECDSA_P384_SHA256_ASN1,
        (KeyKind::EcdsaP384, ECDSA_SHA384) => &signature::ECDSA_P384_SHA384_ASN1,
        _ => return None,
    };
    Some(chosen)
}

/// Checks that the one signed `messageDigest` is the digest of `content`, the `TSTInfo`.
fn check_message_digest(signer: &SignerInfo, content: &[u8]) -> Result<(), Refusal> {
    let attributes = signer.signed_attrs.as_ref().ok_or(Refusal::Malformed)?;
    let mut found = attributes
        .iter()
        .filter(|attribute| attribute.oid == MESSAGE_DIGEST);
    let (Some(attribute), None) = (found.next(), found.next()) else {
        return Err(Refusal::MessageDigest);
    };
    let mut values = attribute.values.iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return Err(Refusal::MessageDigest);
    };
    let claimed: OctetString = value.decode_as().map_err(|_| Refusal::MessageDigest)?;
    let digest = digest_of(signer.digest_alg.oid)?;
    if digest::digest(digest, content).as_ref() == claimed.as_bytes() {
        Ok(())
    } else {
        Err(Refusal::MessageDigest)
    }
}

/// Checks the message imprint, the nonce and `genTime` of `info`.
fn check_info(info: &TstInfo, expected: &Expected<'_>) -> Result<(), Refusal> {
    let imprint = &info.message_imprint;
    if imprint.hash_algorithm.oid != SHA256
        || imprint.hashed_message.as_bytes() != expected.seal_hash
    {
        return Err(Refusal::Imprint);
    }
    if let Some(nonce) = expected.nonce {
        let sent = Uint::new(&nonce.to_be_bytes()).map_err(|_| Refusal::Nonce)?;
        if info.nonce.as_ref() != Some(&sent) {
            return Err(Refusal::Nonce);
        }
    }
    if let Some(now) = expected.now_seconds {
        let time = gen_time(&info.gen_time).ok_or(Refusal::Malformed)?;
        if time.abs_diff(now) > CLOCK_TOLERANCE_SECONDS {
            return Err(Refusal::Clock);
        }
    }
    Ok(())
}
