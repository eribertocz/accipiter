//! CON-1.4: documents of another contract or another major version are rejected, each with its
//! own error; and the types hold the rules of their schemas.

#![cfg(test)]

mod common;

use accipiter_contracts::documents::audit_record::AuditRecord;
use accipiter_contracts::documents::catalog::Catalog;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::receipt::Receipt;
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_contracts::documents::session::Session;
use accipiter_contracts::{ReadError, read_str, read_value};
use common::read_json;
use serde_json::{Value, json};

fn example(stem: &str) -> Value {
    read_json(&format!("examples/{stem}.json"))
}

fn changed(stem: &str, field: &str, value: Value) -> Value {
    let mut document = example(stem);
    document[field] = value;
    document
}

fn without(stem: &str, field: &str) -> Value {
    let mut document = example(stem);
    document.as_object_mut().unwrap().remove(field);
    document
}

const INVALID_REQUEST: ReadError = ReadError::Invalid {
    contract: "accipiter.request",
};

#[test]
fn con_1_4_unknown_contract_fails() {
    for name in ["accipiter.unknown", "accipiter.result", "menura.query", ""] {
        let document = changed("request", "contract", json!(name));
        assert_eq!(
            read_value::<Request>(&document),
            Err(ReadError::UnknownContract {
                expected: "accipiter.request"
            }),
            "{name}"
        );
    }
}

#[test]
fn con_1_4_another_major_version_fails() {
    for version in ["2.0.0", "0.9.0", "10.0.0", "99999999999999999999999.0.0"] {
        let document = changed("session", "contract_version", json!(version));
        assert_eq!(
            read_value::<Session>(&document),
            Err(ReadError::UnsupportedVersion {
                contract: "accipiter.session",
                supported_major: 1
            }),
            "{version}"
        );
    }
}

#[test]
fn con_1_4_each_rejection_has_its_own_variant() {
    let unknown = read_value::<Request>(&changed("request", "contract", json!("x"))).unwrap_err();
    let version =
        read_value::<Request>(&changed("request", "contract_version", json!("2.0.0"))).unwrap_err();
    assert!(matches!(unknown, ReadError::UnknownContract { .. }));
    assert!(matches!(version, ReadError::UnsupportedVersion { .. }));
    assert_ne!(unknown, version);
}

#[test]
fn con_1_4_the_type_alone_rejects_another_major_version() {
    let document = changed("session", "contract_version", json!("2.0.0"));
    assert!(serde_json::from_value::<Session>(document).is_err());
    let document = changed("session", "contract", json!("accipiter.job"));
    assert!(serde_json::from_value::<Session>(document).is_err());
}

#[test]
fn con_1_4_malformed_contract_fields_are_invalid() {
    for (field, value) in [("contract", json!(1)), ("contract_version", json!("1.0"))] {
        assert_eq!(
            read_value::<Request>(&changed("request", field, value)),
            Err(INVALID_REQUEST)
        );
    }
    assert_eq!(
        read_value::<Request>(&without("request", "contract")),
        Err(INVALID_REQUEST)
    );
    assert_eq!(read_str::<Request>("{"), Err(INVALID_REQUEST));
}

#[test]
fn con_1_4_a_higher_minor_version_reads() {
    let document = changed("request", "contract_version", json!("1.7.3"));
    let request = read_value::<Request>(&document).unwrap();
    assert_eq!(request.contract_version.as_str(), "1.7.3");
}

#[test]
fn con_1_4_unknown_field_fails_where_the_schema_forbids_additional_properties() {
    let document = changed("request", "contract_version", json!("1.1.0"));
    let mut document = document;
    document["new_optional"] = json!(true);
    assert_eq!(read_value::<Request>(&document), Err(INVALID_REQUEST));
}

#[test]
fn con_1_4_unknown_field_is_kept_where_the_schema_allows_additional_properties() {
    let mut document = changed("receipt", "contract_version", json!("1.1.0"));
    document["new_optional"] = json!({"a": 1});
    let receipt = read_value::<Receipt>(&document).unwrap();
    assert_eq!(receipt.additional["new_optional"], json!({"a": 1}));
    assert_eq!(serde_json::to_value(&receipt).unwrap(), document);
}

#[test]
fn rcp_3_4a_a_receipt_has_a_fingerprint_of_this_version_or_of_an_earlier_one() {
    let with_fingerprint = |fingerprint: &str| {
        let mut document = example("receipt");
        document["result"]["fingerprint"] = json!(fingerprint);
        document
    };
    for fingerprint in ["acc-fp2:ab", "acc-fp1:ab"] {
        let document = with_fingerprint(fingerprint);
        let receipt = read_value::<Receipt>(&document).unwrap();
        assert_eq!(serde_json::to_value(&receipt).unwrap(), document);
    }
    for fingerprint in ["acc-fp3:ab", "acc-fp2", "ab", ""] {
        let read = read_value::<Receipt>(&with_fingerprint(fingerprint));
        assert!(read.is_err(), "{fingerprint}");
    }
}

#[test]
fn con_1_2_request_needs_exactly_one_of_query_and_sql() {
    let mut both = example("request");
    both["sql"] = json!("SELECT 1");
    assert_eq!(read_value::<Request>(&both), Err(INVALID_REQUEST));
    assert_eq!(
        read_value::<Request>(&without("request", "query")),
        Err(INVALID_REQUEST)
    );
    let mut sql = without("request", "query");
    sql["sql"] = json!("SELECT 1");
    let request = read_value::<Request>(&sql).unwrap();
    assert!(matches!(request.form, RequestForm::Sql(_)));
}

#[test]
fn con_1_2_defaults_are_not_filled_in() {
    let request = read_value::<Request>(&example("request")).unwrap();
    assert_eq!(request.allow_background, None);
    assert_eq!(serde_json::to_value(&request).unwrap(), example("request"));
}

#[test]
fn con_1_2_constrained_strings_follow_their_schema() {
    let cases = [
        ("request", "idempotency_key", json!("")),
        ("request", "idempotency_key", json!("a".repeat(129))),
        ("request", "idempotency_key", json!("tab\there")),
        ("request", "reference_time", json!("2026-11-28")),
        ("request", "time_zone", json!("")),
        ("request", "result_format", json!("csv")),
        ("request", "allow_background", Value::Null),
    ];
    for (stem, field, value) in cases {
        assert_eq!(
            read_value::<Request>(&changed(stem, field, value.clone())),
            Err(INVALID_REQUEST),
            "{value}"
        );
    }
    let receipt =
        |field: &str, value: Value| read_value::<Receipt>(&changed("receipt", field, value));
    assert!(receipt("receipt_id", json!("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1")).is_err());
    assert!(receipt("data_versions_hash", json!("md5:ab")).is_err());
    assert!(receipt("notices", json!(["data_stale", "data_stale"])).is_err());
    assert!(receipt("session_id", Value::Null).is_ok());
    assert!(receipt("repeatable_until", Value::Null).is_ok());
    assert!(read_value::<Receipt>(&without("receipt", "repeatable_until")).is_err());
    assert!(read_value::<Receipt>(&without("receipt", "session_id")).is_ok());
}

#[test]
fn con_1_2_integer_bounds_follow_their_schema() {
    let mut document = example("receipt");
    document["result"]["rows"] = json!(4_294_967_296_u64);
    assert!(read_value::<Receipt>(&document).is_err());
    document["result"]["rows"] = json!(4_294_967_295_u64);
    assert!(read_value::<Receipt>(&document).is_ok());
    document["audit_link"]["seq"] = json!(0);
    assert!(read_value::<Receipt>(&document).is_err());
}

#[test]
fn con_1_2_conditional_rules_of_the_schemas_hold() {
    let error = without("error", "retry_after_seconds");
    assert_eq!(
        read_value::<ErrorDocument>(&error),
        Err(ReadError::Invalid {
            contract: "accipiter.error"
        })
    );
    let mut forbidden = error;
    forbidden["class"] = json!("forbidden");
    assert!(read_value::<ErrorDocument>(&forbidden).is_ok());
    assert!(read_value::<AuditRecord>(&without("audit_record", "phase")).is_err());
    let mut admin = without("audit_record", "phase");
    admin["kind"] = json!("admin");
    assert!(read_value::<AuditRecord>(&admin).is_ok());
}

#[test]
fn con_1_2_nested_objects_keep_their_additional_properties() {
    let mut document = example("catalog");
    document["datasets"][0]["new_optional"] = json!("kept");
    document["datasets"][0]["fields"][0]["type"]["scale"] = json!(2);
    let catalog = read_value::<Catalog>(&document).unwrap();
    let dataset = &catalog.datasets[0];
    assert_eq!(dataset.described.label.as_deref(), Some("Zone"));
    assert_eq!(dataset.additional.len(), 1);
    assert_eq!(dataset.additional["new_optional"], json!("kept"));
    assert_eq!(serde_json::to_value(&catalog).unwrap(), document);
}

#[test]
fn dis_10_1a_an_ai_context_with_its_source_does_not_read() {
    let mut document = example("catalog");
    document["metrics"][0]["ai_context"] =
        json!({"value": {"synonyms": ["load"]}, "trust": "untrusted_model_content"});
    assert!(read_value::<Catalog>(&document).is_ok());
    document["metrics"][0]["ai_context"]["source"] = json!({"pointer": "/metrics/4"});
    assert!(read_value::<Catalog>(&document).is_err());
}

#[test]
fn dis_2_2a_a_catalog_version_of_another_form_does_not_read() {
    let digits = "4f2a".repeat(16);
    let versions = [
        "v".to_owned(),
        digits.clone(),
        format!("acc-cat2:{digits}"),
        format!("acc-cat1:{}", digits.to_uppercase()),
        format!("acc-cat1:{digits}0"),
    ];
    for version in versions {
        let document = changed("catalog", "catalog_version", json!(version));
        assert!(read_value::<Catalog>(&document).is_err(), "{version}");
    }
}
