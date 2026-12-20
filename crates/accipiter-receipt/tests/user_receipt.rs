//! RCP-1 and RCP-2: what the user-level receipt contains, and what it never holds.

#![cfg(test)]

mod common;

use std::fmt::Write as _;

use accipiter_contracts::canonical::to_canonical_json;
use accipiter_contracts::documents::receipt::Receipt;
use accipiter_contracts::read_value;
use accipiter_receipt::{PERMISSIONS_NOTICE, ReceiptSession, user_receipt};
use aws_lc_rs::digest::{SHA256, digest};
use common::{REQUEST_ID, inputs, text};
use serde_json::{Value, json};

fn document(receipt: &Receipt) -> Value {
    serde_json::from_str(&to_canonical_json(receipt).unwrap()).unwrap()
}

fn built() -> Value {
    document(&user_receipt(inputs()).unwrap())
}

#[test]
fn rcp_2_1_the_receipt_has_every_field_of_the_contract() {
    let receipt = built();
    let read: Receipt = read_value(&receipt).unwrap();
    assert_eq!(document(&read), receipt);
    let mut names: Vec<&str> = receipt
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "audit_link",
            "cache",
            "columns",
            "computed_at",
            "confidence",
            "contract",
            "contract_version",
            "data_versions_hash",
            "delivered_at",
            "engine",
            "freshness",
            "manifest_id",
            "model",
            "notices",
            "permissions_notice",
            "receipt_id",
            "reference_time",
            "repeatable_until",
            "result",
            "session_id",
            "time_zone",
        ]
    );
}

#[test]
fn rcp_2_1_each_field_holds_its_input() {
    let receipt = built();
    assert_eq!(receipt["contract"], "accipiter.receipt");
    assert_eq!(receipt["contract_version"], "1.0.0");
    assert_eq!(receipt["model"], "mh-4f2a");
    assert_eq!(
        receipt["reference_time"],
        "2026-11-28T08:00:00.000000-04:00"
    );
    assert_eq!(receipt["time_zone"], "America/La_Paz");
    assert_eq!(
        receipt["engine"],
        json!({"dialect": "duckdb", "version": "1.4.2"})
    );
    assert_eq!(receipt["result"]["rows"], 2);
    assert_eq!(
        receipt["result"]["fingerprint"],
        inputs().fingerprint.as_str()
    );
}

#[test]
fn rcp_1_6_the_identifier_is_the_request_id() {
    assert_eq!(built()["receipt_id"], REQUEST_ID);
}

#[test]
fn rcp_2_2_computed_and_cached_results_differ_in_cache_and_instants_only() {
    let computed = built();
    assert_eq!(computed["computed_at"], "2026-11-28T12:00:03.120000Z");
    assert_eq!(computed["delivered_at"], "2026-11-28T12:07:41.002000Z");
    assert_eq!(computed["cache"], false);
    let mut cached_inputs = inputs();
    cached_inputs.cache = true;
    cached_inputs.delivered_at = common::at(common::DELIVERED_AT + 60_000_000_000);
    let cached = document(&user_receipt(cached_inputs).unwrap());
    assert_eq!(cached["cache"], true);
    assert_eq!(cached["delivered_at"], "2026-11-28T12:08:41.002000Z");
    assert_eq!(cached["computed_at"], computed["computed_at"]);
    assert_eq!(cached["result"], computed["result"]);
}

#[test]
fn rcp_2_6_each_column_has_its_name_label_and_description_and_no_unit() {
    assert_eq!(
        built()["columns"],
        json!([{
            "name": "energy_kwh",
            "label": "Billed energy",
            "description": "Energy billed in the period"
        }])
    );
}

#[test]
fn rcp_2_7_every_receipt_has_the_same_permissions_notice() {
    let mut other = inputs();
    other.rows = 7;
    other.tables_read.clear();
    for receipt in [built(), document(&user_receipt(other).unwrap())] {
        assert_eq!(
            receipt["permissions_notice"],
            "This result reflects your access permissions."
        );
    }
    assert_eq!(
        PERMISSIONS_NOTICE,
        "This result reflects your access permissions."
    );
}

#[test]
fn rcp_2_9_the_audit_link_is_the_start_record() {
    assert_eq!(
        built()["audit_link"],
        json!({
            "chain_id": "0193a1b0-1111-7222-8333-444455556666",
            "seq": 48_213,
            "hash": "sha256:abababababababababababababababababababababababababababababababab"
        })
    );
}

/// `sha256:` and the hexadecimal SHA-256 of `listed`.
fn sha256(listed: &str) -> String {
    let mut expected = String::from("sha256:");
    for byte in digest(&SHA256, listed.as_bytes()).as_ref() {
        write!(expected, "{byte:02x}").unwrap();
    }
    expected
}

#[test]
fn rcp_2_3_the_hash_lists_the_logical_names_and_their_data_tokens_sorted() {
    let receipt = built();
    let listed = r#"[{"table":"customers","version":"t-7"},{"table":"sales","version":"t-2"}]"#;
    assert_eq!(receipt["manifest_id"], "m-2026-11-28-01");
    assert_eq!(receipt["data_versions_hash"], sha256(listed).as_str());
    assert_eq!(receipt["result"]["page_fingerprint"], Value::Null);
}

#[test]
fn rcp_2_3_the_hash_does_not_depend_on_the_order_tables_are_named() {
    let mut reordered = inputs();
    reordered.tables_read.reverse();
    assert_eq!(
        document(&user_receipt(reordered).unwrap())["data_versions_hash"],
        built()["data_versions_hash"]
    );
}

#[test]
fn rcp_2_3_a_publication_that_changed_one_table_changes_the_hash() {
    let mut changed = inputs();
    changed.tables_read[0].version = accipiter_ports::TableVersion::DataToken("t-3".to_owned());
    assert_ne!(
        document(&user_receipt(changed).unwrap())["data_versions_hash"],
        built()["data_versions_hash"]
    );
}

#[test]
fn rcp_2_4_versioned_up_to_date_tables_are_verifiable_until_readable_until() {
    let receipt = built();
    assert_eq!(receipt["confidence"], "verifiable");
    assert_eq!(receipt["notices"], json!([]));
    assert_eq!(receipt["repeatable_until"], "2026-12-05T06:00:00.000000Z");
    assert_eq!(receipt["session_id"], Value::Null);
}

#[test]
fn rcp_2_4_a_live_table_is_not_reproducible_without_repeat_validity() {
    let mut live = inputs();
    live.tables_read[1] = common::table("customers", None);
    let receipt = document(&user_receipt(live).unwrap());
    let listed = r#"[{"table":"customers","version":null},{"table":"sales","version":"t-2"}]"#;
    assert_eq!(receipt["data_versions_hash"], sha256(listed).as_str());
    assert_eq!(receipt["confidence"], "not_reproducible");
    assert_eq!(receipt["notices"], json!(["live_tables"]));
    assert_eq!(receipt["repeatable_until"], Value::Null);
}

#[test]
fn rcp_2_5_late_data_is_verifiable_with_warnings() {
    let mut late = inputs();
    late.tables_read[0].data_as_of = Some("2026-11-28T05:40:00Z".to_owned());
    late.tables_read[0].fresh = Some("6x".to_owned());
    let receipt = document(&user_receipt(late).unwrap());
    assert_eq!(receipt["confidence"], "verifiable_with_warnings");
    assert_eq!(receipt["notices"], json!(["data_stale"]));
    let mut fresh = inputs();
    fresh.tables_read[0].data_as_of = Some("2026-11-28T11:37:41Z".to_owned());
    fresh.tables_read[0].fresh = Some("1h".to_owned());
    assert_eq!(
        document(&user_receipt(fresh).unwrap())["notices"],
        json!([])
    );
}

#[test]
fn rcp_2_5_an_invalid_data_as_of_counts_as_none() {
    let mut invalid = inputs();
    invalid.tables_read[0].data_as_of = Some("yesterday".to_owned());
    invalid.tables_read[1].data_as_of = Some("2026-11-28T05:40:00Z".to_owned());
    let receipt = document(&user_receipt(invalid.clone()).unwrap());
    assert_eq!(receipt["notices"], json!([]));
    assert_eq!(receipt["freshness"]["data_as_of"], Value::Null);
    invalid.tables_read[0].fresh = Some("1h".to_owned());
    let receipt = document(&user_receipt(invalid).unwrap());
    assert_eq!(receipt["notices"], json!(["data_stale"]));
}

#[test]
fn rcp_2_5a_freshness_states_published_at_and_the_oldest_data_as_of() {
    assert_eq!(
        built()["freshness"],
        json!({"published_at": "2026-11-28T06:00:00Z", "data_as_of": null})
    );
    let mut dated = inputs();
    dated.tables_read[0].data_as_of = Some("2026-11-28T05:40:00Z".to_owned());
    dated.tables_read[1].data_as_of = Some("2026-11-28T05:50:00Z".to_owned());
    assert_eq!(
        document(&user_receipt(dated).unwrap())["freshness"],
        json!({"published_at": "2026-11-28T06:00:00Z", "data_as_of": "2026-11-28T05:40:00Z"})
    );
}

#[test]
fn rcp_2_1_a_session_in_the_past_is_stated_with_its_warning() {
    let mut past = inputs();
    past.session = Some(ReceiptSession {
        session_id: text("0193a1b0-1111-7222-8333-444455556666"),
        past: true,
    });
    let receipt = document(&user_receipt(past).unwrap());
    assert_eq!(
        receipt["session_id"],
        "0193a1b0-1111-7222-8333-444455556666"
    );
    assert_eq!(receipt["confidence"], "verifiable_with_warnings");
    assert_eq!(receipt["notices"], json!(["past_session"]));
}

#[test]
fn rcp_2_10_a_query_over_live_tables_only_without_a_session_keeps_the_values_of_0_3_0() {
    let mut live = inputs();
    live.tables_read = vec![
        common::table("sales", None),
        common::table("customers", None),
    ];
    let receipt = document(&user_receipt(live).unwrap());
    let listed = r#"[{"table":"customers","version":null},{"table":"sales","version":null}]"#;
    assert_eq!(receipt["manifest_id"], "m-2026-11-28-01");
    assert_eq!(receipt["data_versions_hash"], sha256(listed).as_str());
    assert_eq!(receipt["confidence"], "not_reproducible");
    assert_eq!(receipt["notices"], json!(["live_tables"]));
    assert_eq!(
        receipt["freshness"],
        json!({"published_at": "2026-11-28T06:00:00Z", "data_as_of": null})
    );
    assert_eq!(receipt["repeatable_until"], Value::Null);
    assert_eq!(receipt["session_id"], Value::Null);
}

#[test]
fn rcp_2_8_a_readable_until_later_than_the_retention_gives_the_retention() {
    let mut long = inputs();
    long.publication.readable_until = common::at(common::RETENTION_ENDS_AT + 1);
    let receipt = document(&user_receipt(long).unwrap());
    assert_eq!(receipt["repeatable_until"], "2031-11-27T00:00:00.000000Z");
}

/// Every string of `value`, keys included.
fn strings(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) => found.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(members) => {
            for (name, member) in members {
                found.push(name.clone());
                strings(member, found);
            }
        }
        _ => {}
    }
}

/// What the request around this receipt held and the receipt must not: a result value, an
/// access token, the identity of who queried, a role, an attribute, the SQL and the physical
/// names of the plan. All invented.
const NEVER: &[&str] = &[
    "Billed 1234.5",
    "eyJhbGciOiJFZERTQSJ9",
    "ana.quispe",
    "role_finance",
    "region=north",
    "SELECT",
    "warehouse.fact_sales_2026",
    "dim_customer_v3",
    "subject",
    "roles",
    "sql",
    "token",
];

#[test]
fn rcp_1_3_a_receipt_holds_no_value_token_ticket_or_credential() {
    let mut found = Vec::new();
    strings(&built(), &mut found);
    for text in &found {
        for forbidden in &NEVER[..2] {
            assert!(!text.contains(forbidden), "{text}");
        }
        assert!(!text.to_lowercase().contains("token"), "{text}");
        assert!(!text.to_lowercase().contains("ticket"), "{text}");
    }
}

#[test]
fn rcp_1_4_a_receipt_holds_no_identity_role_sql_or_physical_name() {
    let mut found = Vec::new();
    strings(&built(), &mut found);
    for text in &found {
        for forbidden in NEVER {
            assert!(!text.contains(forbidden), "{forbidden} in {text}");
        }
    }
}

#[test]
fn rcp_3_6_the_receipt_states_the_engine_and_its_version() {
    let mut other = inputs();
    other.engine = accipiter_receipt::EngineVersion {
        dialect: serde_json::from_str(r#""clickhouse""#).unwrap(),
        version: text("25.8.1"),
    };
    let receipt = document(&user_receipt(other).unwrap());
    assert_eq!(
        receipt["engine"],
        json!({"dialect": "clickhouse", "version": "25.8.1"})
    );
    assert_eq!(
        built()["engine"],
        json!({"dialect": "duckdb", "version": "1.4.2"})
    );
    assert_eq!(
        receipt["result"]["fingerprint"],
        built()["result"]["fingerprint"],
        "equal fingerprints are compared together with the engine that states them"
    );
}
