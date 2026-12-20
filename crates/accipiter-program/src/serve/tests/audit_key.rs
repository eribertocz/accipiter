//! The master key of the audit log is read at start-up (AUD-5.2a, OPS-4.1a): exactly 32 bytes,
//! else the start stops with `ACC_OPS_SECRET_INVALID`, naming no content.

use super::*;

/// The master key of the audit log of the tests: 32 invented bytes in base64url (AUD-5.2a,
/// OPS-4.1a).
pub(super) const MASTER_KEY: &str = "WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlo\n";

/// What `start_serving` answers for `configuration`; the door is dropped at once.
fn started(configuration: Configuration) -> Result<(), ServeFailure> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let worker = PathBuf::from("accipiter-worker");
        start_serving(configuration, Arc::new(Publications::new()), None, worker)
            .await
            .map(drop)
    })
}

/// 31 invented bytes in base64url.
const SHORT_KEY: &str = "WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWg\n";

#[test]
fn aud_5_2a_a_master_key_of_31_bytes_stops_the_start() {
    let configuration = configuration("audit-key-short", UPSTREAM);
    let secrets = configuration.secrets_directory.clone().unwrap();
    std::fs::write(secrets.join("accipiter_audit_master_key"), SHORT_KEY).unwrap();
    let failure = started(configuration).unwrap_err();
    assert_eq!(failure, ServeFailure::SecretInvalid);
    let line = failure.line();
    assert!(line.starts_with("ACC_OPS_SECRET_INVALID: "), "{line}");
    assert!(!line.contains("WlpaWlpa"), "{line}");
}

#[test]
fn aud_5_2a_a_missing_master_key_stops_the_start() {
    let configuration = configuration("audit-key-missing", UPSTREAM);
    let secrets = configuration.secrets_directory.clone().unwrap();
    std::fs::remove_file(secrets.join("accipiter_audit_master_key")).unwrap();
    assert_eq!(started(configuration), Err(ServeFailure::SecretInvalid));
}

#[test]
fn aud_5_2a_a_master_key_of_32_bytes_starts() {
    assert_eq!(started(configuration("audit-key-valid", UPSTREAM)), Ok(()));
}
