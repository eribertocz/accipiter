//! ERR-1 and ERR-2: the codes, their fixed messages and the error document Accipiter builds.

#![cfg(test)]

mod common;

use std::collections::BTreeSet;

use accipiter_contracts::codes::{
    AlarmCode, ErrorCode, ExecutionCode, IdentityCause, StartupCode, TicketCause,
};
use accipiter_contracts::documents::error::{Diagnostic, ErrorClass, ErrorDocument, ErrorSource};
use accipiter_contracts::failure::{AccipiterError, RetryAfterRequired, unexpected_failure};
use accipiter_contracts::{RequestId, Uuid};
use common::{contracts_directory, read_json};
use serde_json::Value;

const REQUEST_ID: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b";

fn request_id() -> RequestId {
    RequestId::parse(REQUEST_ID).unwrap()
}

fn specification(relative: &str) -> String {
    std::fs::read_to_string(contracts_directory().join("..").join(relative)).unwrap()
}

/// The code and the second cell of every table row of `text` whose first cell is a code.
fn code_rows(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
            let code = cells
                .first()?
                .trim()
                .strip_prefix("`ACC_")?
                .strip_suffix('`')?;
            Some((format!("ACC_{code}"), cells.get(1)?.trim().to_owned()))
        })
        .collect()
}

/// The ERR-1.10 table of `spec/behavior/errors.md`.
fn message_table() -> Vec<(String, String)> {
    let text = specification("behavior/errors.md");
    let (_, from) = text.split_once("**ERR-1.10.**").unwrap();
    let (section, _) = from.split_once("## ERR-2").unwrap();
    code_rows(section)
}

/// The class cell of every row of the registry, by code.
fn registry() -> Vec<(String, String)> {
    code_rows(&specification("reference/error-codes.md"))
}

fn class_text(class: ErrorClass) -> String {
    serde_json::to_value(class)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

fn document_of(code: ErrorCode) -> ErrorDocument {
    let error = AccipiterError::new(code, request_id());
    let error = if code.requires_retry_after() {
        error.with_retry_after_seconds(30)
    } else {
        error
    };
    error.document().unwrap()
}

#[test]
fn err_1_1_every_code_is_in_the_registry_with_its_class() {
    let registry = registry();
    for code in ErrorCode::ALL {
        let (_, class) = registry
            .iter()
            .find(|(text, _)| text == code.text())
            .unwrap_or_else(|| panic!("{} is not in the registry", code.text()));
        let expected = class_text(code.class());
        let by_status = match code.class() {
            ErrorClass::Unauthenticated => "401",
            ErrorClass::Forbidden => "403",
            ErrorClass::RateLimited => "429",
            _ => "\u{0}",
        };
        assert!(
            class.contains(&format!("`{expected}`")) || class.contains(by_status),
            "{}: {class}",
            code.text()
        );
    }
    for cause in IdentityCause::ALL {
        let (_, class) = registry
            .iter()
            .find(|(text, _)| text == cause.text())
            .unwrap_or_else(|| panic!("{} is not in the registry", cause.text()));
        assert_eq!(class, "401 `invalid_token`", "{}", cause.text());
        assert_eq!(cause.class(), ErrorClass::Unauthenticated);
    }
}

/// Every code that raises an alarm is in the registry with the class "Alarm" (or "Result of
/// verifying, and alarm" for `ACC_AUD_INTEGRITY_BROKEN`, AUD-8.3a), has its message
/// in the ERR-1.10 table, and raises a type of the closed list of alarms (AUD-7.4, ADM-6.3).
#[test]
fn aud_7_4_every_alarm_code_is_in_the_registry_as_an_alarm() {
    let registry = registry();
    let table = message_table();
    let alarms = specification("reference/alarms.md");
    for code in AlarmCode::ALL {
        let (_, class) = registry
            .iter()
            .find(|(text, _)| text == code.text())
            .unwrap_or_else(|| panic!("{} is not in the registry", code.text()));
        let alarm = class.starts_with("Alarm") || class.ends_with("and alarm");
        assert!(alarm, "{}: {class}", code.text());
        let (_, message) = table
            .iter()
            .find(|(text, _)| text == code.text())
            .unwrap_or_else(|| panic!("{} has no message", code.text()));
        assert_eq!(code.message(), message, "{}", code.text());
        assert!(
            alarms.contains(&format!("| `{}` |", code.alarm_type())),
            "{}",
            code.alarm_type()
        );
        assert_eq!(ErrorCode::from_text(code.text()), None);
    }
}

#[test]
fn err_1_1_every_code_has_one_text() {
    let mut texts = BTreeSet::new();
    for code in ErrorCode::ALL {
        assert!(texts.insert(code.text()), "{}", code.text());
        assert_eq!(ErrorCode::from_text(code.text()), Some(*code));
    }
    for cause in IdentityCause::ALL {
        assert!(texts.insert(cause.text()), "{}", cause.text());
        assert_eq!(ErrorCode::from_text(cause.text()), None);
    }
}

#[test]
fn err_1_5_every_message_equals_the_table() {
    let table = message_table();
    for code in ErrorCode::ALL {
        let text = code.text();
        let rows: Vec<&String> = table
            .iter()
            .filter(|(row, _)| row == text)
            .map(|(_, message)| message)
            .collect();
        assert_eq!(rows.len(), 1, "{text} must have exactly one row");
        let message = rows[0];
        assert_eq!(code.message(), message, "{text}");
        assert_eq!(document_of(*code).message.as_str(), message, "{text}");
    }
}

#[test]
fn err_1_10_every_startup_code_does_not_start_and_has_the_message_of_the_table() {
    let registry = registry();
    let table = message_table();
    let mut texts = BTreeSet::new();
    for code in StartupCode::ALL {
        let text = code.text();
        assert!(texts.insert(text), "{text}");
        assert_eq!(ErrorCode::from_text(text), None, "{text}");
        let class = registry
            .iter()
            .find(|(row, _)| row == text)
            .map(|(_, class)| class.as_str());
        assert_eq!(class, Some("Does not start"), "{text}");
        let message = table
            .iter()
            .find(|(row, _)| row == text)
            .map(|(_, message)| message.as_str());
        assert_eq!(message, Some(code.message()), "{text}");
    }
    assert!(texts.contains("ACC_IDN_TRUST_BUNDLE_INVALID"));
    assert!(texts.contains("ACC_OPS_LOCAL_PLACE_SHARED"));
}

/// The table also lists the codes of the version in work before they are variants (ERR-1.10).
#[test]
fn err_1_10_rows_of_codes_without_a_variant_are_allowed() {
    let table = message_table();
    let variants: BTreeSet<&str> = ErrorCode::ALL.iter().map(|code| code.text()).collect();
    let mut rows = BTreeSet::new();
    for (text, message) in &table {
        assert!(rows.insert(text.as_str()), "{text} has more than one row");
        assert_ne!(message, "", "{text}");
    }
    assert!(variants.is_subset(&rows));
}

#[test]
fn err_1_5_no_message_carries_a_value_from_the_request() {
    let secret = "SELECT secret_column FROM customers WHERE id = 42";
    let diagnostic: Diagnostic = serde_json::from_value(serde_json::json!({
        "code": "EQRY-04",
        "message": secret,
        "location": "/query/limit",
    }))
    .unwrap();
    for code in ErrorCode::ALL {
        let error = AccipiterError::new(*code, request_id())
            .with_location(format!("/query/{secret}"))
            .with_diagnostics(vec![diagnostic.clone()])
            .with_retry_after_seconds(5);
        let document = error.document().unwrap();
        assert_eq!(document.message.as_str(), code.message());
        assert!(!document.message.as_str().contains("secret"));
    }
}

#[test]
fn err_1_9_an_unexpected_failure_becomes_internal_without_detail() {
    let failure = std::io::Error::other("disk /var/lib/accipiter/store.db is corrupt");
    let document = unexpected_failure(&failure, request_id());
    assert_eq!(document.code.as_str(), "ACC_INTERNAL");
    assert_eq!(document.class, ErrorClass::Internal);
    assert_eq!(document.source, ErrorSource::Accipiter);
    assert_eq!(document.message.as_str(), "An unexpected error occurred.");
    assert_eq!(document.request_id.as_str(), REQUEST_ID);
    assert_eq!(document.location, None);
    assert_eq!(document.retry_after_seconds, None);
    assert_eq!(document.diagnostics, None);
    assert!(document.additional.is_empty());
    let text = serde_json::to_string(&document).unwrap();
    assert!(!text.contains("corrupt") && !text.contains("/var/lib"));
}

/// Checks `document` against the constraints of `spec/contracts/schemas/error.schema.json`.
fn validate(document: &Value) {
    let schema = read_json("schemas/error.schema.json");
    let properties = schema["properties"].as_object().unwrap();
    for required in schema["required"].as_array().unwrap() {
        assert!(
            document.get(required.as_str().unwrap()).is_some(),
            "{required}"
        );
    }
    assert_eq!(document["contract"], properties["contract"]["const"]);
    assert!(
        document["contract_version"]
            .as_str()
            .unwrap()
            .starts_with("1.")
    );
    for name in ["class", "source"] {
        assert!(
            properties[name]["enum"]
                .as_array()
                .unwrap()
                .contains(&document[name])
        );
    }
    for name in ["code", "message"] {
        assert_ne!(document[name].as_str().unwrap(), "");
    }
    Uuid::try_from(document["request_id"].as_str().unwrap().to_owned()).unwrap();
    let conditional = schema["if"]["properties"]["class"]["enum"]
        .as_array()
        .unwrap();
    if conditional.contains(&document["class"]) {
        assert!(document["retry_after_seconds"].is_u64());
    }
    let read: ErrorDocument = accipiter_contracts::read_value(document).unwrap();
    assert_eq!(&serde_json::to_value(read).unwrap(), document);
}

#[test]
fn err_2_1_every_document_validates_against_the_schema() {
    for code in ErrorCode::ALL {
        let value = serde_json::to_value(document_of(*code)).unwrap();
        validate(&value);
        assert_eq!(value["code"], code.text());
        assert_eq!(value["source"], "accipiter");
        assert_eq!(value["request_id"], REQUEST_ID);
        assert_eq!(value["contract_version"], "1.0.0");
        assert!(value.get("location").is_none());
        assert!(value.get("diagnostics").is_none());
        assert_eq!(
            value.get("retry_after_seconds").is_some(),
            code.requires_retry_after()
        );
    }
    let value = serde_json::to_value(unexpected_failure(&(), request_id())).unwrap();
    validate(&value);
}

#[test]
fn err_2_1_optional_fields_are_set_only_when_given() {
    let document = AccipiterError::new(ErrorCode::ApiUnknownParameter, request_id())
        .with_location("/query/limit".to_owned())
        .document()
        .unwrap();
    let value = serde_json::to_value(&document).unwrap();
    validate(&value);
    assert_eq!(value["location"], "/query/limit");
    assert!(value.get("retry_after_seconds").is_none());
}

#[test]
fn err_2_1_a_class_that_requires_retry_after_is_not_built_without_it() {
    for code in ErrorCode::ALL {
        let requires = matches!(
            code.class(),
            ErrorClass::RateLimited | ErrorClass::Unavailable
        );
        assert_eq!(code.requires_retry_after(), requires, "{}", code.text());
        let result = AccipiterError::new(*code, request_id()).document();
        if code.class() == ErrorClass::RateLimited {
            assert_eq!(result, Err(RetryAfterRequired::new(*code)));
        } else {
            assert!(result.is_ok(), "{}", code.text());
        }
    }
}

#[test]
fn err_3_5_a_status_in_the_table_gives_the_class_of_that_status() {
    assert_eq!(
        ErrorCode::IdnTokenInvalid.class(),
        ErrorClass::Unauthenticated
    );
    assert_eq!(
        ErrorCode::IdnTokenMissing.class(),
        ErrorClass::Unauthenticated
    );
    assert_eq!(
        ErrorCode::IdnScopeInsufficient.class(),
        ErrorClass::Forbidden
    );
    assert_eq!(
        ErrorCode::IdnTooManyFailures.class(),
        ErrorClass::RateLimited
    );
}

#[test]
fn err_1_10_an_exact_identity_code_reaches_the_client_only_as_token_invalid() {
    let table = message_table();
    for cause in IdentityCause::ALL {
        assert!(table.iter().all(|(text, _)| text != cause.text()));
        assert_eq!(cause.client_code(), ErrorCode::IdnTokenInvalid);
        let document = AccipiterError::new(cause.client_code(), request_id())
            .document()
            .unwrap();
        assert_eq!(document.code.as_str(), "ACC_IDN_TOKEN_INVALID");
    }
}

#[test]
fn ses_2_6_each_ticket_cause_is_an_event_of_the_registry_and_reaches_the_client_only_as_invalid() {
    let registry = registry();
    let table = message_table();
    let mut texts = BTreeSet::new();
    for cause in TicketCause::ALL {
        let (_, class) = registry
            .iter()
            .find(|(text, _)| text == cause.text())
            .unwrap_or_else(|| panic!("{} is not in the registry", cause.text()));
        assert!(
            class.starts_with("None: it is an event"),
            "{}",
            cause.text()
        );
        assert!(table.iter().all(|(text, _)| text != cause.text()));
        assert!(texts.insert(cause.text()), "{}", cause.text());
        assert_eq!(ErrorCode::from_text(cause.text()), None);
        assert_eq!(cause.client_code(), ErrorCode::SesTicketInvalid);
        let document = AccipiterError::new(cause.client_code(), request_id())
            .document()
            .unwrap();
        assert_eq!(document.code.as_str(), "ACC_SES_TICKET_INVALID");
    }
    assert_eq!(texts.len(), 10);
    assert!(!texts.contains("ACC_SES_TICKET_MISSING"));
}

#[test]
fn ses_7_1_ses_7_3_the_client_codes_of_sessions_have_their_class() {
    assert_eq!(
        ErrorCode::SesTicketInvalid.class(),
        ErrorClass::InvalidRequest
    );
    assert_eq!(ErrorCode::SesExpired.class(), ErrorClass::Gone);
    assert_eq!(ErrorCode::SesUnavailable.class(), ErrorClass::Unavailable);
}

/// The code, class and message of every row of the ERR-1.3 table.
fn execution_table() -> Vec<(String, String, String)> {
    let text = specification("behavior/errors.md");
    let (_, from) = text.split_once("**ERR-1.3.**").unwrap();
    let (section, _) = from.split_once("**ERR-1.4.**").unwrap();
    section
        .lines()
        .filter_map(|line| {
            let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
            let code = cells
                .first()?
                .trim()
                .strip_prefix("`REXE-")?
                .strip_suffix('`')?;
            let class = cells.get(1)?.trim().trim_matches('`').to_owned();
            Some((
                format!("REXE-{code}"),
                class,
                cells.get(2)?.trim().to_owned(),
            ))
        })
        .collect()
}

#[test]
fn err_1_3_each_rexe_code_has_the_message_and_class_of_the_table_and_source_menura() {
    let table = execution_table();
    assert_eq!(table.len(), ExecutionCode::ALL.len());
    for (text, class, message) in &table {
        let code = ExecutionCode::ALL
            .iter()
            .find(|code| code.text() == text)
            .unwrap_or_else(|| panic!("{text} has no variant"));
        assert_eq!(code.message(), message, "{text}");
        assert_eq!(class_text(code.class()), *class, "{text}");
        let document = AccipiterError::from_executor(*code, request_id())
            .document()
            .unwrap();
        let value = serde_json::to_value(&document).unwrap();
        validate(&value);
        assert_eq!(value["code"], text.as_str());
        assert_eq!(value["class"], class.as_str());
        assert_eq!(value["source"], "menura");
        assert_eq!(value["message"], message.as_str());
    }
}

#[test]
fn err_2_2_location_is_delivered_as_the_json_pointer_given() {
    let document = AccipiterError::new(ErrorCode::RecRequestMalformed, request_id())
        .with_location("/a~0~1x".to_owned())
        .document()
        .unwrap();
    assert_eq!(document.location.as_deref(), Some("/a~0~1x"));
}

#[test]
fn err_2_4_rate_limited_documents_always_carry_retry_after() {
    for code in ErrorCode::ALL {
        if code.class() != ErrorClass::RateLimited {
            continue;
        }
        let without = AccipiterError::new(*code, request_id()).document();
        assert_eq!(without, Err(RetryAfterRequired::new(*code)));
        let with = AccipiterError::new(*code, request_id())
            .with_retry_after_seconds(7)
            .document()
            .unwrap();
        assert_eq!(with.retry_after_seconds, Some(7));
    }
}

#[test]
fn err_2_4_unavailable_documents_carry_retry_after_of_30_by_default() {
    let unavailable = ExecutionCode::ALL
        .iter()
        .filter(|code| code.class() == ErrorClass::Unavailable);
    let mut checked = 0;
    for code in unavailable {
        let document = AccipiterError::from_executor(*code, request_id())
            .document()
            .unwrap();
        assert_eq!(document.retry_after_seconds, Some(30), "{}", code.text());
        let document = AccipiterError::from_executor(*code, request_id())
            .with_retry_after_seconds(12)
            .document()
            .unwrap();
        assert_eq!(document.retry_after_seconds, Some(12), "{}", code.text());
        checked += 1;
    }
    assert!(checked > 0);
    for code in ErrorCode::ALL {
        if code.class() == ErrorClass::Unavailable {
            let document = AccipiterError::new(*code, request_id()).document().unwrap();
            assert_eq!(document.retry_after_seconds, Some(30), "{}", code.text());
        }
    }
}

#[test]
fn err_2_4_other_classes_carry_no_retry_after_by_default() {
    for code in ExecutionCode::ALL {
        if code.class() != ErrorClass::Unavailable {
            let document = AccipiterError::from_executor(*code, request_id())
                .document()
                .unwrap();
            assert_eq!(document.retry_after_seconds, None, "{}", code.text());
        }
    }
}

#[test]
fn rcp_6_2a_a_malformed_receipt_request_is_an_invalid_request() {
    let code = ErrorCode::from_text("ACC_RCP_MALFORMED").unwrap();
    assert_eq!(code, ErrorCode::RcpMalformed);
    assert_eq!(code.class(), ErrorClass::InvalidRequest);
    assert_eq!(
        code.message(),
        "The receipt or the request about receipts is malformed."
    );
    assert!(!code.requires_retry_after());
}

#[test]
fn rcp_5_2_a_regeneration_that_does_not_match_is_internal() {
    let code = ErrorCode::from_text("ACC_RCP_REGENERATION_MISMATCH").unwrap();
    assert_eq!(code, ErrorCode::RcpRegenerationMismatch);
    assert_eq!(code.class(), ErrorClass::Internal);
    assert_eq!(
        code.message(),
        "The receipt detail could not be regenerated faithfully."
    );
}

#[test]
fn rcp_5_2a_regeneration_that_cannot_read_its_inputs_is_unavailable() {
    let code = ErrorCode::from_text("ACC_RCP_REGENERATION_UNAVAILABLE").unwrap();
    assert_eq!(code, ErrorCode::RcpRegenerationUnavailable);
    assert_eq!(code.class(), ErrorClass::Unavailable);
    assert_eq!(
        code.message(),
        "The receipt detail cannot be regenerated now. Try again later."
    );
    assert!(code.requires_retry_after());
}
