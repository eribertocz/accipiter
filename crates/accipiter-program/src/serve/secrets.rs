//! The client secrets of the introspection endpoints, the seal signing key and the owner digest
//! key, read when the components are built (IDN-9.5, AUD-7.2, OPS-2.14a, OPS-4.1, OPS-4.1a,
//! ADM-10.5).
//!
//! Identity never reads a file: it receives each secret as a value that never prints
//! (ENG-3.10).

use std::collections::BTreeMap;

use accipiter_audit::SealKey;
use accipiter_core::IssuerId;
use accipiter_identity::{ClientSecret, IdentitySettings};
use accipiter_storage::OwnerDigestKey;
use accipiter_storage::secrets::{SecretError, SecretReader, SecretReference};

use super::ServeFailure;
use super::keys::{AUDIT_SEALED_KEY, OWNER_DIGEST_KEY, ReadKeys};
use crate::configuration::{StartupSettings, secret_reference};

/// The configuration key of the seal signing key (AUD-7.2).
const SEAL_SIGNING_KEY: &str = "audit.seal_signing_key";

/// The failure of `serve` for a secret that cannot be read (ADM-2.8).
pub(super) const fn failure(error: &SecretError) -> ServeFailure {
    match error {
        SecretError::Permissions { .. } => ServeFailure::SecretsPermissions,
        SecretError::Invalid { .. } => ServeFailure::SecretInvalid,
    }
}

/// The seal signing key, the secret `name` of `secrets`, which no key read before shares
/// (AUD-7.2, OPS-4.3a). Its private key never leaves the key that signs (OPS-4.2).
///
/// # Errors
///
/// [`ServeFailure`] when the secret cannot be read or is not an Ed25519 key, and
/// [`ServeFailure::KeyReused`] when a key read before is the same key.
pub(super) fn seal_key(
    secrets: &SecretReader,
    name: &SecretReference,
    keys: &mut ReadKeys,
) -> Result<SealKey, ServeFailure> {
    let signing_key = secrets.signing_key(name).map_err(|error| failure(&error))?;
    keys.signing(SEAL_SIGNING_KEY, signing_key.public_key())?;
    SealKey::from_pkcs8(signing_key.pkcs8()).map_err(|_| ServeFailure::SecretInvalid)
}

/// The owner digest key, the secret `storage.owner_digest_key` of `startup`, an encryption key
/// (OPS-4.1a) that no key read before shares, the master key of the audit log included
/// (OPS-2.14a, OPS-4.3a).
///
/// # Errors
///
/// [`ServeFailure`] when a secret cannot be read or is not 32 bytes, and
/// [`ServeFailure::KeyReused`] when it is the same key as the master key of the audit log.
pub(super) fn owner_digest_key(
    secrets: &SecretReader,
    startup: &StartupSettings,
    keys: &mut ReadKeys,
) -> Result<OwnerDigestKey, ServeFailure> {
    let sealed = secrets
        .encryption_key(&startup.audit_sealed_key)
        .map_err(|error| failure(&error))?;
    keys.encryption(AUDIT_SEALED_KEY, sealed.fingerprint())?;
    drop(sealed);
    let key = secrets
        .encryption_key(&startup.owner_digest_key)
        .map_err(|error| failure(&error))?;
    keys.encryption(OWNER_DIGEST_KEY, key.fingerprint())?;
    Ok(OwnerDigestKey::new(key.as_bytes()))
}

/// The client secret of every issuer of `identity` that declares introspection, read as a
/// password with `secrets` (OPS-4.1a, ADM-10.5).
///
/// # Errors
///
/// [`ServeFailure::SecretsPermissions`] when a file may be read by another user, and
/// [`ServeFailure::SecretInvalid`] when a secret is missing, is not one line, or its name is
/// not a file name.
pub fn introspection_secrets(
    identity: &IdentitySettings,
    secrets: &SecretReader,
) -> Result<BTreeMap<IssuerId, ClientSecret>, ServeFailure> {
    identity
        .issuers()
        .iter()
        .filter_map(|issuer| Some((issuer.id(), issuer.introspection_secret()?)))
        .map(|(issuer, secret)| {
            let secret = secret_reference(secret).ok_or(ServeFailure::SecretInvalid)?;
            let password = secrets.password(&secret).map_err(|error| failure(&error))?;
            Ok((
                issuer.clone(),
                ClientSecret::new(password.as_str().to_owned()),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use accipiter_contracts::codes::StartupCode;
    use accipiter_identity::RawIdentitySection;

    use super::*;

    const IDENTITY: &str = "resource = \"https://a.test.example\"\n\
        [[issuers]]\nid = \"partners\"\nissuer = \"https://login.test.example/p\"\n\
        user_type = \"external\"\nlane = \"external\"\nadvertise = false\nmax_scopes = []\n\
        [issuers.introspection]\nclient_id = \"accipiter\"\n\
        endpoint = \"https://login.test.example/p/introspect\"\n\
        client_secret = \"secret:partners_introspection\"\n";

    fn identity(text: &str) -> IdentitySettings {
        IdentitySettings::from_raw(toml::from_str::<RawIdentitySection>(text).unwrap()).unwrap()
    }

    #[cfg(unix)]
    fn restrict(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(not(unix))]
    fn restrict(_path: &Path, _mode: u32) {}

    /// A fresh secrets directory `name`, readable by its owner only.
    fn directory(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "accipiter-introspection-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        restrict(&path, 0o700);
        path
    }

    fn reader(path: &Path) -> SecretReader {
        SecretReader::open(path).unwrap()
    }

    fn write_secret(directory: &Path, text: &str) {
        let file = directory.join("partners_introspection");
        fs::write(&file, text).unwrap();
        restrict(&file, 0o600);
    }

    #[test]
    fn idn_9_5_each_client_secret_is_read_from_the_secrets_directory() {
        let path = directory("read");
        write_secret(&path, "s3cret\n");
        let secrets = introspection_secrets(&identity(IDENTITY), &reader(&path)).unwrap();
        let partners = IssuerId::new("partners".to_owned()).unwrap();
        assert_eq!(
            secrets.get(&partners),
            Some(&ClientSecret::new("s3cret".to_owned()))
        );
        assert!(!format!("{secrets:?}").contains("s3cret"));
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn idn_9_5_without_introspection_no_directory_is_needed() {
        let text = IDENTITY.split("[issuers.introspection]").next().unwrap();
        assert!(
            introspection_secrets(&identity(text), &SecretReader::without_directory())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn ops_4_1a_a_missing_or_malformed_client_secret_stops_the_start() {
        let path = directory("invalid");
        let settings = identity(IDENTITY);
        assert_eq!(
            introspection_secrets(&settings, &reader(&path)),
            Err(ServeFailure::SecretInvalid)
        );
        write_secret(&path, "two\nlines\n");
        assert_eq!(
            introspection_secrets(&settings, &reader(&path)),
            Err(ServeFailure::SecretInvalid)
        );
        assert_eq!(
            introspection_secrets(&settings, &SecretReader::without_directory()),
            Err(ServeFailure::SecretInvalid)
        );
        fs::remove_dir_all(&path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn ops_4_1_a_directory_readable_by_others_stops_the_start() {
        let path = directory("open");
        write_secret(&path, "s3cret\n");
        restrict(&path, 0o755);
        let opened = SecretReader::open(&path).map_err(|error| failure(&error));
        assert_eq!(opened.err(), Some(ServeFailure::SecretsPermissions));
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn adm_2_8_a_secret_failure_prints_its_code_and_fixed_message() {
        let cases = [
            (ServeFailure::SecretInvalid, StartupCode::OpsSecretInvalid),
            (
                ServeFailure::SecretsPermissions,
                StartupCode::OpsSecretsPermissions,
            ),
        ];
        for (failure, code) in cases {
            assert_eq!(
                failure.line(),
                format!("{}: {}\n", code.text(), code.message())
            );
        }
    }
}
