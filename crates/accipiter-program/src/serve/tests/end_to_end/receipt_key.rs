//! RCP-4.3 through `serve`: the receipt key is in force from the start of the replica, so the first
//! receipt of a new key verifies, also when the durable place could not be written at start-up.

use accipiter_ports::KeyStanding;
use accipiter_receipt::{
    CompactReceipt, PublishedKeys, ReceiptComponent, ReceiptKey, ReceiptSigner, verify_receipt,
};

use super::*;
use crate::serve::data::receipt_key::record;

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

#[test]
fn rcp_4_3_a_key_that_cannot_be_recorded_at_start_up_leaves_one_line_without_the_key() {
    let configuration = configuration("history-line", DEVELOPMENT);
    let history = history(&configuration);
    let secrets = SecretReader::declared(configuration.secrets_directory.as_deref()).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let lines = runtime.block_on(async {
        let clock = ReplicaClock::system();
        let places = data::open_places(&configuration.startup, &secrets, &clock);
        let key = ReceiptKey::from_pkcs8(&crate::serve::tests::receipt_key_der()).unwrap();
        let signer = ReceiptSigner::new(key, places.await.unwrap().durable(), clock);
        let kid = signer.kid().to_owned();
        let receipts = ReceiptComponent::new(signer);
        let mut lines = Vec::new();
        std::fs::write(&history, b"").unwrap();
        record(&receipts, |line| lines.push(line.to_owned())).await;
        std::fs::remove_file(&history).unwrap();
        record(&receipts, |line| lines.push(line.to_owned())).await;
        assert!(history.join(format!("{kid}.json")).is_file());
        assert!(!lines.concat().contains(&kid));
        lines
    });
    assert_eq!(
        lines,
        [
            "ACC_RCP_SIGNING_UNAVAILABLE: the receipt key could not be recorded at start-up; the \
          first receipt records it"
        ]
    );
}
