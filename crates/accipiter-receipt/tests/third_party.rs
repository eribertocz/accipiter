//! RCP-6.3: the receipt and the keys that `scripts/ci/tests/test_receipt_third_party.py` verifies
//! with its own JWS and Ed25519 implementation are exactly what this crate signs and publishes
//! (TST-2.9). Ed25519 signatures are deterministic, so the files are reproduced byte for byte.

#![cfg(test)]

mod common;

use accipiter_receipt::{ReceiptSigner, receipt_key_set, user_receipt};
use common::{COMPUTED_AT, FIRST_SEED, Shared, block_on, clock, inputs, key};

/// The directory of the files of the third-party test.
const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/ci/tests/fixtures/receipt"
);

fn fixture(name: &str) -> String {
    let text = std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap();
    text.strip_suffix('\n').unwrap_or(&text).to_owned()
}

#[test]
fn rcp_6_3_the_files_of_the_third_party_verification_are_a_signed_receipt_and_its_keys() {
    let store = Shared::default();
    let signer = ReceiptSigner::new(key(FIRST_SEED), store.clone(), clock(COMPUTED_AT));
    let receipt = block_on(signer.sign(&user_receipt(inputs()).unwrap())).unwrap();
    assert_eq!(fixture("receipt.jws"), receipt.as_str());
    assert_eq!(
        fixture("keys.json"),
        block_on(receipt_key_set(&store)).unwrap()
    );
}
