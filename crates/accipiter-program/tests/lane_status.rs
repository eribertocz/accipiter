//! `GET /v1/admin/status` of a replica whose lanes are full, over real worker processes, the real
//! door and real tokens (LIM-11.4a, LIM-2.7).

#![cfg(test)]

mod cache_support;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::num::NonZeroU64;
use std::thread;
use std::time::Duration;

use isolation_support::exchanges::{Answer, Call};
use isolation_support::{Replica, question};
use lanes_support::{replica, settings};
use serde_json::{Value, json};

const LONG_WAIT: Duration = Duration::from_secs(60);

/// The answer to the total amount of the orders above `least`: each number is another question.
fn ask(replica: &Replica, token: &str, least: u32) -> Answer {
    let body = question("total_amount", "json", "");
    let filter = format!("\"query\": {{\"filter\": \"orders.amount > {least}\", ");
    let body = body.replace("\"query\": {", &filter);
    replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body))
}

/// The answer to `GET /v1/admin/status` with `token`.
fn asked_status(replica: &Replica, token: &str) -> Answer {
    replica.send(&Call::new("GET", "/v1/admin/status", Some(token)))
}

/// The status of `replica`, for its operator.
fn status(replica: &Replica) -> Value {
    let answer = asked_status(replica, &replica.profile("operator").token);
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()
}

/// What the status says of a lane of one worker process and a queue of `queue_length`.
fn lane(name: &str, busy: u64, queued: u64, queue_length: u64) -> Value {
    json!({"lane": name, "workers": 1, "busy": busy, "queued": queued,
           "queue_length": queue_length, "in_progress": busy + queued})
}

/// Waits until the status of `replica` says `lanes`: a request that was answered leaves its place
/// a moment after its client has the answer.
fn lanes_become(replica: &Replica, lanes: &Value) {
    for _ in 0..200 {
        if status(replica)["lanes"] == *lanes {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(status(replica)["lanes"], *lanes);
}

// Covers: behavior/limits/lanes-and-fairness.md#29
#[test]
fn lim_11_4a_the_status_shows_a_full_lane_and_its_queue_and_names_no_user() {
    let mut settings = settings(&["screen", "agents"], LONG_WAIT);
    settings.lanes[0].1.queue_length = NonZeroU64::new(2).unwrap();
    let Some((replica, watch)) = replica("status-full", &settings) else {
        return;
    };
    let reader = replica.profile("reader-north");
    let idle = status(&replica);
    let expected = json!([lane("screen", 0, 0, 2), lane("agents", 0, 0, 1)]);
    assert_eq!(idle["lanes"], expected);
    assert_eq!(idle["accipiter_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(idle["main_process"]["in_progress"], 1);
    assert_eq!(idle["memory"]["budget_bytes"], Value::Null);
    assert_eq!(
        idle["memory"]["declared_bytes"],
        settings.memory.declared_bytes
    );
    let source = &idle["circuit_breakers"][0];
    assert_eq!(source["open"], false);
    assert_eq!(source["retry_after_seconds"], Value::Null);

    watch.close(Some("screen"));
    thread::scope(|scope| {
        let ask = |least| watch.expected(ask(&replica, &reader.token, least)).status;
        let running = scope.spawn(move || ask(1));
        watch.until_reached(1);
        let waiting = [2, 3].map(|least| scope.spawn(move || ask(least)));
        watch.until_queued("screen", 2);
        let full = status(&replica);
        assert_eq!(full["lanes"][0], lane("screen", 1, 2, 2));
        assert_eq!(full["lanes"][1], lane("agents", 0, 0, 1));
        assert_eq!(full["main_process"]["in_progress"], 4);
        assert_eq!(full["chain_id"], idle["chain_id"]);
        for name in ["subject", "issuer"] {
            let named = reader.fixture[name].as_str().unwrap();
            assert!(
                !full.to_string().contains(&format!("\"{named}\"")),
                "{full}"
            );
        }
        watch.close(None);
        assert_eq!(running.join().unwrap(), 200);
        for answer in waiting {
            assert_eq!(answer.join().unwrap(), 200);
        }
    });
}

/// The identifier of the one request whose status `replica` keeps, once it keeps it (API-6).
fn only_request(replica: &Replica) -> String {
    let statuses = replica.root.join("durable/requests");
    for _ in 0..600 {
        let first = std::fs::read_dir(&statuses).ok();
        if let Some(Ok(request)) = first.and_then(|mut requests| requests.next()) {
            return request.file_name().into_string().unwrap();
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("no request is kept");
}

// Covers: behavior/limits/lanes-and-fairness.md#5
#[test]
fn adm_1_3_lim_2_7_with_every_lane_full_the_operator_sees_the_status_and_cancels() {
    let settings = settings(&["screen"], LONG_WAIT);
    let Some((replica, watch)) = replica("status-cancel", &settings) else {
        return;
    };
    let reader = &replica.profile("reader-north").token;
    let scopes = ["accipiter:query", "accipiter:operate"];
    let operator = replica.token("operator-1", &scopes, "NORTH");
    watch.close(Some("screen"));
    thread::scope(|scope| {
        let running = scope.spawn(|| watch.expected(ask(&replica, reader, 1)));
        watch.until_reached(1);
        let path = format!("/v1/requests/{}", only_request(&replica));
        let waiting = scope.spawn(|| watch.expected(ask(&replica, reader, 2)));
        watch.until_queued("screen", 1);
        assert_eq!(ask(&replica, reader, 3).status, 429, "the lane is full");
        lanes_become(&replica, &json!([lane("screen", 1, 1, 1)]));
        let cancelled = replica.send(&Call::new("DELETE", &path, Some(&operator)));
        assert_eq!(cancelled.status, 202, "{}", cancelled.text());
        // The replica reads the mark at least every second (API-6.2).
        thread::sleep(Duration::from_secs(3));
        watch.close(None);
        assert_eq!(running.join().unwrap().json()["code"], "ACC_REC_CANCELLED");
        assert_eq!(waiting.join().unwrap().status, 200);
    });
    lanes_become(&replica, &json!([lane("screen", 0, 0, 1)]));
}
