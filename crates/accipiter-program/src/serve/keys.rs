//! The comparison of the keys `serve` reads at start-up (OPS-4.3, OPS-4.3a): each use has its
//! own key, so two signing keys with the same public key stop the start with
//! `ACC_OPS_KEY_REUSED`, naming the two configuration keys and never a content.
//!
//! The configuration of this version reads two signing keys, `receipts.signing_key` and
//! `sessions.signing_key`, and no encryption key.

use super::ServeFailure;

/// The configuration key of the receipt signing key (RCP-4.2).
pub(super) const RECEIPT_SIGNING_KEY: &str = "receipts.signing_key";

/// The configuration key of the ticket-signing key (SES-2.9).
pub(super) const SESSION_SIGNING_KEY: &str = "sessions.signing_key";

/// The public keys of the signing keys read so far, each with its configuration key. Only
/// public keys are kept: a private key never leaves the value that reads it (OPS-4.2).
#[derive(Debug, Default)]
pub struct ReadKeys {
    signing: Vec<(&'static str, [u8; 32])>,
}

impl ReadKeys {
    /// Notes the signing key of the configuration key `name`, whose public key is
    /// `public_key`.
    ///
    /// # Errors
    ///
    /// [`ServeFailure::KeyReused`] naming the earlier configuration key and `name` when a key
    /// read before has the same public key.
    pub(super) fn signing(
        &mut self,
        name: &'static str,
        public_key: &[u8],
    ) -> Result<(), ServeFailure> {
        let public_key =
            <[u8; 32]>::try_from(public_key).map_err(|_| ServeFailure::SecretInvalid)?;
        if let Some(&(first, _)) = self.signing.iter().find(|(_, key)| *key == public_key) {
            return Err(ServeFailure::KeyReused {
                first,
                second: name,
            });
        }
        self.signing.push((name, public_key));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_4_3a_two_signing_keys_with_the_same_public_key_are_refused() {
        let mut keys = ReadKeys::default();
        assert_eq!(keys.signing(RECEIPT_SIGNING_KEY, &[7; 32]), Ok(()));
        assert_eq!(
            keys.signing(SESSION_SIGNING_KEY, &[7; 32]),
            Err(ServeFailure::KeyReused {
                first: RECEIPT_SIGNING_KEY,
                second: SESSION_SIGNING_KEY,
            })
        );
    }

    #[test]
    fn ops_4_3a_different_signing_keys_are_accepted() {
        let mut keys = ReadKeys::default();
        assert_eq!(keys.signing(RECEIPT_SIGNING_KEY, &[7; 32]), Ok(()));
        assert_eq!(keys.signing(SESSION_SIGNING_KEY, &[8; 32]), Ok(()));
    }
}
