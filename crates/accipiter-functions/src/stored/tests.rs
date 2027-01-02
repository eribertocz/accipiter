//! Tests of the bodies of the exports, the pages and the batches.

use serde_json::json;

use super::*;

const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";

fn ticket() -> SessionTicket {
    serde_json::from_value(json!(TICKET)).unwrap()
}

/// A request in the `query` form, with the members of `extra`.
fn query(extra: &Value) -> Value {
    let mut request = json!({
        "contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {"metrics": ["sales.n"]},
    });
    for (name, value) in extra.as_object().unwrap() {
        request[name] = value.clone();
    }
    request
}

/// `read` of the bytes of `body`.
fn reading<T>(
    body: &Value,
    read: impl FnOnce(RequestBody<'_>) -> Result<T, BodyRejection>,
) -> Result<T, String> {
    let bytes = serde_json::to_vec(body).unwrap();
    read(RequestBody::Read(&bytes)).map_err(|rejection| match rejection {
        BodyRejection::Form(Rejection::Malformed { location }) => location,
        BodyRejection::Form(other) => format!("{other:?}"),
        BodyRejection::Code(code) => code.text().to_owned(),
    })
}

fn export(body: &Value) -> Result<ExportFormat, String> {
    let offers = |format| format == ExportFormat::Parquet;
    let read = reading(body, |body| read_export(Ok(None), body, offers));
    read.map(|(_, format)| format)
}

fn pages(body: &Value) -> Result<u64, String> {
    let read = reading(body, |body| read_pages(Ok(None), body, 10_000));
    read.map(|(_, rows)| rows.get())
}

fn batch(outside: Option<SessionTicket>, body: &Value) -> Result<Vec<Request>, String> {
    reading(body, |body| read_batch(Ok(outside), body, 50))
}

// Covers: behavior/jobs/export.md#7
#[test]
fn job_5_1_an_export_has_a_request_and_a_format_that_is_offered() {
    let request = query(&json!({}));
    let of = |format: Value| json!({"request": request, "format": format});
    assert_eq!(export(&of(json!("parquet"))), Ok(ExportFormat::Parquet));
    for format in ["csv", "arrow", "PARQUET", ""] {
        let refused = export(&of(json!(format))).unwrap_err();
        assert_eq!(refused, "ACC_JOB_EXPORT_FORMAT", "{format}");
    }
    assert_eq!(export(&of(json!(1))).unwrap_err(), "/format");
    assert_eq!(export(&json!({"request": request})).unwrap_err(), "/format");
}

#[test]
fn job_5_1_the_location_of_an_error_is_counted_from_the_body() {
    for (body, location) in [
        (json!([]), ""),
        (json!({"format": "parquet"}), "/request"),
        (json!({"request": 1, "format": "parquet"}), "/request"),
        (
            json!({"request": query(&json!({})), "format": "parquet", "a/b": 1}),
            "/a~1b",
        ),
        (
            json!({"request": query(&json!({"other": 1})), "format": "csv"}),
            "/request/other",
        ),
        (
            json!({"request": query(&json!({"result_format": "json"})), "format": "parquet"}),
            "/request/result_format",
        ),
    ] {
        assert_eq!(export(&body).unwrap_err(), location, "{body}");
    }
}

#[test]
fn job_6_2a_the_rows_of_a_page_go_from_one_to_the_maximum() {
    let request = query(&json!({}));
    assert_eq!(pages(&json!({"request": request})), Ok(10_000));
    for rows in [1, 10_000] {
        let body = json!({"request": request, "page_rows": rows});
        assert_eq!(pages(&body), Ok(rows));
    }
    for rows in [
        json!(0),
        json!(10_001),
        json!(-1),
        json!(1.5),
        json!("5"),
        Value::Null,
    ] {
        let body = json!({"request": request, "page_rows": rows});
        assert_eq!(pages(&body).unwrap_err(), "/page_rows", "{body}");
    }
    let body = json!({"request": request, "format": "arrow"});
    assert_eq!(pages(&body).unwrap_err(), "/format");
}

#[test]
fn api_5_1_each_request_of_a_batch_has_its_ticket() {
    let requests = vec![query(&json!({})); 50];
    for (outside, body) in [
        (Some(ticket()), json!({"requests": requests})),
        (None, json!({"requests": requests, "session": TICKET})),
    ] {
        let read = batch(outside, &body).unwrap();
        assert_eq!(read.len(), 50);
        assert!(read.iter().all(|one| one.session == Some(ticket())));
    }
    let twice = json!({"requests": requests, "session": TICKET});
    assert!(batch(Some(ticket()), &twice).is_err());
}

// Covers: doors/api/batch.md#2
#[test]
fn api_5_1_a_batch_has_a_ticket_and_from_1_to_50_requests() {
    let of = |count: usize| json!({"requests": vec![query(&json!({})); count]});
    let refused = batch(None, &of(2)).unwrap_err();
    assert_eq!(refused, "ACC_API_BATCH_SESSION_REQUIRED");
    let refused = batch(Some(ticket()), &of(51)).unwrap_err();
    assert_eq!(refused, "ACC_API_BATCH_TOO_LARGE");
    for body in [of(0), json!({}), json!({"requests": {}})] {
        assert_eq!(batch(Some(ticket()), &body).unwrap_err(), "/requests");
    }
}

#[test]
fn api_5_1_what_is_of_the_whole_batch_is_in_none_of_its_requests() {
    for (member, value) in [
        ("session", json!(TICKET)),
        ("idempotency_key", json!("k-1")),
        ("allow_background", json!(true)),
        ("other", json!(1)),
    ] {
        let body = json!({"requests": [query(&json!({})), query(&json!({member: value}))]});
        let refused = batch(Some(ticket()), &body).unwrap_err();
        assert_eq!(refused, format!("/requests/1/{member}"));
    }
}
