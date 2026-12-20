//! The revocations of `[[receipts.revoked]]` are written to the durable place at start-up, each
//! only if absent, before the door listens (RCP-4.6a, test case 16 of `user-receipt.md`).

use accipiter_receipt::Revocation;
use accipiter_storage::places::PlaceLocation;

use super::*;

/// A key that is not the receipt key of the tests.
const REVOKED_KID: &str = "0rTZBDqhT6IkJuPAvTL7Ac0Nh7oQYXV0c1b8u0mDF2w";

/// 2026-12-24T09:00:00Z, in nanoseconds since the Unix epoch.
const FROM: i128 = 1_798_102_800_000_000_000;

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
fn rcp_4_6a_a_revocation_of_the_configuration_is_written_before_the_door_listens() {
    let mut configuration = configuration("revocations", UPSTREAM);
    let at = accipiter_core::UtcTimestamp::from_unix_nanoseconds(FROM);
    configuration.startup.revocations = vec![Revocation::new(REVOKED_KID, at).unwrap()];
    let PlaceLocation::Local { path: durable } =
        configuration.startup.storage.durable.location.clone()
    else {
        panic!("the durable place of the tests is local");
    };
    assert_eq!(started(configuration), Ok(()));
    let object = durable.join(format!("receipt-key-revocations/{REVOKED_KID}.json"));
    assert_eq!(
        std::fs::read_to_string(object).unwrap(),
        format!(
            r#"{{"accipiter_revoked_from":"2026-12-24T09:00:00.000000Z","kid":"{REVOKED_KID}"}}"#
        )
    );
}
