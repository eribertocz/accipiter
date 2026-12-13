//! REC-2.1 to REC-2.3 and REC-2.5: stage 1, the check of the request document.

#![cfg(test)]

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorClass;
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_contracts::stage_one::{LaterField, Rejection, RequestSizeLimit, check_request};
use accipiter_contracts::{RequestId, read_str};
use serde_json::{Value, json};

const MEBIBYTE: usize = 1024 * 1024;

/// A request that passes every check, with `sql`.
fn valid() -> Value {
    json!({
        "contract": "accipiter.request",
        "contract_version": "1.0.0",
        "sql": "SELECT region, revenue FROM sales",
    })
}

/// [`valid`] with `changes` applied; a `null` change removes the member.
fn with(changes: &Value) -> Value {
    let mut request = valid();
    let members = request.as_object_mut().unwrap();
    for (name, value) in changes.as_object().unwrap() {
        if value.is_null() {
            members.remove(name);
        } else {
            members.insert(name.clone(), value.clone());
        }
    }
    request
}

fn check(request: &Value) -> Result<Request, Rejection> {
    check_request(
        serde_json::to_string(request).unwrap().as_bytes(),
        RequestSizeLimit::DEFAULT,
    )
}

fn malformed(location: &str) -> Result<Request, Rejection> {
    Err(Rejection::Malformed {
        location: location.to_owned(),
    })
}

#[test]
fn rec_2_1_a_valid_request_reads_as_the_request_document() {
    let request = with(&json!({
        "time_zone": "Europe/Madrid",
        "reference_time": "2026-03-01T10:00:00+01:00",
        "result_format": "json",
        "allow_background": false,
    }));
    let text = serde_json::to_string(&request).unwrap();
    let checked = check(&request).unwrap();
    assert_eq!(checked, read_str::<Request>(&text).unwrap());
    let query = check(&with(
        &json!({ "sql": null, "query": { "measures": ["revenue"] } }),
    ));
    assert!(matches!(query.unwrap().form, RequestForm::Query(_)));
}

#[test]
fn rec_2_5_the_default_limit_is_one_mebibyte() {
    assert_eq!(RequestSizeLimit::DEFAULT.bytes(), MEBIBYTE);
    assert_eq!(RequestSizeLimit::default(), RequestSizeLimit::DEFAULT);
}

#[test]
fn rec_2_5_a_request_over_the_limit_is_rejected_without_being_parsed() {
    let invalid_utf8 = vec![0xFF; MEBIBYTE + 1];
    assert_eq!(
        check_request(&invalid_utf8, RequestSizeLimit::DEFAULT),
        Err(Rejection::TooLarge)
    );
    assert_eq!(Rejection::TooLarge.location(), None);
    assert_eq!(Rejection::TooLarge.code(), ErrorCode::RecRequestTooLarge);
}

#[test]
fn rec_2_5_a_request_of_exactly_the_limit_is_checked() {
    let mut text = serde_json::to_string(&valid()).unwrap();
    let limit = RequestSizeLimit::new(text.len() + 10);
    text.push_str(&" ".repeat(10));
    assert!(check_request(text.as_bytes(), limit).is_ok());
    text.push(' ');
    assert_eq!(
        check_request(text.as_bytes(), limit),
        Err(Rejection::TooLarge)
    );
}

#[test]
fn rec_2_3_size_answers_before_the_json_object() {
    let text = b"[1, 2, 3, 4]";
    assert_eq!(
        check_request(text, RequestSizeLimit::new(4)),
        Err(Rejection::TooLarge)
    );
}

#[test]
fn rec_2_3_a_request_that_is_not_a_json_object_in_utf8_answers_malformed_on_the_root() {
    for text in [
        &b"[]"[..],
        b"\"text\"",
        b"{\"contract\":",
        b"\xFF{}",
        b"null",
        b"",
    ] {
        assert_eq!(
            check_request(text, RequestSizeLimit::DEFAULT),
            malformed(""),
            "{}",
            String::from_utf8_lossy(text)
        );
    }
}

#[test]
fn rec_2_3_the_contract_answers_before_the_contract_version_and_unknown_fields() {
    let both =
        with(&json!({ "contract": "accipiter.result", "contract_version": "2.0.0", "zeta": 1 }));
    assert_eq!(check(&both), malformed("/contract"));
    for contract in [json!(null), json!(1), json!("Accipiter.request")] {
        assert_eq!(
            check(&with(&json!({ "contract": contract, "zeta": 1 }))),
            malformed("/contract")
        );
    }
}

#[test]
fn rec_2_3_only_contract_version_1_0_0_is_accepted_before_unknown_fields() {
    for version in [
        json!(null),
        json!(1),
        json!("1.0"),
        json!("1.0.1"),
        json!("1.1.0"),
        json!("2.0.0"),
    ] {
        assert_eq!(
            check(&with(&json!({ "contract_version": version, "zeta": 1 }))),
            malformed("/contract_version"),
            "{version}"
        );
    }
}

#[test]
fn rec_2_3_an_unknown_field_answers_before_the_type_of_known_fields() {
    let request = with(&json!({ "zeta": 1, "sql": 7, "roles": ["admin"] }));
    assert_eq!(check(&request), malformed("/roles"));
}

#[test]
fn rec_2_3_unknown_fields_answer_on_the_first_in_lexicographic_order() {
    let request = with(&json!({ "b": 1, "a~/x": 2, "c": 3, "Z": 4 }));
    assert_eq!(check(&request), malformed("/Z"));
    let request = with(&json!({ "b": 1, "a~/x": 2 }));
    assert_eq!(check(&request), malformed("/a~0~1x"));
    let request = with(&json!({ "b": 1, "": 2 }));
    assert_eq!(check(&request), malformed("/"));
}

#[test]
fn rec_2_3_the_type_of_a_known_field_answers_before_query_or_sql() {
    let request = with(&json!({ "query": [], "session": 1 }));
    assert_eq!(check(&request), malformed("/query"));
}

#[test]
fn rec_2_3_known_fields_are_checked_in_the_order_of_the_contract() {
    let cases = [
        (json!({ "query": "text", "sql": "" }), "/query"),
        (json!({ "sql": "", "time_zone": "" }), "/sql"),
        (
            json!({ "time_zone": 1, "reference_time": "yesterday" }),
            "/time_zone",
        ),
        (
            json!({ "reference_time": "2026-03-01T10:00:00", "session": "" }),
            "/reference_time",
        ),
        (json!({ "session": "", "result_format": "csv" }), "/session"),
        (
            json!({ "result_format": "csv", "idempotency_key": "" }),
            "/result_format",
        ),
        (
            json!({ "idempotency_key": "é", "allow_background": "yes" }),
            "/idempotency_key",
        ),
        (json!({ "allow_background": "yes" }), "/allow_background"),
        (
            json!({ "sql": null, "query": null, "allow_background": 0 }),
            "/allow_background",
        ),
    ];
    for (changes, location) in cases {
        assert_eq!(check(&with(&changes)), malformed(location), "{changes}");
    }
}

#[test]
fn rec_2_3_a_null_known_field_answers_malformed_on_that_field() {
    let mut request = valid();
    request["time_zone"] = Value::Null;
    assert_eq!(check(&request), malformed("/time_zone"));
}

#[test]
fn rec_2_2_both_query_and_sql_or_neither_answer_query_or_sql_on_the_root() {
    let both = with(&json!({ "query": {} }));
    let neither = with(&json!({ "sql": null }));
    for request in [both, neither] {
        let rejection = check(&request).unwrap_err();
        assert_eq!(rejection, Rejection::QueryOrSql);
        assert_eq!(rejection.code(), ErrorCode::RecQueryOrSql);
        assert_eq!(rejection.location(), Some(String::new()));
    }
}

#[test]
fn rec_2_3_query_or_sql_answers_before_fields_of_later_versions() {
    let request = with(&json!({ "query": {}, "session": "ticket" }));
    assert_eq!(check(&request), Err(Rejection::QueryOrSql));
}

#[test]
fn rec_2_3_fields_of_later_versions_answer_not_yet_available_in_their_order() {
    let cases = [
        (
            json!({ "session": "ticket", "idempotency_key": "key-1", "allow_background": true }),
            LaterField::IdempotencyKey,
            "/idempotency_key",
            "0.11.0",
        ),
        (
            json!({ "idempotency_key": "key-1", "allow_background": true }),
            LaterField::IdempotencyKey,
            "/idempotency_key",
            "0.11.0",
        ),
        (
            json!({ "allow_background": true }),
            LaterField::AllowBackground,
            "/allow_background",
            "0.11.0",
        ),
    ];
    for (changes, field, location, version) in cases {
        let rejection = check(&with(&changes)).unwrap_err();
        assert_eq!(rejection, Rejection::NotYetAvailable(field));
        assert_eq!(rejection.code(), ErrorCode::NotYetAvailable);
        assert_eq!(rejection.location(), Some(location.to_owned()));
        assert_eq!(field.available_in(), version);
        let additional = rejection.additional();
        assert_eq!(additional["operation"], "query");
        assert_eq!(additional["available_in"], version);
    }
}

#[test]
fn rec_5_1_a_request_with_a_session_ticket_is_read_with_its_ticket() {
    let request = check(&with(&json!({ "session": "ticket" }))).unwrap();
    assert_eq!(
        request.session.map(|ticket| ticket.as_str().to_owned()),
        Some("ticket".to_owned())
    );
}

#[test]
fn rec_2_3_allow_background_false_is_accepted() {
    let request = check(&with(&json!({ "allow_background": false }))).unwrap();
    assert_eq!(request.allow_background, Some(false));
}

#[test]
fn rec_2_3_every_rejection_builds_its_error_document() {
    let request_id = RequestId::parse("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b").unwrap();
    let cases = [
        (
            Rejection::TooLarge,
            "ACC_REC_REQUEST_TOO_LARGE",
            ErrorClass::TooLarge,
            None,
        ),
        (
            Rejection::Malformed {
                location: "/zeta".to_owned(),
            },
            "ACC_REC_REQUEST_MALFORMED",
            ErrorClass::InvalidRequest,
            Some("/zeta"),
        ),
        (
            Rejection::QueryOrSql,
            "ACC_REC_QUERY_OR_SQL",
            ErrorClass::InvalidRequest,
            Some(""),
        ),
        (
            Rejection::NotYetAvailable(LaterField::IdempotencyKey),
            "ACC_NOT_YET_AVAILABLE",
            ErrorClass::NotImplemented,
            Some("/idempotency_key"),
        ),
    ];
    for (rejection, code, class, location) in cases {
        let document = rejection.error(request_id).document().unwrap();
        assert_eq!(document.code.as_str(), code);
        assert_eq!(document.class, class);
        assert_eq!(document.location.as_deref(), location);
        assert_eq!(document.message.as_str(), rejection.code().message());
        assert_eq!(
            rejection.additional().is_empty(),
            location != Some("/idempotency_key")
        );
    }
}
