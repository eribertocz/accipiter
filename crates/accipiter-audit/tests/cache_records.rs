//! The records of what the cache forgets: the purges (CCH-7.2) and the withdrawn publications
//! (CCH-6.4).

#![cfg(test)]

mod common;

use accipiter_audit::{AdminAction, AuditEvent, RecordedIdentity, Status};
use accipiter_ports::{ManifestId, PurgeRange, RecordedPurge, Withdrawal};
use common::{block_on, check_chain, identity, new_log, request_id};

#[test]
fn cch_7_2_the_records_of_a_purge_have_its_range_and_the_end_its_mark() {
    let (store, log) = new_log();
    let id = "a".repeat(32);
    let ranges = [
        (PurgeRange::All, serde_json::json!({})),
        (
            PurgeRange::Table("sales".to_owned()),
            serde_json::json!({ "table": "sales" }),
        ),
        (
            PurgeRange::Publication(ManifestId::new(&id).unwrap()),
            serde_json::json!({ "manifest_id": id }),
        ),
    ];
    for (range, _) in &ranges {
        let action = |mark| AdminAction {
            request_id: Some(request_id(3)),
            identity: Some(RecordedIdentity::from(&identity())),
            action: "adminPurgeCache".to_owned(),
            target: None,
            purge: Some(RecordedPurge {
                range: range.clone(),
                mark,
            }),
        };
        block_on(log.record(&AuditEvent::AdminStart(action(None)))).unwrap();
        let end = AuditEvent::AdminEnd {
            action: action(Some(4)),
            status: Status::Ok,
        };
        block_on(log.record(&end)).unwrap();
    }
    let records = check_chain(&store, &log);
    for (pair, (range, mut asked)) in records[1..].chunks(2).zip(ranges) {
        asked["action"] = "adminPurgeCache".into();
        asked["range"] = range.name().into();
        assert_eq!((&pair[0]["asked"], &pair[1]["asked"]), (&asked, &asked));
        assert!(pair[0].get("outcome").is_none());
        let outcome = serde_json::json!({ "status": "ok", "mark": 4 });
        assert_eq!(pair[1]["outcome"], outcome);
    }
}

#[test]
fn cch_6_4_the_record_of_a_withdrawal_has_the_publication_and_the_entries_removed() {
    let (store, log) = new_log();
    let id = "b".repeat(32);
    block_on(log.record(&AuditEvent::PublicationWithdrawn(Withdrawal {
        manifest_id: ManifestId::new(&id).unwrap(),
        removed: 7,
    })))
    .unwrap();
    let record = &check_chain(&store, &log)[1];
    assert_eq!(record["kind"], "system");
    let asked = serde_json::json!({ "action": "cache_publication_withdrawn", "manifest_id": id });
    assert_eq!(record["asked"], asked);
    let outcome = serde_json::json!({ "status": "ok", "entries_removed": 7 });
    assert_eq!(record["outcome"], outcome);
}
