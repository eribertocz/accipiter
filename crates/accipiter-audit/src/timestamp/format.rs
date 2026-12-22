//! The ASN.1 forms of RFC 3161 that the time stamps of the seals use, declared for the decoder
//! and encoder of `der` (TEC-3): Accipiter writes no parser of its own (AUD-7.7).

use der::asn1::{GeneralizedTime, Int, ObjectIdentifier, OctetString, Uint};
use der::{Any, Decode, Encode, Sequence, Tag, Tagged};
use x509_cert::ext::Extensions;
use x509_cert::spki::AlgorithmIdentifierOwned;

/// `id-sha256` (RFC 5754).
pub(crate) const SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
/// `id-sha384` (RFC 5754).
pub(crate) const SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.2");
/// `id-signedData` (RFC 5652).
pub(crate) const SIGNED_DATA: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2");
/// `id-ct-TSTInfo` (RFC 3161).
pub(crate) const TST_INFO: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.1.4");
/// `id-messageDigest` (RFC 5652).
pub(crate) const MESSAGE_DIGEST: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.4");

/// The version of a `TimeStampReq` and of a `TSTInfo`.
pub(crate) const VERSION_1: u8 = 1;
/// The status `granted` of a `PKIStatusInfo`.
pub(crate) const GRANTED: u8 = 0;

/// `MessageImprint`: the hash algorithm and the hash of what is stamped.
#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
pub(crate) struct MessageImprint {
    /// `hashAlgorithm`.
    pub(crate) hash_algorithm: AlgorithmIdentifierOwned,
    /// `hashedMessage`.
    pub(crate) hashed_message: OctetString,
}

/// `TimeStampReq`, as Accipiter sends it: version 1, no policy, no extensions (AUD-7.5).
#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
pub(crate) struct TimeStampReq {
    /// `version`.
    pub(crate) version: u8,
    /// `messageImprint`.
    pub(crate) message_imprint: MessageImprint,
    /// `nonce`.
    pub(crate) nonce: Option<Uint>,
    /// `certReq`.
    #[asn1(default = "Default::default")]
    pub(crate) cert_req: bool,
}

/// `PKIStatusInfo`: only `status` is read.
#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
pub(crate) struct PkiStatusInfo {
    /// `status`.
    pub(crate) status: u8,
    /// `statusString`.
    pub(crate) status_string: Option<Vec<Any>>,
    /// `failInfo`.
    pub(crate) fail_info: Option<der::asn1::BitString>,
}

/// `TimeStampResp`: the status and, when granted, the token, a CMS `ContentInfo`.
#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
pub(crate) struct TimeStampResp {
    /// `status`.
    pub(crate) status: PkiStatusInfo,
    /// `timeStampToken`.
    pub(crate) time_stamp_token: Option<cms::content_info::ContentInfo>,
}

/// `Accuracy`: read, never checked.
#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
pub(crate) struct Accuracy {
    /// `seconds`.
    pub(crate) seconds: Option<Int>,
    /// `millis`.
    #[asn1(context_specific = "0", tag_mode = "IMPLICIT", optional = "true")]
    pub(crate) millis: Option<Int>,
    /// `micros`.
    #[asn1(context_specific = "1", tag_mode = "IMPLICIT", optional = "true")]
    pub(crate) micros: Option<Int>,
}

/// `TSTInfo`, the signed content of a time stamp. `genTime` is kept as it came, since RFC 3161
/// allows fractions of a second that DER `GeneralizedTime` refuses ([`gen_time`]).
#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
pub(crate) struct TstInfo {
    /// `version`.
    pub(crate) version: u8,
    /// `policy`.
    pub(crate) policy: ObjectIdentifier,
    /// `messageImprint`.
    pub(crate) message_imprint: MessageImprint,
    /// `serialNumber`.
    pub(crate) serial_number: Int,
    /// `genTime`.
    pub(crate) gen_time: Any,
    /// `accuracy`.
    pub(crate) accuracy: Option<Accuracy>,
    /// `ordering`.
    #[asn1(default = "Default::default")]
    pub(crate) ordering: bool,
    /// `nonce`.
    pub(crate) nonce: Option<Uint>,
    /// `tsa`.
    #[asn1(context_specific = "0", tag_mode = "EXPLICIT", optional = "true")]
    pub(crate) tsa: Option<Any>,
    /// `extensions`.
    #[asn1(context_specific = "1", tag_mode = "IMPLICIT", optional = "true")]
    pub(crate) extensions: Option<Extensions>,
}

/// The instant of `genTime`, in seconds since 1970-01-01 UTC. Fractions of a second, which
/// RFC 3161 allows, are dropped before `der` reads the rest; `None` when it is not a
/// `GeneralizedTime`.
pub(crate) fn gen_time(value: &Any) -> Option<u64> {
    if value.tag() != Tag::GeneralizedTime {
        return None;
    }
    let text = std::str::from_utf8(value.value()).ok()?;
    let whole = match text.split_once('.') {
        Some((seconds, fraction)) => {
            let digits = fraction.strip_suffix('Z')?;
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            format!("{seconds}Z")
        }
        None => text.to_owned(),
    };
    let encoded = Any::new(Tag::GeneralizedTime, whole.into_bytes())
        .ok()?
        .to_der()
        .ok()?;
    let time = GeneralizedTime::from_der(&encoded).ok()?;
    Some(time.to_unix_duration().as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> Option<u64> {
        gen_time(&Any::new(Tag::GeneralizedTime, text.as_bytes()).unwrap())
    }

    #[test]
    fn aud_7_7_gen_time_is_read_with_or_without_fractions() {
        assert_eq!(time("20261221120000Z"), Some(1_797_854_400));
        assert_eq!(time("20261221120000.125Z"), Some(1_797_854_400));
        assert_eq!(time("20261221120000.Z"), None);
        assert_eq!(time("20261221120000"), None);
        assert_eq!(
            gen_time(&Any::new(Tag::UtcTime, b"261221120000Z".as_slice()).unwrap()),
            None
        );
    }
}
