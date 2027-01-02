//! The comparison of the keys `serve` reads at start-up (OPS-4.3, OPS-4.3a): each use has its
//! own key, so two signing keys with the same public key stop the start with
//! `ACC_OPS_KEY_REUSED`, naming the two configuration keys and never a content.
//!
//! Two encryption keys with the same 32 bytes stop the start the same way. The configuration of
//! this version reads the signing keys `receipts.signing_key`, `sessions.signing_key` and
//! `audit.seal_signing_key`, and the encryption keys `audit.sealed_key`,
//! `storage.owner_digest_key` (OPS-2.14a), `cache.shared.encryption_key` (CCH-11.1) and
//! `jobs.encryption_key` (JOB-1.4a).

#[cfg(doc)]
use accipiter_storage::secrets::EncryptionKey;

use super::ServeFailure;

/// The configuration key of the receipt signing key (RCP-4.2).
pub(super) const RECEIPT_SIGNING_KEY: &str = "receipts.signing_key";

/// The configuration key of the ticket-signing key (SES-2.9).
pub(super) const SESSION_SIGNING_KEY: &str = "sessions.signing_key";

/// The configuration key of the master key of the audit log (AUD-5.2a).
pub(super) const AUDIT_SEALED_KEY: &str = "audit.sealed_key";

/// The configuration key of the owner digest key (OPS-2.14a).
pub(super) const OWNER_DIGEST_KEY: &str = "storage.owner_digest_key";

/// The configuration key of the encryption key of the shared tier of the cache (CCH-11.1).
pub(super) const CACHE_ENCRYPTION_KEY: &str = "cache.shared.encryption_key";

/// The configuration key of the encryption key of the jobs (JOB-1.4a).
pub(super) const JOBS_ENCRYPTION_KEY: &str = "jobs.encryption_key";

/// The public keys of the signing keys read so far, and the fingerprints of the encryption keys
/// read so far ([`EncryptionKey::fingerprint`]), each with its configuration key. A private key never leaves the value that reads it
/// (OPS-4.2).
#[derive(Debug, Default)]
pub struct ReadKeys {
    signing: Vec<(&'static str, [u8; 32])>,
    encryption: Vec<(&'static str, [u8; 32])>,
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

    /// Notes the encryption key of the configuration key `name`, whose fingerprint is
    /// `fingerprint`.
    ///
    /// # Errors
    ///
    /// [`ServeFailure::KeyReused`] naming the earlier configuration key and `name` when an
    /// encryption key read before has the same 32 bytes.
    pub(super) fn encryption(
        &mut self,
        name: &'static str,
        fingerprint: [u8; 32],
    ) -> Result<(), ServeFailure> {
        if let Some(&(first, _)) = self
            .encryption
            .iter()
            .find(|(_, known)| *known == fingerprint)
        {
            return Err(ServeFailure::KeyReused {
                first,
                second: name,
            });
        }
        self.encryption.push((name, fingerprint));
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
    fn ops_2_14a_row_24_an_owner_digest_key_equal_to_the_audit_master_key_is_refused() {
        let mut keys = ReadKeys::default();
        assert_eq!(keys.encryption(AUDIT_SEALED_KEY, [7; 32]), Ok(()));
        assert_eq!(
            keys.encryption(OWNER_DIGEST_KEY, [7; 32]),
            Err(ServeFailure::KeyReused {
                first: AUDIT_SEALED_KEY,
                second: OWNER_DIGEST_KEY,
            })
        );
        let mut keys = ReadKeys::default();
        assert_eq!(keys.encryption(AUDIT_SEALED_KEY, [7; 32]), Ok(()));
        assert_eq!(keys.encryption(OWNER_DIGEST_KEY, [8; 32]), Ok(()));
    }

    #[test]
    fn job_1_4a_the_key_of_the_jobs_is_unlike_that_of_the_cache() {
        let mut keys = ReadKeys::default();
        assert_eq!(keys.encryption(CACHE_ENCRYPTION_KEY, [7; 32]), Ok(()));
        assert_eq!(
            keys.encryption(JOBS_ENCRYPTION_KEY, [7; 32]),
            Err(ServeFailure::KeyReused {
                first: CACHE_ENCRYPTION_KEY,
                second: JOBS_ENCRYPTION_KEY,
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
