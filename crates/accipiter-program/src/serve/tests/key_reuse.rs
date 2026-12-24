//! The keys `serve` reads at start-up are compared (OPS-4.3, OPS-4.3a): a ticket-signing key
//! equal to the receipt key stops the start with `ACC_OPS_KEY_REUSED`, naming the two
//! configuration keys and never a content; two different keys start. The seal signing key is
//! compared too (AUD-7.2).

use super::*;

/// Thirty-two bytes that no other use of the test has, in base64url.
const OWN_KEY: &str = "Y2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2M";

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

#[test]
fn ops_4_3a_a_ticket_key_equal_to_the_receipt_key_stops_the_start() {
    let configuration = configuration("key-reused", UPSTREAM);
    let secrets = configuration.secrets_directory.clone().unwrap();
    std::fs::write(secrets.join("accipiter_session_key"), RECEIPT_KEY).unwrap();
    let failure = started(configuration).unwrap_err();
    assert_eq!(
        failure,
        ServeFailure::KeyReused {
            first: "receipts.signing_key",
            second: "sessions.signing_key",
        }
    );
    let line = failure.line();
    assert_eq!(
        line,
        "ACC_OPS_KEY_REUSED: Two uses of keys share the same key. \
         (receipts.signing_key, sessions.signing_key)\n"
    );
    assert!(!line.contains("MC4CAQAw"));
    assert!(!line.contains("accipiter_receipt_key"));
}

#[test]
fn ops_4_3a_two_different_keys_start() {
    assert_eq!(started(configuration("keys-distinct", UPSTREAM)), Ok(()));
}

#[test]
fn aud_7_2_a_seal_key_equal_to_another_key_stops_the_start() {
    for (name, key, first) in [
        ("seal-receipt", RECEIPT_KEY, "receipts.signing_key"),
        ("seal-session", SESSION_KEY, "sessions.signing_key"),
    ] {
        let configuration = configuration(name, UPSTREAM);
        let secrets = configuration.secrets_directory.clone().unwrap();
        std::fs::write(secrets.join("accipiter_audit_seal_key"), key).unwrap();
        let failure = started(configuration).unwrap_err();
        let reused = match first {
            "receipts.signing_key" => ServeFailure::KeyReused {
                first,
                second: "audit.seal_signing_key",
            },
            _ => ServeFailure::KeyReused {
                first: "audit.seal_signing_key",
                second: first,
            },
        };
        assert_eq!(failure, reused, "{name}");
        assert!(!failure.line().contains("MC4CAQAw"));
    }
}

#[test]
fn aud_7_2_a_seal_key_that_is_not_an_ed25519_key_stops_the_start() {
    let configuration = configuration("seal-invalid", UPSTREAM);
    let secrets = configuration.secrets_directory.clone().unwrap();
    std::fs::write(secrets.join("accipiter_audit_seal_key"), "not a key").unwrap();
    assert_eq!(started(configuration), Err(ServeFailure::SecretInvalid));
}

#[test]
fn rcp_4_2_the_receipt_key_is_used_for_nothing_else() {
    for (name, file, second) in [
        (
            "receipt-as-session",
            "accipiter_session_key",
            "sessions.signing_key",
        ),
        (
            "receipt-as-seal",
            "accipiter_audit_seal_key",
            "audit.seal_signing_key",
        ),
    ] {
        let configuration = configuration(name, UPSTREAM);
        let secrets = configuration.secrets_directory.clone().unwrap();
        std::fs::write(secrets.join(file), RECEIPT_KEY).unwrap();
        assert_eq!(
            started(configuration),
            Err(ServeFailure::KeyReused {
                first: "receipts.signing_key",
                second,
            }),
            "{name}"
        );
    }
    assert_eq!(started(configuration("receipt-alone", UPSTREAM)), Ok(()));
}

#[test]
fn ops_2_14a_row_24_an_owner_digest_key_equal_to_the_audit_master_key_stops_the_start() {
    let configuration = configuration("owner-key-reused", UPSTREAM);
    let secrets = configuration.secrets_directory.clone().unwrap();
    std::fs::write(
        secrets.join("accipiter_owner_digest_key"),
        audit_key::MASTER_KEY,
    )
    .unwrap();
    let failure = started(configuration).unwrap_err();
    assert_eq!(
        failure,
        ServeFailure::KeyReused {
            first: "audit.sealed_key",
            second: "storage.owner_digest_key",
        }
    );
    assert!(!failure.line().contains("WlpaWlpa"));
}

#[test]
fn ops_2_14a_an_owner_digest_key_that_is_not_32_bytes_stops_the_start() {
    let configuration = configuration("owner-key-invalid", UPSTREAM);
    let secrets = configuration.secrets_directory.clone().unwrap();
    std::fs::write(secrets.join("accipiter_owner_digest_key"), "c2hvcnQ\n").unwrap();
    assert_eq!(started(configuration), Err(ServeFailure::SecretInvalid));
}

#[test]
fn rcp_4_3_a_start_refused_for_its_receipt_key_leaves_the_key_out_of_the_history() {
    for (name, key) in [("history-seal", SEAL_KEY), ("history-session", SESSION_KEY)] {
        let configuration = configuration(name, UPSTREAM);
        let secrets = configuration.secrets_directory.clone().unwrap();
        let root = secrets.parent().unwrap().to_path_buf();
        let history = || std::fs::read_dir(root.join("durable/receipt-keys")).map(Iterator::count);
        std::fs::write(secrets.join("accipiter_receipt_key"), key).unwrap();
        let failure = started(configuration).unwrap_err();
        assert!(matches!(failure, ServeFailure::KeyReused { .. }), "{name}");
        assert!(history().is_err(), "{name}: nothing was recorded");
    }
}

/// `[cache]` with a shared tier whose key is `accipiter_cache_key`.
const SHARED_CACHE: &str = r#"
[cache.memory]
max_bytes = 67108864

[cache.shared]
max_bytes = 67108864
encryption_key = "secret:accipiter_cache_key"
"#;

#[test]
fn ops_4_3a_a_cache_key_equal_to_another_encryption_key_stops_the_start() {
    for (name, content, expected) in [
        (
            "cache-key-reused",
            audit_key::MASTER_KEY,
            Err(ServeFailure::KeyReused {
                first: "audit.sealed_key",
                second: "cache.shared.encryption_key",
            }),
        ),
        (
            "cache-key-invalid",
            "c2hvcnQ",
            Err(ServeFailure::SecretInvalid),
        ),
        ("cache-key-own", OWN_KEY, Ok(())),
    ] {
        let configuration = configuration(name, &format!("{UPSTREAM}{SHARED_CACHE}"));
        let secrets = configuration.secrets_directory.clone().unwrap();
        let file = secrets.join("accipiter_cache_key");
        std::fs::write(&file, content).unwrap();
        restrict(&file, 0o600);
        assert_eq!(started(configuration), expected, "{name}");
    }
}

#[test]
fn ops_4_3a_a_cache_key_equal_to_the_owner_digest_key_stops_the_start() {
    let configuration = configuration("cache-key-owner", &format!("{UPSTREAM}{SHARED_CACHE}"));
    let secrets = configuration.secrets_directory.clone().unwrap();
    for name in ["accipiter_cache_key", "accipiter_owner_digest_key"] {
        let file = secrets.join(name);
        std::fs::write(&file, OWN_KEY).unwrap();
        restrict(&file, 0o600);
    }
    let failure = started(configuration).unwrap_err();
    assert_eq!(
        failure,
        ServeFailure::KeyReused {
            first: "storage.owner_digest_key",
            second: "cache.shared.encryption_key",
        }
    );
    assert!(!failure.line().contains("Y2NjY2Nj"));
}
