//! The audit component against a test implementation of the storage interface: AUD-1, AUD-2.2,
//! AUD-3.1, AUD-3.3, AUD-3.4 and AUD-3.5 (profile of 0.3.0).

#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_audit::{
    AdminAction, Asked, AskedFilter, AuditError, AuditEvent, CancelledBy, FilterValue, Form,
    GroupCommit, Pinned, Plan, RecordedIdentity, RequestEnd, RequestStart, ResultSummary,
    SessionEnd, Status,
};
use accipiter_contracts::Uuid;
use common::{
    Bench, bench, block_on, check_chain, context, identity, new_log, records, request_id, settle,
    shutdown, start,
};

#[test]
fn aud_1_1_the_start_record_returns_only_after_the_store_confirms_it() {
    let Bench { store, time, log } = bench(GroupCommit::new(0, 256, 2_000).unwrap());
    block_on(async {
        log.start().await.unwrap();
        store.slow_down(Duration::from_millis(50));
        let recording = {
            let log = Arc::clone(&log);
            tokio::spawn(async move { log.record(&start(1)).await })
        };
        settle().await;
        time.advance(Duration::from_millis(49));
        settle().await;
        assert!(!recording.is_finished());
        assert_eq!(store.stored().len(), 1, "only the start-up record");
        time.advance(Duration::from_millis(1));
        settle().await;
        assert!(recording.is_finished());
        assert!(recording.await.unwrap().is_ok());
    });
    assert_eq!(store.stored().len(), 2);
}

#[test]
fn aud_1_2_a_store_down_answers_unavailable_and_not_ready_until_it_returns() {
    let (store, log) = new_log();
    assert!(!log.is_ready());
    block_on(log.start()).unwrap();
    assert!(log.is_ready());
    store.down.store(true, Ordering::SeqCst);
    let error = block_on(log.record(&start(1))).unwrap_err();
    assert_eq!(error, AuditError::Unavailable);
    assert_eq!(error.code().text(), "ACC_AUD_UNAVAILABLE");
    assert!(!log.is_ready());
    assert_eq!(store.stored().len(), 1);
    store.down.store(false, Ordering::SeqCst);
    block_on(log.record(&start(2))).unwrap();
    assert!(log.is_ready());
    let records = check_chain(&store, &log);
    assert_eq!(records.len(), 2, "the failed position is reused");
    assert_eq!(records[1]["request_id"], request_id(2).to_string());
}

#[test]
fn aud_1_2_until_the_startup_record_is_confirmed_every_event_is_unavailable() {
    let (store, log) = new_log();
    store.down.store(true, Ordering::SeqCst);
    assert_eq!(block_on(log.start()), Err(AuditError::Unavailable));
    assert_eq!(
        block_on(log.record(&start(1))),
        Err(AuditError::Unavailable)
    );
    assert!(!log.is_ready());
    store.down.store(false, Ordering::SeqCst);
    block_on(log.record(&start(2))).unwrap();
    let records = check_chain(&store, &log);
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["kind"], "system");
    assert_eq!(records[0]["asked"]["action"], "startup");
    assert_eq!(records[0]["prev_hash"], serde_json::Value::Null);
    assert_eq!(records[1]["request_id"], request_id(2).to_string());
}

#[test]
fn aud_1_3_records_are_written_only_if_absent_and_never_updated() {
    let (store, log) = new_log();
    block_on(log.start()).unwrap();
    for number in 1..=20 {
        block_on(log.record(&start(number))).unwrap();
    }
    assert_eq!(store.updates.load(Ordering::SeqCst), 0);
    assert_eq!(store.creates.load(Ordering::SeqCst), 21);
    let next =
        accipiter_ports::ObjectKey::new(&format!("audit/{}/{:020}.json", log.chain_id(), 22))
            .unwrap();
    store
        .objects
        .lock()
        .unwrap()
        .insert(next.clone(), b"not a record of this chain".to_vec());
    assert_eq!(
        block_on(log.record(&start(21))),
        Err(AuditError::Unavailable)
    );
    assert!(!log.is_ready());
    assert_eq!(
        store.objects.lock().unwrap()[&next],
        b"not a record of this chain"
    );
}

#[test]
fn aud_1_3_a_record_whose_confirmation_was_lost_is_kept_and_the_chain_moves_past_it() {
    let (store, log) = new_log();
    block_on(log.start()).unwrap();
    store.lose_confirmation.store(true, Ordering::SeqCst);
    assert_eq!(
        block_on(log.record(&start(1))),
        Err(AuditError::Unavailable)
    );
    block_on(log.record(&start(2))).unwrap();
    let records = check_chain(&store, &log);
    assert_eq!(records.len(), 3);
    assert_eq!(records[1]["request_id"], request_id(1).to_string());
    assert_eq!(records[2]["request_id"], request_id(2).to_string());
}

#[test]
fn aud_1_4_no_token_value_or_sql_in_a_thousand_records() {
    const TOKEN: &str = "eyJhbGciOiJSUzI1NiJ9.invented-token-payload.invented-signature";
    const VALUE: &str = "attribute-value-north-7731";
    const SQL: &str = "SELECT energy FROM readings WHERE zone = $1";
    let (store, log) = new_log();
    let identity = identity();
    assert!(identity.attributes.values().any(|value| value == VALUE));
    for number in 0..1_000_u16 {
        let event = match number % 3 {
            0 => AuditEvent::RequestStart(Box::new(RequestStart {
                context: context(number),
                pinned: None,
                asked: Some(Asked {
                    metrics: vec!["energy".to_owned()],
                    dimensions: vec!["zone.name".to_owned()],
                    filters: vec![AskedFilter {
                        fields: vec!["ZONE.NAME".to_owned()],
                        operator: "=".to_owned(),
                        values: vec![FilterValue::Masked],
                        inlined: false,
                    }],
                    form: Form::Sql,
                    target: None,
                }),
                plan: Some(plan()),
                sealed: None,
            })),
            1 => AuditEvent::RequestEnd(end(number, Status::Ok)),
            _ => AuditEvent::Rejection {
                context: context(number),
                code: "ACC_IDN_SIGNATURE_INVALID",
            },
        };
        block_on(log.record(&event)).unwrap();
    }
    assert_eq!(records(&store).len(), 1_001);
    for (_, bytes) in store.stored() {
        let text = String::from_utf8(bytes).unwrap();
        for secret in [TOKEN, VALUE, SQL, "SELECT", "invented-token"] {
            assert!(!text.contains(secret), "{secret} in a record");
        }
    }
}

#[test]
fn aud_1_5_the_log_alone_writes_its_chain_from_the_events_it_is_handed() {
    let (store, log) = new_log();
    block_on(log.record(&shutdown())).unwrap();
    let prefix = log.chain_prefix().unwrap();
    assert!(store.stored().iter().all(|(key, _)| key.is_under(&prefix)));
    assert_eq!(check_chain(&store, &log).len(), 2);
}

#[test]
fn aud_2_2_a_rejection_has_one_end_record_with_its_exact_code() {
    let (store, log) = new_log();
    block_on(log.record(&AuditEvent::Rejection {
        context: context(9),
        code: "ACC_IDN_SIGNATURE_INVALID",
    }))
    .unwrap();
    let records = check_chain(&store, &log);
    let of_request: Vec<_> = records
        .iter()
        .filter(|record| record.get("request_id") == Some(&request_id(9).to_string().into()))
        .collect();
    assert_eq!(of_request.len(), 1);
    let record = of_request[0];
    assert_eq!(record["kind"], "request");
    assert_eq!(record["phase"], "end");
    assert_eq!(record["purpose"], "query");
    assert_eq!(
        record["outcome"],
        serde_json::json!({ "status": "error", "code": "ACC_IDN_SIGNATURE_INVALID" })
    );
}

#[test]
fn aud_3_1_the_clear_text_fields_of_a_request() {
    let (store, log) = new_log();
    block_on(log.record(&AuditEvent::RequestStart(Box::new(RequestStart {
        context: context(1),
        pinned: Some(Pinned {
            model: "energy@3".to_owned(),
            manifest_id: "manifest-42".to_owned(),
            reference_time: "2026-11-28T00:00:00Z".to_owned(),
            time_zone: "Europe/Madrid".to_owned(),
        }),
        asked: Some(Asked {
            metrics: vec!["energy".to_owned()],
            dimensions: vec!["zone.name".to_owned()],
            filters: Vec::new(),
            form: Form::Query,
            target: None,
        }),
        plan: Some(plan()),
        sealed: None,
    }))))
    .unwrap();
    let record = &check_chain(&store, &log)[1];
    assert_eq!(record["phase"], "start");
    assert_eq!(record["door"], "api");
    assert_eq!(record["lane"], "screen");
    assert_eq!(
        record["identity"],
        serde_json::json!({
            "issuer_id": "company",
            "subject": "u-123",
            "user_type": "internal",
            "actor": "ceyx",
            "token_id": "jti-0001",
        })
    );
    assert_eq!(record["scopes"], serde_json::json!(["accipiter:query"]));
    assert_eq!(record["roles"], serde_json::json!(["zone_analyst"]));
    assert_eq!(record["attribute_names"], serde_json::json!(["zone"]));
    assert_eq!(record["pinned"]["manifest_id"], "manifest-42");
    assert_eq!(record["asked"]["form"], "query");
}

#[test]
fn aud_4_11_aud_4_12_asked_filters_are_written_with_their_masks() {
    let (store, log) = new_log();
    block_on(log.record(&AuditEvent::RequestStart(Box::new(RequestStart {
        context: context(1),
        pinned: None,
        asked: Some(Asked {
            metrics: Vec::new(),
            dimensions: vec!["customers.zone".to_owned()],
            filters: vec![
                AskedFilter {
                    fields: vec!["CUSTOMERS.ZONE".to_owned()],
                    operator: "=".to_owned(),
                    values: vec![FilterValue::Bound(serde_json::json!("North"))],
                    inlined: false,
                },
                AskedFilter {
                    fields: vec!["CUSTOMERS.EMAIL".to_owned()],
                    operator: "LIKE".to_owned(),
                    values: vec![FilterValue::Masked],
                    inlined: false,
                },
                AskedFilter {
                    fields: vec!["CUSTOMERS.ZONE".to_owned()],
                    operator: "=".to_owned(),
                    values: Vec::new(),
                    inlined: true,
                },
            ],
            form: Form::Query,
            target: None,
        }),
        plan: None,
        sealed: None,
    }))))
    .unwrap();
    let record = &check_chain(&store, &log)[1];
    assert_eq!(
        record["asked"]["filters"],
        serde_json::json!([
            {"fields": ["CUSTOMERS.ZONE"], "operator": "=", "values": ["North"], "inlined": false},
            {"fields": ["CUSTOMERS.EMAIL"], "operator": "LIKE", "values": ["<masked>"],
             "inlined": false},
            {"fields": ["CUSTOMERS.ZONE"], "operator": "=", "values": [], "inlined": true},
        ])
    );
}

#[test]
fn aud_3_3_the_plan_is_recorded_by_its_hash_only() {
    let (store, log) = new_log();
    block_on(log.record(&AuditEvent::RequestStart(Box::new(RequestStart {
        context: context(1),
        pinned: None,
        asked: None,
        plan: Some(plan()),
        sealed: None,
    }))))
    .unwrap();
    let record = &check_chain(&store, &log)[1];
    let plan = record["plan"].as_object().unwrap();
    assert_eq!(plan["plan_hash"], plan_hash());
    let mut names: Vec<&str> = plan.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "cache_key",
            "data_source",
            "dialect",
            "plan_hash",
            "producer"
        ]
    );
}

#[test]
fn aud_3_4_the_instant_is_utc_with_microseconds_from_the_injected_clock() {
    let (store, log) = new_log();
    block_on(log.record(&shutdown())).unwrap();
    for record in records(&store) {
        assert_eq!(record["time"], "2026-11-28T12:00:03.100000Z");
    }
}

#[test]
fn aud_3_5c_the_first_record_is_startup_and_hashes_are_sha256_hex() {
    let (store, log) = new_log();
    block_on(log.start()).unwrap();
    block_on(log.record(&start(1))).unwrap();
    block_on(log.record(&shutdown())).unwrap();
    let records = check_chain(&store, &log);
    assert_eq!(records.len(), 3);
    assert_eq!(
        log.chain_id().to_string().as_bytes()[14],
        b'7',
        "UUID version 7"
    );
    assert_eq!(records[0]["seq"], 1);
    assert_eq!(records[0]["kind"], "system");
    assert_eq!(
        records[0]["asked"],
        serde_json::json!({ "action": "startup" })
    );
    assert_eq!(records[0]["outcome"], serde_json::json!({ "status": "ok" }));
    let hash = records[1]["hash"].as_str().unwrap();
    assert!(hash.starts_with("sha256:"));
    assert_eq!(records[2]["prev_hash"].as_str(), Some(hash));
    assert_eq!(hash.len(), 71);
    assert!(
        hash.bytes()
            .skip(7)
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    assert_eq!(
        records[2]["asked"],
        serde_json::json!({ "action": "shutdown" })
    );
}

#[test]
fn aud_3_5c_the_outcome_has_its_status_and_a_code_exactly_when_not_ok() {
    let (store, log) = new_log();
    block_on(log.record(&AuditEvent::RequestEnd(end(1, Status::Ok)))).unwrap();
    let cancelled = Status::Cancelled {
        code: "ACC_REC_CANCELLED".into(),
        by: CancelledBy::Client,
    };
    block_on(log.record(&AuditEvent::RequestEnd(end(2, cancelled)))).unwrap();
    let records = check_chain(&store, &log);
    assert_eq!(records[1]["outcome"]["status"], "ok");
    assert_eq!(records[1]["outcome"]["rows"], 12);
    assert!(records[1]["outcome"].get("code").is_none());
    assert_eq!(records[1]["timings_ms"]["execute"], 5);
    assert_eq!(
        records[2]["outcome"],
        serde_json::json!({
            "status": "cancelled",
            "code": "ACC_REC_CANCELLED",
            "cancelled_by": "client",
            "rows": 12,
            "bytes": 340,
            "cache": false,
            "result_fingerprint": "acc-fp2:invented",
            "receipt_id": "receipt-1",
            "shared_execution": false,
        })
    );
}

#[test]
fn aud_3_5a_an_admin_record_carries_the_action_its_target_and_the_outcome() {
    let (store, log) = new_log();
    let action = AdminAction {
        request_id: Some(request_id(3)),
        identity: Some(RecordedIdentity::from(&identity())),
        action: "adminActivateModel".to_owned(),
        target: Some("energy-3".to_owned()),
        purge: None,
    };
    block_on(log.record(&AuditEvent::AdminStart(action.clone()))).unwrap();
    block_on(log.record(&AuditEvent::AdminEnd {
        action,
        status: Status::Error {
            code: "ACC_ADM_MODEL_INVALID".into(),
        },
    }))
    .unwrap();
    let records = check_chain(&store, &log);
    let (start, end) = (&records[1], &records[2]);
    for record in [start, end] {
        assert_eq!(record["kind"], "admin");
        assert_eq!(record["request_id"], request_id(3).to_string());
        assert_eq!(
            record["asked"],
            serde_json::json!({ "action": "adminActivateModel", "target": "energy-3" })
        );
    }
    assert_eq!(start["phase"], "start");
    assert!(start.get("outcome").is_none());
    assert_eq!(end["phase"], "end");
    assert_eq!(
        end["outcome"],
        serde_json::json!({ "status": "error", "code": "ACC_ADM_MODEL_INVALID" })
    );
}

#[test]
fn aud_3_5a_an_admin_route_without_a_path_parameter_has_no_target() {
    let (store, log) = new_log();
    let action = AdminAction {
        request_id: Some(request_id(4)),
        identity: None,
        action: "adminListModels".to_owned(),
        target: None,
        purge: None,
    };
    block_on(log.record(&AuditEvent::AdminEnd {
        action,
        status: Status::Error {
            code: "ACC_IDN_TOKEN_EXPIRED".into(),
        },
    }))
    .unwrap();
    let record = &check_chain(&store, &log)[1];
    assert_eq!(
        record["asked"],
        serde_json::json!({ "action": "adminListModels" })
    );
    assert!(record.get("identity").is_none());
    assert_eq!(record["outcome"]["code"], "ACC_IDN_TOKEN_EXPIRED");
}

#[test]
fn aud_2_5_a_session_route_has_one_end_record_with_its_action_session_and_pin() {
    let (store, log) = new_log();
    let session_id = "0193a1b0-1111-7222-8333-444455556666";
    let mut session_context = context(5);
    session_context.session_id = Some(Uuid::try_from(session_id.to_owned()).unwrap());
    block_on(log.record(&AuditEvent::SessionEnd(SessionEnd {
        context: session_context,
        action: "renewSession",
        target: Some("0193a1b0-0000-7222-8333-444455556666".to_owned()),
        pinned: Some(Pinned {
            model: "mh-4f2a".to_owned(),
            manifest_id: "m-2026-11-28-01".to_owned(),
            reference_time: "2026-11-28T12:00:00.000000Z".to_owned(),
            time_zone: "America/La_Paz".to_owned(),
        }),
        status: Status::Ok,
        timings_ms: BTreeMap::from([("identify".to_owned(), 1)]),
    })))
    .unwrap();
    let renewed = &check_chain(&store, &log)[1];
    assert_eq!(renewed["kind"], "request");
    assert_eq!(renewed["phase"], "end");
    assert_eq!(renewed["purpose"], "query");
    assert_eq!(renewed["session_id"], session_id);
    assert_eq!(
        renewed["asked"],
        serde_json::json!({
            "action": "renewSession",
            "target": "0193a1b0-0000-7222-8333-444455556666"
        })
    );
    assert_eq!(renewed["pinned"]["manifest_id"], "m-2026-11-28-01");
    assert_eq!(renewed["outcome"], serde_json::json!({ "status": "ok" }));
    assert_eq!(renewed["timings_ms"], serde_json::json!({ "identify": 1 }));
}

#[test]
fn aud_2_5_a_rejected_session_route_has_its_action_and_exact_code_only() {
    let (store, log) = new_log();
    block_on(log.record(&AuditEvent::SessionEnd(SessionEnd {
        context: context(6),
        action: "describeSession",
        target: None,
        pinned: None,
        status: Status::Error {
            code: "ACC_SES_TICKET_SIGNATURE".into(),
        },
        timings_ms: BTreeMap::new(),
    })))
    .unwrap();
    let rejected = &check_chain(&store, &log)[1];
    assert_eq!(rejected["kind"], "request");
    assert_eq!(rejected["phase"], "end");
    assert_eq!(
        rejected["asked"],
        serde_json::json!({ "action": "describeSession" })
    );
    assert!(rejected.get("session_id").is_none());
    assert!(rejected.get("pinned").is_none());
    assert_eq!(
        rejected["outcome"],
        serde_json::json!({ "status": "error", "code": "ACC_SES_TICKET_SIGNATURE" })
    );
}

#[test]
fn aud_3_5_concurrent_events_get_consecutive_positions_with_no_gap() {
    let (store, log) = new_log();
    let log = Arc::new(log);
    block_on(async {
        let tasks: Vec<_> = (0..200_u16)
            .map(|number| {
                let log = Arc::clone(&log);
                tokio::spawn(async move { log.record(&start(number)).await })
            })
            .collect();
        for task in tasks {
            task.await.unwrap().unwrap();
        }
    });
    let records = check_chain(&store, &log);
    assert_eq!(records.len(), 201);
    let startups = records
        .iter()
        .filter(|record| record["kind"] == "system")
        .count();
    assert_eq!(startups, 1);
}

fn plan_hash() -> String {
    format!("sha256:{}", "ab".repeat(32))
}

fn plan() -> Plan {
    Plan {
        plan_hash: plan_hash(),
        cache_key: "cache-key-1".to_owned(),
        producer: "menura-core 1.4.0".to_owned(),
        dialect: "invented-dialect".to_owned(),
        data_source: "warehouse".to_owned(),
    }
}

fn end(number: u16, status: Status) -> RequestEnd {
    RequestEnd {
        context: context(number),
        status,
        result: Some(ResultSummary {
            rows: 12,
            bytes: 340,
            cache: false,
            result_fingerprint: "acc-fp2:invented".to_owned(),
            receipt_id: "receipt-1".to_owned(),
            shared_execution: false,
        }),
        timings_ms: BTreeMap::from([("execute".to_owned(), 5)]),
        warnings: Vec::new(),
    }
}

#[test]
fn rcp_2_9_a_confirmed_record_answers_its_chain_its_sequence_and_its_hash() {
    let (store, log) = new_log();
    let position = block_on(log.record(&start(1))).unwrap();
    let records = check_chain(&store, &log);
    assert_eq!(position.chain_id, log.chain_id().to_string());
    assert_eq!(position.seq.get(), 2);
    assert_eq!(records[1]["hash"], position.hash.as_str());
}
