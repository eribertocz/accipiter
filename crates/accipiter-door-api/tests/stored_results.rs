//! The routes of the exports, the pages and the batches, over HTTP (JOB-5, JOB-6, API-5).

#![cfg(test)]

mod common;

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::Scope;
use accipiter_core::interfaces::AuditEvent;
use accipiter_door_api::DEFAULT_HELD_BYTES;
use arrow::array::AsArray;
use arrow::datatypes::Int64Type;
use arrow::ipc::reader::{FileReader, StreamReader};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const EXPORTING: &[Scope] = &[Scope::Query, Scope::Export];
const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";
const STREAM: &str = "application/vnd.apache.arrow.stream";

/// A query, with the members of `extra`.
fn query(extra: &Value) -> Value {
    let mut query = json!({
        "contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {"metrics": ["sales.n"]},
    });
    for (name, value) in extra.as_object().unwrap() {
        query[name] = value.clone();
    }
    query
}

/// A door that offers jobs.
fn with_jobs() -> (Harness, Arc<MemoryJobs>) {
    let (door, jobs, _) = Harness::start_with_jobs(&JOBS, DEFAULT_HELD_BYTES);
    (door, jobs)
}

/// The answer of `door` to `method path` with `token`, `extra` headers and `body`.
fn ask(
    door: &Harness,
    (method, path): (&str, &str),
    token: &str,
    extra: &[(&str, &str)],
    body: &Value,
) -> Reply {
    let token = bearer(token);
    let mut headers = vec![
        ("authorization", token.as_str()),
        ("content-type", "application/json"),
    ];
    headers.extend_from_slice(extra);
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    door.send(request(method, path, &headers, &body))
}

fn post(door: &Harness, path: &str, body: &Value) -> Reply {
    ask(door, ("POST", path), &token_with(EXPORTING), &[], body)
}

fn get(door: &Harness, path: &str) -> Reply {
    ask(
        door,
        ("GET", path),
        &token_with(EXPORTING),
        &[],
        &Value::Null,
    )
}

fn document(reply: &Reply) -> Value {
    assert_eq!(reply.header("content-type"), Some("application/json"));
    serde_json::from_slice(&reply.body).unwrap()
}

/// The identifier of the export to `format` that ended.
fn export(door: &Harness, format: &str) -> String {
    let body = json!({"request": query(&json!({})), "format": format});
    let created = post(door, "/v1/exports", &body);
    assert_eq!(created.status, StatusCode::ACCEPTED);
    let job = document(&created);
    let job_id = job["job_id"].as_str().unwrap().to_owned();
    assert_eq!(job["kind"], "export");
    let location = format!("/v1/jobs/{job_id}");
    assert_eq!(created.header("location"), Some(location.as_str()));
    for _ in 0..2_000 {
        if document(&get(door, &format!("/v1/exports/{job_id}")))["state"] == "succeeded" {
            return job_id;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the export did not end");
}

/// The numbers of the Arrow stream `bytes`.
fn stream(bytes: &[u8]) -> Vec<i64> {
    let batches = StreamReader::try_new(Cursor::new(bytes), None).unwrap();
    let numbers = batches.flat_map(|batch| {
        let batch = batch.unwrap();
        batch
            .column(0)
            .as_primitive::<Int64Type>()
            .values()
            .to_vec()
    });
    numbers.collect()
}

#[test]
fn job_5_2_a_file_is_downloaded_with_its_media_type() {
    let (door, _) = with_jobs();
    for (format, media_type) in [
        ("parquet", "application/vnd.apache.parquet"),
        ("arrow", "application/vnd.apache.arrow.file"),
    ] {
        let path = format!("/v1/exports/{}/file", export(&door, format));
        let file = get(&door, &path);
        assert_eq!(file.status, StatusCode::OK);
        assert_eq!(file.header("content-type"), Some(media_type));
        if format == "arrow" {
            let reader = FileReader::try_new(Cursor::new(&file.body), None).unwrap();
            assert!(reader.custom_metadata().contains_key("accipiter.receipt"));
            assert_eq!(
                reader.map(|batch| batch.unwrap().num_rows()).sum::<usize>(),
                3
            );
        } else {
            assert!(file.body.starts_with(b"PAR1") && file.body.ends_with(b"PAR1"));
        }
        let accept = [("accept", "application/json")];
        let token = token_with(EXPORTING);
        let refused = ask(&door, ("GET", &path), &token, &accept, &Value::Null);
        assert_eq!(refused.code(), "ACC_API_NOT_ACCEPTABLE");
    }
}

// Covers: behavior/jobs/export.md#2
#[test]
fn job_5_4_nobody_downloads_a_file_without_a_token() {
    let (door, _) = with_jobs();
    let path = format!("/v1/exports/{}/file", export(&door, "parquet"));
    let refused = door.get(&path, &[]);
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert!(refused.header("www-authenticate").is_some());
}

// Covers: behavior/jobs/export.md#4
#[test]
fn job_5_1_an_export_needs_its_scope_to_be_created_and_downloaded() {
    let (door, _) = with_jobs();
    let job_id = export(&door, "parquet");
    let without = token_with(&[Scope::Query, Scope::Background]);
    let body = json!({"request": query(&json!({})), "format": "parquet"});
    let file = format!("/v1/exports/{job_id}/file");
    for (place, body) in [
        (("POST", "/v1/exports"), &body),
        (("GET", file.as_str()), &Value::Null),
    ] {
        let refused = ask(&door, place, &without, &[], body);
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{place:?}");
        assert_eq!(refused.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    }
}

#[test]
fn job_5_4_the_record_of_a_download_has_its_purpose() {
    let (door, _) = with_jobs();
    let job_id = export(&door, "arrow");
    assert_eq!(
        get(&door, &format!("/v1/exports/{job_id}/file")).status,
        StatusCode::OK
    );
    let purposes = door.data.audit.events().into_iter().filter_map(|event| {
        let AuditEvent::RequestStart(start) = event else {
            return None;
        };
        Some(serde_json::to_value(start.context.purpose).unwrap())
    });
    assert_eq!(purposes.collect::<Vec<_>>(), ["query", "export_download"]);
}

// Covers: behavior/jobs/export.md#7
#[test]
fn job_5_1_a_format_that_is_not_offered_is_refused() {
    let (door, jobs) = with_jobs();
    let body = json!({"request": query(&json!({})), "format": "csv"});
    let refused = post(&door, "/v1/exports", &body);
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(refused.code(), "ACC_JOB_EXPORT_FORMAT");
    assert!(jobs.jobs.lock().unwrap().is_empty());
}

#[test]
fn job_6_2a_a_set_of_pages_answers_with_its_first_page_and_serves_the_others() {
    let (door, _) = with_jobs();
    door.data
        .set(Behavior::Rows(vec![vec![1, 2, 3], vec![4, 5]]));
    let of = |format: &str| {
        let request = query(&json!({"result_format": format}));
        post(
            &door,
            "/v1/pages",
            &json!({"request": request, "page_rows": 2}),
        )
    };
    let created = of("json");
    assert_eq!(created.status, StatusCode::OK);
    let set = document(&created);
    assert_eq!(
        json!([set["page_rows"], set["rows"], set["pages"]]),
        json!([2, 5, 3])
    );
    assert_eq!(set["first_page"]["rows"], json!([[1], [2]]));
    assert!(set["first_page"]["receipt"].is_string());
    let job_id = set["job"]["job_id"].as_str().unwrap();
    assert_eq!(set["job"]["kind"], "pages");
    let page = get(&door, &format!("/v1/pages/{job_id}/3"));
    assert_eq!(document(&page)["rows"], json!([[5]]));
    assert_eq!(page.header("accipiter-total-rows"), Some("5"));
    assert_eq!(page.header("accipiter-total-pages"), Some("3"));
    let set = document(&of("arrow"));
    assert_eq!(set["first_page"], Value::Null);
    let job_id = set["job"]["job_id"].as_str().unwrap();
    let page = get(&door, &format!("/v1/pages/{job_id}/2"));
    assert_eq!(page.header("content-type"), Some(STREAM));
    assert_eq!(page.header("accipiter-total-rows"), Some("5"));
    assert_eq!(stream(&page.body), [3, 4]);
}

// Covers: behavior/jobs/pages.md#3
#[test]
fn job_6_4_a_page_out_of_range_is_refused() {
    let (door, _) = with_jobs();
    let set = document(&post(
        &door,
        "/v1/pages",
        &json!({"request": query(&json!({}))}),
    ));
    assert_eq!(set["page_rows"], JOBS.pages.max_page_rows);
    let job_id = set["job"]["job_id"].as_str().unwrap();
    for number in ["0", "2", "-1", "one", "99999999999999999999999"] {
        let refused = get(&door, &format!("/v1/pages/{job_id}/{number}"));
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{number}");
        assert_eq!(refused.code(), "ACC_JOB_PAGE_OUT_OF_RANGE", "{number}");
    }
}

/// The identifiers of the requests that `reply` accepted.
fn requests_of(reply: &Reply) -> Vec<String> {
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    serde_json::from_value(document(reply)["request_ids"].clone()).unwrap()
}

#[test]
fn api_5_1_a_batch_answers_at_once_and_each_result_is_collected() {
    let (door, _) = with_jobs();
    let (json_one, arrow_one) = (query(&json!({"result_format": "json"})), query(&json!({})));
    let body = json!({"session": TICKET, "requests": [json_one, arrow_one]});
    let created = requests_of(&post(&door, "/v1/batch", &body));
    assert_eq!(created.len(), 2);
    let result = get(&door, &format!("/v1/requests/{}/result", created[0]));
    let result = document(&result);
    assert_eq!(result["rows"], json!([[1], [2], [3]]));
    assert!(result["receipt"].is_string());
    let result = get(&door, &format!("/v1/requests/{}/result", created[1]));
    assert_eq!(result.header("content-type"), Some(STREAM));
    assert_eq!(stream(&result.body), [1, 2, 3]);
    let header = [("accipiter-session", TICKET)];
    let body = json!({"requests": [query(&json!({}))]});
    let (place, token) = (("POST", "/v1/batch"), token_with(EXPORTING));
    let created = ask(&door, place, &token, &header, &body);
    assert_eq!(requests_of(&created).len(), 1);
}

// Covers: doors/api/batch.md#2
#[test]
fn api_5_1_a_batch_without_a_ticket_is_refused() {
    let (door, _) = with_jobs();
    let body = json!({"requests": [query(&json!({}))]});
    let refused = post(&door, "/v1/batch", &body);
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(refused.code(), "ACC_API_BATCH_SESSION_REQUIRED");
}

// Covers: doors/api/batch.md#3
#[test]
fn api_5_4_nobody_else_receives_a_file_a_page_or_a_result() {
    let (door, _) = with_jobs();
    let file = export(&door, "parquet");
    let set = document(&post(
        &door,
        "/v1/pages",
        &json!({"request": query(&json!({}))}),
    ));
    let set = set["job"]["job_id"].as_str().unwrap();
    let body = json!({"session": TICKET, "requests": [query(&json!({}))]});
    let one = requests_of(&post(&door, "/v1/batch", &body)).remove(0);
    let own = get(&door, &format!("/v1/requests/{one}/result"));
    assert_eq!(own.status, StatusCode::OK);
    for (path, code) in [
        (format!("/v1/exports/{file}"), "ACC_IDN_SCOPE_INSUFFICIENT"),
        (
            format!("/v1/exports/{file}/file"),
            "ACC_IDN_SCOPE_INSUFFICIENT",
        ),
        (format!("/v1/pages/{set}/1"), "ACC_JOB_NOT_FOUND"),
        (
            format!("/v1/requests/{one}/result"),
            "ACC_REC_REQUEST_NOT_FOUND",
        ),
    ] {
        let refused = ask(&door, ("GET", &path), OTHER_QUERY_TOKEN, &[], &Value::Null);
        assert_eq!(refused.code(), code, "{path}");
    }
}

#[test]
fn job_2_8_the_header_of_the_key_counts_for_an_export_and_a_set() {
    let (door, jobs) = with_jobs();
    let (key, token) = ([("idempotency-key", "k-1")], token_with(EXPORTING));
    let pages = json!({"request": query(&json!({})), "page_rows": 2});
    let of = |path: &str, body: &Value| ask(&door, ("POST", path), &token, &key, body);
    let first = document(&of("/v1/pages", &pages));
    let again = document(&of("/v1/pages", &pages));
    assert_eq!(first["job"]["job_id"], again["job"]["job_id"]);
    let export = json!({"request": query(&json!({})), "format": "arrow"});
    let conflict = of("/v1/exports", &export);
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(conflict.code(), "ACC_REC_IDEMPOTENCY_CONFLICT");
    assert_eq!(jobs.jobs.lock().unwrap().len(), 1);
    let twice = json!({"request": query(&json!({"idempotency_key": "k-2"})), "format": "arrow"});
    let refused = of("/v1/exports", &twice);
    assert_eq!(refused.code(), "ACC_API_IDEMPOTENCY_MISMATCH");
}
