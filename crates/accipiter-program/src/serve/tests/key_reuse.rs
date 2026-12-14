//! The keys `serve` reads at start-up are compared (OPS-4.3, OPS-4.3a): a ticket-signing key
//! equal to the receipt key stops the start with `ACC_OPS_KEY_REUSED`, naming the two
//! configuration keys and never a content; two different keys start.

use super::*;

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
