//! The object of a seal (AUD-7.1a): `seals/<seal number>.json`, the RFC 8785 canonical form of
//! a signed `accipiter.audit_seal` document.

use std::num::NonZeroU64;

use serde_json::{Map, Value, json};

use accipiter_contracts::base64::{self, Encoding};
use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::documents::audit_seal::AuditSeal;
use accipiter_contracts::read_value;
use accipiter_ports::{AuditError, ObjectKey, UtcTimestamp};

use super::key::SealKey;
use crate::time::record_time;

/// The `contract` of every seal.
const CONTRACT: &str = "accipiter.audit_seal";
/// The `contract_version` this component writes.
const CONTRACT_VERSION: &str = "1.0.0";
/// The first segment of every seal key.
pub(crate) const PREFIX: &str = "seals";
/// The extension of the object of a seal; time stamps beside it have their own (AUD-7.5).
const EXTENSION: &str = ".json";
/// The digits of a seal number in its key.
const NUMBER_DIGITS: usize = 20;

/// The state of one chain a seal covers: its last record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChainHead {
    /// The `chain_id` of the chain.
    pub(crate) chain_id: String,
    /// The sequence number of its last record.
    pub(crate) seq: u64,
    /// The hash of its last record.
    pub(crate) hash: String,
}

/// A seal to write: its number, the hash of the previous one, its instant and its chains in
/// ascending order of `chain_id`.
pub(crate) struct NewSeal<'a> {
    pub(crate) number: NonZeroU64,
    pub(crate) prev_seal_hash: Option<&'a str>,
    pub(crate) time: UtcTimestamp,
    pub(crate) chains: &'a [ChainHead],
}

/// The prefix of every seal key.
pub(crate) fn seals_prefix() -> Result<ObjectKey, AuditError> {
    ObjectKey::new(PREFIX).ok_or(AuditError::Internal)
}

/// The key of the seal `number`: `seals/<number>.json`, the number in 20 decimal digits with
/// leading zeros (AUD-7.1a).
pub(crate) fn seal_key(number: NonZeroU64) -> Result<ObjectKey, AuditError> {
    ObjectKey::new(&format!("{PREFIX}/{number:020}{EXTENSION}")).ok_or(AuditError::Internal)
}

/// The seal number of `key`, when it is the key of a seal; `None` for any other object of the
/// seals place, such as a time stamp.
pub(crate) fn number_of(key: &ObjectKey) -> Option<NonZeroU64> {
    let digits = key
        .as_str()
        .strip_prefix(PREFIX)?
        .strip_prefix('/')?
        .strip_suffix(EXTENSION)?;
    let well_formed =
        digits.len() == NUMBER_DIGITS && digits.bytes().all(|byte| byte.is_ascii_digit());
    well_formed.then(|| digits.parse().ok()).flatten()
}

/// The extension of a time stamp beside its seal (AUD-7.5).
const TIMESTAMP_EXTENSION: &str = ".tsr";

/// The key of the time stamp of the seal `number` by the service `service`:
/// `seals/<number>.<service>.tsr`, the number in 20 digits as for the seal (AUD-7.5).
pub(crate) fn timestamp_key(number: NonZeroU64, service: &str) -> Result<ObjectKey, AuditError> {
    ObjectKey::new(&format!(
        "{PREFIX}/{number:020}.{service}{TIMESTAMP_EXTENSION}"
    ))
    .ok_or(AuditError::Internal)
}

/// The seal number and the service of `key`, when it is the key of a time stamp.
pub(crate) fn timestamp_of(key: &ObjectKey) -> Option<(NonZeroU64, &str)> {
    let rest = key
        .as_str()
        .strip_prefix(PREFIX)?
        .strip_prefix('/')?
        .strip_suffix(TIMESTAMP_EXTENSION)?;
    let (digits, service) = rest.split_once('.')?;
    let well_formed = digits.len() == NUMBER_DIGITS
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && !service.is_empty()
        && !service.contains('.');
    let number = well_formed.then(|| digits.parse().ok()).flatten()?;
    Some((number, service))
}

/// The canonical bytes of `seal`, signed with `key` (AUD-7.1a): `signature` is the Ed25519
/// signature, in standard base64, of the canonical form of the document without it. No
/// `tsa_token` is written (AUD-7.5).
pub(crate) fn write(seal: &NewSeal<'_>, key: &SealKey) -> Result<Vec<u8>, AuditError> {
    let chains: Vec<Value> = seal
        .chains
        .iter()
        .map(|head| json!({ "chain_id": head.chain_id, "seq": head.seq, "hash": head.hash }))
        .collect();
    let mut document = Map::new();
    document.insert("contract".to_owned(), json!(CONTRACT));
    document.insert("contract_version".to_owned(), json!(CONTRACT_VERSION));
    document.insert("seal_seq".to_owned(), json!(seal.number.get()));
    document.insert("prev_seal_hash".to_owned(), json!(seal.prev_seal_hash));
    document.insert("time".to_owned(), json!(record_time(seal.time)));
    document.insert("chains".to_owned(), Value::Array(chains));
    document.insert("kid".to_owned(), json!(key.kid()));
    let unsigned = canonical(&document)?;
    let signature = base64::encode(&key.sign(unsigned.as_bytes()), Encoding::StandardPadded);
    document.insert("signature".to_owned(), json!(signature));
    Ok(canonical(&document)?.into_bytes())
}

fn canonical(document: &Map<String, Value>) -> Result<String, AuditError> {
    canonical_json(&Value::Object(document.clone())).map_err(|_| AuditError::Internal)
}

/// The last sequence number of each chain the seal in `bytes` covers, when it is an
/// `accipiter.audit_seal` document numbered `number`. `None` for anything else.
pub(crate) fn read(bytes: &[u8], number: NonZeroU64) -> Option<Vec<(String, u64)>> {
    let value = serde_json::from_slice::<Value>(bytes).ok()?;
    let seal = read_value::<AuditSeal>(&value).ok()?;
    (seal.seal_seq == number).then(|| {
        seal.chains
            .iter()
            .map(|chain| (chain.chain_id.as_str().to_owned(), chain.seq.get()))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_7_1a_the_key_of_a_seal_has_twenty_digits() {
        let number = NonZeroU64::new(901).unwrap();
        let key = seal_key(number).unwrap();
        assert_eq!(key.as_str(), "seals/00000000000000000901.json");
        assert_eq!(number_of(&key), Some(number));
        assert!(key.is_under(&seals_prefix().unwrap()));
        for other in [
            "seals/00000000000000000901.tsa-a.tsr",
            "seals/901.json",
            "seals/0000000000000000090x.json",
            "audit/00000000000000000901.json",
        ] {
            assert_eq!(number_of(&ObjectKey::new(other).unwrap()), None, "{other}");
        }
    }

    #[test]
    fn aud_7_5_a_time_stamp_is_named_after_its_seal_and_its_service() {
        let number = NonZeroU64::new(3).unwrap();
        let key = timestamp_key(number, "tsa-a").unwrap();
        assert_eq!(key.as_str(), "seals/00000000000000000003.tsa-a.tsr");
        assert_eq!(timestamp_of(&key), Some((number, "tsa-a")));
        assert_eq!(number_of(&key), None);
        for other in [
            "seals/00000000000000000003.json",
            "seals/3.tsa-a.tsr",
            "seals/00000000000000000003..tsr",
            "seals/00000000000000000003.a.b.tsr",
        ] {
            assert_eq!(
                timestamp_of(&ObjectKey::new(other).unwrap()),
                None,
                "{other}"
            );
        }
    }

    #[test]
    fn aud_7_1a_the_vectors_of_rfc_4648_with_padding() {
        let (encode, decode) = (
            |bytes: &[u8]| base64::encode(bytes, Encoding::StandardPadded),
            |text: &str| base64::decode(text, Encoding::StandardPadded),
        );
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, expected) in vectors {
            assert_eq!(encode(input.as_bytes()), expected);
        }
        assert_eq!(encode(&[0xfb, 0xff]), "+/8=");
        for (input, expected) in vectors {
            assert_eq!(decode(expected).unwrap(), input.as_bytes());
            let url = base64::encode_url(input.as_bytes());
            assert_eq!(url, expected.trim_end_matches('='));
            assert_eq!(base64::decode_url(&url).unwrap(), input.as_bytes());
        }
        assert_eq!(base64::encode_url(&[0xfb, 0xff]), "-_8");
        assert_eq!(base64::decode_url("-_8").unwrap(), [0xfb, 0xff]);
        for invalid in ["Zg=", "Zg", "Z===", "Zm9v!"] {
            assert_eq!(decode(invalid), None, "{invalid}");
        }
        assert_eq!(base64::decode_url("+/8"), None);
        assert_eq!(base64::decode_url("Zg=="), None);
    }
}
