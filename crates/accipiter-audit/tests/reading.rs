//! Search, "my queries" and usage statistics over in-memory places (AUD-8.1a, AUD-8.2a,
//! AUD-8.5a; test cases 3a to 3d, 5 and 10 of `reading-and-expiry.md`).

#![cfg(test)]

mod common;

use accipiter_audit::AuditReading;
use accipiter_contracts::documents::audit_record::AuditKind;
use accipiter_ports::{
    AuditReadError, AuditReader, MineRequest, PageLimit, PageRequest, RecordedUser, SearchFilter,
    SearchRequest, UsageDays, UtcDay,
};
use common::raw::{RawChain, request_end, request_start};
use common::reading::{range, reader, test_day};
use common::seals::Places;
use common::{Shared, block_on};
use serde_json::{Map, Value, json};

const CHAIN_A: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01";
const CHAIN_B: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a02";

fn search_request(kind: AuditKind, limit: u64, cursor: Option<String>) -> SearchRequest {
    SearchRequest {
        filter: SearchFilter {
            kind: Some(kind),
            ..SearchFilter::default()
        },
        page: PageRequest {
            range: test_day(),
            limit: PageLimit::new(limit).unwrap(),
            cursor,
        },
    }
}

/// Two chains of the test day: five `request` records interleaved by instant with others.
fn five_requests(places: &Places) {
    let mut first = RawChain::new(CHAIN_A);
    first
        .push(
            "2026-11-28T10:00:00.000000Z",
            request_start(1, "ana", "api", &["sales"], &[]),
        )
        .push(
            "2026-11-28T10:00:01.000000Z",
            json!({ "kind": "system", "asked": { "action": "startup" } }),
        )
        .push(
            "2026-11-28T10:00:02.000000Z",
            request_end(1, "ana", "api", "ok"),
        )
        .push(
            "2026-11-28T10:00:03.000000Z",
            request_start(2, "ana", "api", &["sales"], &[]),
        );
    first.records[0].insert("sealed".to_owned(), json!({ "period": "2026-11-28" }));
    first.write_groups(&places.durable, &[2]);
    let mut second = RawChain::new(CHAIN_B);
    second
        .push(
            "2026-11-27T23:59:59.000000Z",
            request_start(9, "ana", "api", &["sales"], &[]),
        )
        .push(
            "2026-11-28T10:00:02.000000Z",
            request_end(3, "bo", "mcp", "error"),
        );
    second.write_singles(&places.durable, 0..2);
}

fn positions(records: &[Map<String, Value>]) -> Vec<(String, u64)> {
    records
        .iter()
        .map(|record| {
            (
                record["chain_id"]
                    .as_str()
                    .unwrap()
                    .get(34..)
                    .unwrap()
                    .to_owned(),
                record["seq"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn aud_8_1a_test_case_3a_pages_in_order_of_time_chain_and_seq_without_the_sealed_part() {
    let places = Places::new();
    five_requests(&places);
    let (reading, _) = reader(&places);
    block_on(async {
        let first = reading
            .search(&search_request(AuditKind::Request, 2, None))
            .await
            .unwrap();
        assert_eq!(
            positions(&first.records),
            [("01".to_owned(), 1), ("01".to_owned(), 3)]
        );
        assert!(
            first
                .records
                .iter()
                .all(|record| !record.contains_key("sealed"))
        );
        let second = reading
            .search(&search_request(
                AuditKind::Request,
                2,
                first.next_cursor.clone(),
            ))
            .await
            .unwrap();
        assert_eq!(
            positions(&second.records),
            [("02".to_owned(), 2), ("01".to_owned(), 4)]
        );
        assert_eq!(second.next_cursor, None);
    });
}

#[test]
fn aud_8_1a_test_case_3a_the_last_page_has_no_cursor() {
    let places = Places::new();
    five_requests(&places);
    let mut more = RawChain::new("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a03");
    more.push(
        "2026-11-28T11:00:00.000000Z",
        request_end(4, "ana", "sql", "ok"),
    );
    more.write_groups(&places.durable, &[]);
    let (reading, _) = reader(&places);
    block_on(async {
        let mut cursor = None;
        let mut sizes = Vec::new();
        loop {
            let page = reading
                .search(&search_request(AuditKind::Request, 2, cursor))
                .await
                .unwrap();
            sizes.push(page.records.len());
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(sizes, [2, 2, 1]);
    });
}

#[test]
fn aud_8_1a_test_case_3b_a_cursor_of_other_filters_is_refused() {
    let places = Places::new();
    five_requests(&places);
    let (reading, _) = reader(&places);
    block_on(async {
        let page = reading
            .search(&search_request(AuditKind::Request, 2, None))
            .await
            .unwrap();
        let other = search_request(AuditKind::System, 2, page.next_cursor);
        assert_eq!(
            reading.search(&other).await,
            Err(AuditReadError::SearchInvalid)
        );
    });
}

#[test]
fn aud_8_1a_every_filter_is_met() {
    let places = Places::new();
    five_requests(&places);
    let (reading, _) = reader(&places);
    let mut request = search_request(AuditKind::Request, 10, None);
    request.filter.user = Some(RecordedUser {
        issuer_id: "company".to_owned(),
        subject: "bo".to_owned(),
    });
    request.filter.code = Some("ACC_LIM_RATE".to_owned());
    block_on(async {
        let page = reading.search(&request).await.unwrap();
        assert_eq!(positions(&page.records), [("02".to_owned(), 2)]);
        let mut by_metric = search_request(AuditKind::Request, 10, None);
        by_metric.filter.metric = Some("sales".to_owned());
        let page = reading.search(&by_metric).await.unwrap();
        assert_eq!(
            positions(&page.records),
            [("01".to_owned(), 1), ("01".to_owned(), 4)]
        );
    });
}

fn mine(reading: &AuditReading<Shared, Shared>, subject: &str) -> Vec<Map<String, Value>> {
    let request = MineRequest {
        user: RecordedUser {
            issuer_id: "company".to_owned(),
            subject: subject.to_owned(),
        },
        page: PageRequest {
            range: range("2026-11-27T00:00:00Z", "2026-11-29T00:00:00Z"),
            limit: PageLimit::default(),
            cursor: None,
        },
    };
    block_on(reading.mine(&request)).unwrap().queries
}

/// Ana makes three queries, Bo two, each with a start and an end record (decision of #402).
fn five_queries(places: &Places) {
    let mut chain = RawChain::new(CHAIN_A);
    for (number, subject) in [(1, "ana"), (2, "bo"), (3, "ana"), (4, "bo"), (5, "ana")] {
        let at = format!("2026-11-28T10:00:{:02}.000000Z", number * 2);
        let end = format!("2026-11-28T10:00:{:02}.000000Z", number * 2 + 1);
        chain
            .push(
                &at,
                request_start(number, subject, "api", &["sales"], &["region"]),
            )
            .push(&end, request_end(number, subject, "api", "ok"));
    }
    chain.write_groups(&places.durable, &[3, 3]);
}

#[test]
fn aud_8_2a_test_cases_3c_and_5_only_ones_own_queries_with_their_fields() {
    let places = Places::new();
    five_queries(&places);
    let (reading, _) = reader(&places);
    let queries = mine(&reading, "ana");
    assert_eq!(queries.len(), 3);
    assert_eq!(
        Value::Object(queries[0].clone()),
        json!({
            "time": "2026-11-28T10:00:03.000000Z",
            "session_id": "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f9999",
            "metrics": ["sales"],
            "dimensions": ["region"],
            "status": "ok",
            "rows": 3,
            "cache": false,
            "receipt_id": "r-1",
        })
    );
    assert_eq!(mine(&reading, "bo").len(), 2);
    assert_eq!(mine(&reading, "carla").len(), 0);
}

#[test]
fn aud_8_2a_an_end_record_whose_start_record_is_gone_has_no_names() {
    let places = Places::new();
    let mut chain = RawChain::new(CHAIN_A);
    chain.push(
        "2026-11-28T10:00:00.000000Z",
        request_end(1, "ana", "api", "error"),
    );
    chain.write_groups(&places.durable, &[]);
    let (reading, _) = reader(&places);
    let queries = mine(&reading, "ana");
    assert!(!queries[0].contains_key("metrics"));
    assert_eq!(queries[0]["code"], "ACC_LIM_RATE");
}

/// Queries on 2026-11-27, 28 and 29, at the doors `api` and `mcp`, each with a start and an end
/// record (decision of #402).
fn three_days_of_queries(places: &Places) {
    let mut chain = RawChain::new(CHAIN_A);
    chain
        .push(
            "2026-11-27T09:00:00.000000Z",
            request_start(1, "ana", "api", &["sales"], &["region"]),
        )
        .push(
            "2026-11-27T09:00:01.000000Z",
            request_end(1, "ana", "api", "ok"),
        )
        .push(
            "2026-11-27T09:00:02.000000Z",
            request_start(2, "bo", "mcp", &["sales"], &[]),
        )
        .push(
            "2026-11-27T09:00:03.000000Z",
            request_end(2, "bo", "mcp", "error"),
        )
        .push(
            "2026-11-28T09:00:00.000000Z",
            request_start(3, "ana", "api", &["sales"], &[]),
        )
        .push(
            "2026-11-28T09:00:01.000000Z",
            request_end(3, "ana", "api", "error"),
        )
        .push(
            "2026-11-28T09:00:02.000000Z",
            request_start(4, "bo", "api", &["sales", "margin"], &[]),
        )
        .push(
            "2026-11-28T09:00:03.000000Z",
            request_end(4, "bo", "api", "ok"),
        )
        .push(
            "2026-11-29T09:00:02.000000Z",
            request_start(5, "bo", "api", &["sales"], &[]),
        )
        .push(
            "2026-11-29T09:00:03.000000Z",
            request_end(5, "bo", "api", "ok"),
        );
    chain.write_groups(&places.durable, &[4]);
}

#[test]
fn aud_8_5_test_cases_3d_and_10_one_entry_per_day_door_and_name_without_identity() {
    let places = Places::new();
    three_days_of_queries(&places);
    let (reading, _) = reader(&places);
    let days = UsageDays::new(
        UtcDay::parse("2026-11-27").unwrap(),
        UtcDay::parse("2026-11-28").unwrap(),
    )
    .unwrap();
    let counts = block_on(reading.usage(&days)).unwrap();
    let entries =
        |entries: &[accipiter_ports::UsageEntry]| -> Vec<(String, String, String, u64, u64)> {
            entries
                .iter()
                .map(|entry| {
                    (
                        entry.day.clone(),
                        entry.door.clone(),
                        entry.name.clone(),
                        entry.requests,
                        entry.errors,
                    )
                })
                .collect()
        };
    let entry = |day: &str, door: &str, name: &str, requests: u64, errors: u64| {
        (
            day.to_owned(),
            door.to_owned(),
            name.to_owned(),
            requests,
            errors,
        )
    };
    assert_eq!(
        entries(&counts.metrics),
        [
            entry("2026-11-27", "api", "sales", 1, 0),
            entry("2026-11-27", "mcp", "sales", 1, 1),
            entry("2026-11-28", "api", "margin", 1, 0),
            entry("2026-11-28", "api", "sales", 2, 1),
        ]
    );
    assert_eq!(
        entries(&counts.dimensions),
        [entry("2026-11-27", "api", "region", 1, 0)]
    );
    let text = format!("{counts:?}");
    assert!(!text.contains("ana") && !text.contains("bo\"") && !text.contains("session"));
}
