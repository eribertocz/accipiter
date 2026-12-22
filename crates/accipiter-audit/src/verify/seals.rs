//! The checks of the seals, in the order of AUD-8.3a: the signature of each seal with its key,
//! its `prev_seal_hash`, then, for each chain it names, a record with that `seq` and that `hash`.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use accipiter_contracts::base64::{self, Encoding};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{Discrepancy, DiscrepancyKind, UtcTimestamp, parse_instant};

use super::records::Kept;
use crate::chain::sha256_reference;
use crate::seal::SealKeySet;

/// One stored seal: its number and its bytes.
#[derive(Debug, Clone)]
pub(crate) struct StoredSeal {
    pub(crate) number: u64,
    pub(crate) bytes: Vec<u8>,
}

impl StoredSeal {
    /// The seal as a JSON object, `None` when it does not read as one.
    pub(super) fn document(&self) -> Option<Map<String, Value>> {
        match serde_json::from_slice(&self.bytes).ok()? {
            Value::Object(document) => Some(document),
            _ => None,
        }
    }

    /// Its `time`.
    pub(super) fn time(&self) -> Option<UtcTimestamp> {
        parse_instant(self.document()?.get("time")?.as_str()?)
    }

    /// The `chain_id`, `seq` and `hash` of each chain it names.
    pub(super) fn chains(&self) -> Vec<(String, u64, String)> {
        let document = self.document();
        let listed = document
            .as_ref()
            .and_then(|document| document.get("chains"))
            .and_then(Value::as_array);
        listed
            .into_iter()
            .flatten()
            .filter_map(|chain| {
                Some((
                    chain.get("chain_id")?.as_str()?.to_owned(),
                    chain.get("seq")?.as_u64()?,
                    chain.get("hash")?.as_str()?.to_owned(),
                ))
            })
            .collect()
    }

    fn discrepancy(&self, kind: DiscrepancyKind) -> Discrepancy {
        Discrepancy::Seal {
            kind,
            seal_seq: self.number,
        }
    }

    /// `seal_signature`: the seal does not read, its `kid` has no key in `keys`, or its
    /// signature does not verify over the canonical form without it (AUD-7.1a, AUD-8.3b).
    pub(super) fn signature(&self, keys: &SealKeySet) -> Option<Discrepancy> {
        let verified = self.document().is_some_and(|mut document| {
            let signature = document.remove("signature").and_then(|signature| {
                signature
                    .as_str()
                    .and_then(|text| base64::decode(text, Encoding::StandardPadded))
            });
            let kid = document
                .get("kid")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let unsigned = canonical_json(&Value::Object(document)).ok();
            match (signature, kid, unsigned) {
                (Some(signature), Some(kid), Some(unsigned)) => {
                    keys.verifies(&kid, unsigned.as_bytes(), &signature)
                }
                _ => false,
            }
        });
        (!verified).then(|| self.discrepancy(DiscrepancyKind::SealSignature))
    }

    /// `seal_chaining`: seal 1 has a null `prev_seal_hash`; any other carries the SHA-256 of the
    /// stored bytes of the seal before it, which must be there.
    pub(super) fn chaining(&self, all: &BTreeMap<u64, StoredSeal>) -> Option<Discrepancy> {
        let prev = self
            .document()
            .and_then(|document| document.get("prev_seal_hash").cloned());
        let expected = match self.number.checked_sub(1).filter(|before| *before > 0) {
            None => Some(Value::Null),
            Some(before) => all
                .get(&before)
                .map(|seal| Value::String(sha256_reference(&seal.bytes))),
        };
        (expected.is_none() || prev != expected)
            .then(|| self.discrepancy(DiscrepancyKind::SealChaining))
    }

    /// `seal_mismatch`: a chain it names has no record with that `seq` and that `hash`, also
    /// when the chain ends before it. A position inside a deleted day is not checked (AUD-9.10).
    pub(super) fn mismatch(&self, chains: &BTreeMap<&str, Kept<'_>>) -> Option<Discrepancy> {
        let matches = self.chains().iter().all(|(chain_id, seq, hash)| {
            chains
                .get(chain_id.as_str())
                .is_some_and(|kept| kept.deleted(*seq) || kept.hash_at(*seq) == Some(hash.as_str()))
        });
        (!matches).then(|| self.discrepancy(DiscrepancyKind::SealMismatch))
    }
}
