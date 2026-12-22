//! The request sent to a time-stamp service (AUD-7.5): a `TimeStampReq` of version 1 holding
//! only the SHA-256 of the seal's bytes, a 64-bit nonce drawn through the randomness port, and
//! `certReq = true`. Nothing of the seal, of a record or of the company leaves (OPS-2.7).

use der::Encode;
use der::asn1::{OctetString, Uint};
use x509_cert::spki::AlgorithmIdentifierOwned;

use accipiter_ports::Randomness;

use super::format::{MessageImprint, SHA256, TimeStampReq, VERSION_1};

/// A request ready to send, with the nonce its response must carry.
pub(crate) struct Request {
    /// The DER bytes of the `TimeStampReq`.
    pub(crate) bytes: Vec<u8>,
    /// The nonce.
    pub(crate) nonce: u64,
}

/// The request for the seal whose SHA-256 is `seal_hash`, with a nonce drawn from `randomness`;
/// `None` when no randomness can be drawn or the request cannot be encoded.
pub(crate) fn request(seal_hash: &[u8], randomness: &dyn Randomness) -> Option<Request> {
    let mut drawn = [0_u8; 8];
    randomness.fill(&mut drawn).ok()?;
    let nonce = u64::from_be_bytes(drawn);
    let request = TimeStampReq {
        version: VERSION_1,
        message_imprint: MessageImprint {
            hash_algorithm: AlgorithmIdentifierOwned {
                oid: SHA256,
                parameters: None,
            },
            hashed_message: OctetString::new(seal_hash).ok()?,
        },
        nonce: Some(Uint::new(&drawn).ok()?),
        cert_req: true,
    };
    Some(Request {
        bytes: request.to_der().ok()?,
        nonce,
    })
}

#[cfg(test)]
mod tests {
    use accipiter_ports::SeededRandomness;
    use der::Decode;

    use super::*;

    #[test]
    fn aud_7_5_test_case_18_the_request_holds_only_the_hash_and_the_nonce() {
        let hash = [7_u8; 32];
        let sent = request(&hash, &SeededRandomness::new(3)).unwrap();
        let read = TimeStampReq::from_der(&sent.bytes).unwrap();
        assert_eq!(read.version, 1);
        assert!(read.cert_req);
        assert_eq!(read.message_imprint.hash_algorithm.oid, SHA256);
        assert_eq!(read.message_imprint.hash_algorithm.parameters, None);
        assert_eq!(read.message_imprint.hashed_message.as_bytes(), hash);
        assert_eq!(
            read.nonce,
            Some(Uint::new(&sent.nonce.to_be_bytes()).unwrap())
        );
        let other = request(&hash, &SeededRandomness::new(4)).unwrap();
        assert_ne!(sent.nonce, other.nonce, "the nonce is drawn each time");
        assert_eq!(read.to_der().unwrap(), sent.bytes, "nothing else is sent");
    }
}
