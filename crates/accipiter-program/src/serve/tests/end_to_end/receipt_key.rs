//! RCP-4.3 through `serve`: the receipt key is in force from the start of the replica, so the first
//! receipt of a new key verifies, also when the durable place could not be written at start-up.

use accipiter_ports::KeyStanding;
use accipiter_receipt::{CompactReceipt, PublishedKeys, verify_receipt};

use super::*;

/// What Verify finds of `receipt` against the keys the replica at `address` publishes.
fn standing(address: SocketAddr, receipt: &str) -> KeyStanding {
    let request = "GET /.well-known/accipiter-receipt-keys HTTP/1.1\r\nHost: a\r\n\
                   Connection: close\r\n\r\n";
    let (status, _, document) = exchange(address, request);
    assert!(status.ends_with("200 OK"), "{status}");
    let keys = PublishedKeys::from_jwks(&document).unwrap();
    let receipt = CompactReceipt::parse(receipt).unwrap();
    verify_receipt(&receipt, &keys).unwrap().standing
}

/// The history of the receipt keys in the durable place of `configuration`.
fn history(configuration: &Configuration) -> PathBuf {
    let secrets = configuration.secrets_directory.as_ref().unwrap();
    secrets.parent().unwrap().join("durable/receipt-keys")
}

#[test]
fn rcp_4_3_the_key_is_recorded_before_the_door_listens_and_its_first_receipt_is_in_force() {
    let Some((configuration, publications, worker)) = serving("first-receipt") else {
        return;
    };
    let history = history(&configuration);
    let replica = Replica::start(configuration, publications, worker);
    let recorded = std::fs::read_dir(&history).unwrap().count();
    assert_eq!(recorded, 1, "recorded without any request");
    let token = token(replica.address, "analyst-1");
    let (_, receipt) = arrow_query(replica.address, &token);
    assert_eq!(standing(replica.address, &receipt), KeyStanding::InForce);
    replica.stop();
}

#[test]
fn rcp_4_3_a_replica_that_cannot_write_the_history_starts_and_its_first_receipt_is_in_force() {
    let Some((configuration, publications, worker)) = serving("first-receipt-closed") else {
        return;
    };
    let history = history(&configuration);
    // A file where the folder of the history goes: no key can be written there.
    std::fs::write(&history, b"").unwrap();
    let replica = Replica::start(configuration, publications, worker);
    assert!(history.is_file(), "the start could not record the key");
    std::fs::remove_file(&history).unwrap();
    let token = token(replica.address, "analyst-1");
    let (_, receipt) = arrow_query(replica.address, &token);
    assert_eq!(standing(replica.address, &receipt), KeyStanding::InForce);
    replica.stop();
}
