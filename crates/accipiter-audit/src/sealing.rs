//! The keys of the sealed part and its encryption (AUD-5.1, AUD-5.2, AUD-5.2a, AUD-5.2b):
//! AES-256-GCM with a 12-byte random nonce and associated data, every byte of randomness drawn
//! from the randomness port (ENG-4.2). No key appears in a `Debug` form, a log or an error
//! (ENG-3.10).

use std::fmt;
use std::sync::Arc;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use serde_json::{Value, json};

use accipiter_contracts::base64::{self, Encoding};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{AuditError, Randomness};

/// The length in bytes of the master key and of a period key (AUD-5.2a).
pub const KEY_LENGTH: usize = 32;

/// The master key of the audit log, the secret `audit.sealed_key`: 32 bytes used for nothing
/// else than wrapping the period keys (AUD-5.2, AUD-5.2a).
#[derive(Clone)]
pub struct MasterKey([u8; KEY_LENGTH]);

impl MasterKey {
    /// The master key of the 32 bytes `bytes`.
    #[must_use]
    pub const fn new(bytes: [u8; KEY_LENGTH]) -> Self {
        Self(bytes)
    }

    /// The master key of `bytes`, or `None` when they are not exactly 32 bytes: any other length
    /// stops the start with `ACC_OPS_SECRET_INVALID` (AUD-5.2a).
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        <[u8; KEY_LENGTH]>::try_from(bytes).ok().map(Self)
    }
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MasterKey(..)")
    }
}

/// What the audit log seals with: its master key, and the randomness of `ports` from which the
/// chain identifier, the period keys and every nonce are drawn (ENG-4.2).
#[derive(Clone)]
pub struct Sealing {
    pub(crate) master: MasterKey,
    pub(crate) randomness: Arc<dyn Randomness>,
}

impl Sealing {
    /// Sealing with `master`, drawing from `randomness`.
    #[must_use]
    pub fn new(master: MasterKey, randomness: Arc<dyn Randomness>) -> Self {
        Self { master, randomness }
    }
}

impl fmt::Debug for Sealing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Sealing(..)")
    }
}

/// The data key of one period (AUD-5.1).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PeriodKey([u8; KEY_LENGTH]);

impl PeriodKey {
    /// A new period key drawn from `randomness` (AUD-5.2a).
    pub(crate) fn draw(randomness: &dyn Randomness) -> Result<Self, AuditError> {
        let mut bytes = [0_u8; KEY_LENGTH];
        randomness
            .fill(&mut bytes)
            .map_err(|_| AuditError::Internal)?;
        Ok(Self(bytes))
    }
}

impl fmt::Debug for PeriodKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PeriodKey(..)")
    }
}

/// A nonce and the ciphertext with its tag, both in standard base64.
pub(crate) struct Sealed {
    pub(crate) nonce: String,
    pub(crate) ciphertext: String,
}

/// Encrypts `clear` with `key` and a 12-byte nonce drawn from `randomness`, with `associated`
/// as associated data.
fn encrypt(
    key: &[u8; KEY_LENGTH],
    clear: &[u8],
    associated: &[u8],
    randomness: &dyn Randomness,
) -> Result<Sealed, AuditError> {
    let mut nonce = [0_u8; NONCE_LEN];
    randomness
        .fill(&mut nonce)
        .map_err(|_| AuditError::Internal)?;
    let key = UnboundKey::new(&AES_256_GCM, key).map_err(|_| AuditError::Internal)?;
    let mut in_out = clear.to_vec();
    LessSafeKey::new(key)
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(associated),
            &mut in_out,
        )
        .map_err(|_| AuditError::Internal)?;
    Ok(Sealed {
        nonce: base64::encode(&nonce, Encoding::StandardPadded),
        ciphertext: base64::encode(&in_out, Encoding::StandardPadded),
    })
}

/// Decrypts the ciphertext `sealed` of `key` with `associated` as associated data; `None` when
/// it is not one, or was moved to other associated data.
fn decrypt(key: &[u8; KEY_LENGTH], sealed: &Sealed, associated: &[u8]) -> Option<Vec<u8>> {
    let nonce =
        <[u8; NONCE_LEN]>::try_from(base64::decode(&sealed.nonce, Encoding::StandardPadded)?)
            .ok()?;
    let mut in_out = base64::decode(&sealed.ciphertext, Encoding::StandardPadded)?;
    let key = UnboundKey::new(&AES_256_GCM, key).ok()?;
    let clear = LessSafeKey::new(key)
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(associated),
            &mut in_out,
        )
        .ok()?;
    Some(clear.to_vec())
}

/// The associated data of the wrapped key of `period` (AUD-5.2a).
fn wrapping_data(period: &str) -> String {
    format!("accipiter.audit_period_key:{period}")
}

/// The stored form of `key` for `period`: the RFC 8785 canonical form of
/// `{"period", "nonce", "wrapped"}`, the key wrapped with the master key (AUD-5.2a).
pub(crate) fn wrap(
    sealing: &Sealing,
    period: &str,
    key: &PeriodKey,
) -> Result<Vec<u8>, AuditError> {
    let wrapped = encrypt(
        &sealing.master.0,
        &key.0,
        wrapping_data(period).as_bytes(),
        sealing.randomness.as_ref(),
    )?;
    let document = json!({
        "period": period,
        "nonce": wrapped.nonce,
        "wrapped": wrapped.ciphertext,
    });
    canonical_json(&document)
        .map(String::into_bytes)
        .map_err(|_| AuditError::Internal)
}

/// The key of `period` in its stored form `bytes`, unwrapped with the master key; `None` when
/// the object is not the key of that period or does not unwrap (AUD-5.2a).
pub(crate) fn unwrap(master: &MasterKey, period: &str, bytes: &[u8]) -> Option<PeriodKey> {
    let document: Value = serde_json::from_slice(bytes).ok()?;
    if document.get("period")?.as_str()? != period {
        return None;
    }
    let sealed = Sealed {
        nonce: document.get("nonce")?.as_str()?.to_owned(),
        ciphertext: document.get("wrapped")?.as_str()?.to_owned(),
    };
    let clear = decrypt(&master.0, &sealed, wrapping_data(period).as_bytes())?;
    <[u8; KEY_LENGTH]>::try_from(clear).ok().map(PeriodKey)
}

/// The key of one period, ready to seal the records of that period.
pub(crate) struct PeriodSealer<'a> {
    pub(crate) period: String,
    pub(crate) key: PeriodKey,
    pub(crate) randomness: &'a dyn Randomness,
}

impl PeriodSealer<'_> {
    /// The `sealed` member of the record `<chain_id>:<seq>` whose clear content is `document`:
    /// `{"period", "nonce", "ciphertext"}`, so that it cannot be moved to another record
    /// (AUD-5.2b).
    pub(crate) fn seal(&self, document: &Value, record: &str) -> Result<Value, AuditError> {
        let clear = canonical_json(document).map_err(|_| AuditError::Internal)?;
        let sealed = encrypt(
            &self.key.0,
            clear.as_bytes(),
            record.as_bytes(),
            self.randomness,
        )?;
        Ok(json!({
            "period": self.period,
            "nonce": sealed.nonce,
            "ciphertext": sealed.ciphertext,
        }))
    }
}

/// The clear content of the `sealed` member `sealed` of the record `<chain_id>:<seq>` named
/// `record`, decrypted with `key`; `None` when it does not decrypt (AUD-5.2b). Only the repeat
/// function, the regeneration of a receipt's detail and the comparison of two requests decrypt
/// (AUD-5.3).
pub(crate) fn open(key: &PeriodKey, sealed: &Value, record: &str) -> Option<Value> {
    let sealed = Sealed {
        nonce: sealed.get("nonce")?.as_str()?.to_owned(),
        ciphertext: sealed.get("ciphertext")?.as_str()?.to_owned(),
    };
    serde_json::from_slice(&decrypt(&key.0, &sealed, record.as_bytes())?).ok()
}

#[cfg(test)]
mod tests {
    use accipiter_ports::SeededRandomness;

    use super::*;

    fn sealing() -> Sealing {
        Sealing::new(MasterKey::new([3; 32]), Arc::new(SeededRandomness::new(5)))
    }

    #[test]
    fn aud_5_2a_a_master_key_is_exactly_32_bytes() {
        assert!(MasterKey::from_bytes(&[1; 32]).is_some());
        assert!(MasterKey::from_bytes(&[1; 31]).is_none());
        assert!(MasterKey::from_bytes(&[1; 33]).is_none());
    }

    #[test]
    fn aud_5_2a_a_period_key_unwraps_only_with_its_master_key_and_period() {
        let sealing = sealing();
        let key = PeriodKey::draw(sealing.randomness.as_ref()).unwrap();
        let stored = wrap(&sealing, "2026-11-28", &key).unwrap();
        let document: Value = serde_json::from_slice(&stored).unwrap();
        assert_eq!(
            canonical_json(&document).unwrap().as_bytes(),
            stored.as_slice()
        );
        let members: Vec<&String> = document.as_object().unwrap().keys().collect();
        assert_eq!(members, ["nonce", "period", "wrapped"]);
        assert_eq!(
            base64::decode(
                document["nonce"].as_str().unwrap(),
                Encoding::StandardPadded
            )
            .unwrap()
            .len(),
            12
        );
        assert_eq!(unwrap(&sealing.master, "2026-11-28", &stored), Some(key));
        assert_eq!(unwrap(&sealing.master, "2026-11-29", &stored), None);
        assert_eq!(
            unwrap(&MasterKey::new([4; 32]), "2026-11-28", &stored),
            None
        );
        let mut moved = document;
        moved["period"] = json!("2026-11-29");
        let moved = canonical_json(&moved).unwrap();
        assert_eq!(
            unwrap(&sealing.master, "2026-11-29", moved.as_bytes()),
            None
        );
    }

    #[test]
    fn aud_5_2b_a_sealed_part_opens_only_in_its_own_record() {
        let sealing = sealing();
        let sealer = PeriodSealer {
            period: "2026-11-28".to_owned(),
            key: PeriodKey::draw(sealing.randomness.as_ref()).unwrap(),
            randomness: sealing.randomness.as_ref(),
        };
        let document = json!({"request": {"q": 1}, "security_context": {"attributes": {}}});
        let member = sealer.seal(&document, "chain:5").unwrap();
        assert_eq!(member["period"], "2026-11-28");
        assert_eq!(open(&sealer.key, &member, "chain:5"), Some(document));
        assert_eq!(open(&sealer.key, &member, "chain:6"), None);
    }

    #[test]
    fn eng_3_10_no_key_appears_in_a_debug_form() {
        let sealing = sealing();
        let key = PeriodKey::draw(sealing.randomness.as_ref()).unwrap();
        let printed = format!("{sealing:?} {key:?} {:?}", sealing.master);
        assert_eq!(printed, "Sealing(..) PeriodKey(..) MasterKey(..)");
    }

    #[test]
    fn aud_5_2b_the_vectors_of_rfc_4648_with_padding() {
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (bytes, text) in vectors {
            assert_eq!(
                base64::encode(bytes.as_bytes(), Encoding::StandardPadded),
                text
            );
            assert_eq!(
                base64::decode(text, Encoding::StandardPadded).unwrap(),
                bytes.as_bytes()
            );
        }
        assert_eq!(
            base64::encode(&[0xfb, 0xff], Encoding::StandardPadded),
            "+/8="
        );
        assert_eq!(
            base64::decode("+/8=", Encoding::StandardPadded).unwrap(),
            [0xfb, 0xff]
        );
    }

    #[test]
    fn aud_5_2b_other_alphabets_missing_padding_and_stray_bits_are_refused() {
        for text in [
            "Zg", "Zm9v-_8=", "Zh==", "Z===", "Zm=v", "Zm9 v", "Zg==Zg==",
        ] {
            assert_eq!(
                base64::decode(text, Encoding::StandardPadded),
                None,
                "{text}"
            );
        }
    }
}
