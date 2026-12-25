//! What the coexistence test asks of two replicas that share the result cache: the answers of both,
//! the purge and the publications that change.

use std::time::Duration;

use serde_json::{Value, json};

use super::http::{Answer, QUESTION, send, token};
use super::replica::Replica;

/// How many times, a second apart, a replica is asked before it counts as not reading a pointer
/// that moved: it reads it every ten seconds (SES-6.1).
const POINTER_ATTEMPTS: u32 = 60;

/// A question whose plan the two compilers write differently: that of Menura 1.7.0 carries one
/// column less than that of 1.6.2 (CCH-1.2).
const OTHER_PLAN: &str = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
    "query": {"dimensions": ["orders.order_id"], "filter": "orders.amount > 5"},
    "reference_time": "2026-11-15T12:00:00-04:00", "result_format": "json"}"#;

/// The answer of `replica` to `question`.
fn answer(replica: &Replica, question: &str) -> Answer {
    let user = token(replica.address, &["accipiter:query"]);
    let path = "/v1/query";
    let answer = send(replica.address, "POST", path, Some(&user), Some(question));
    assert_eq!(answer.status, 200, "{}: {}", replica.name, answer.text());
    answer
}

/// The rows of the answer of `replica` to [`OTHER_PLAN`], in order, and whether the result came
/// from the cache.
pub fn ask_other_plan(replica: &Replica) -> (Vec<String>, bool) {
    let document = answer(replica, OTHER_PLAN).json();
    let rows = document["rows"].as_array().unwrap().iter();
    let mut rows: Vec<String> = rows.map(Value::to_string).collect();
    rows.sort_unstable();
    (rows, from_cache(&document))
}

/// The answer of `replica` to the question: the total, and whether its receipt says that the
/// result came from the cache.
pub fn ask(replica: &Replica) -> (i64, bool) {
    let document = answer(replica, QUESTION).json();
    let total = &document["rows"][0][0];
    let total = total.as_i64().or_else(|| total.as_str()?.parse().ok());
    (total.unwrap(), from_cache(&document))
}

/// Whether the receipt of the answer `document` says that the result came from the cache.
fn from_cache(document: &Value) -> bool {
    let receipt = document["receipt"].as_str().unwrap();
    let payload = receipt.split('.').nth(1).unwrap();
    let payload = accipiter_contracts::base64::decode_url(payload).unwrap();
    let payload: Value = serde_json::from_slice(&payload).unwrap();
    payload["cache"].as_bool().unwrap()
}

/// Asks `replica` until its total is `total`; returns whether that answer came from the cache.
/// Every answer until then is a good one, with the total of the publication it read before.
pub fn ask_until(replica: &Replica, total: i64) -> bool {
    for _ in 0..POINTER_ATTEMPTS {
        let (found, cached) = ask(replica);
        if found == total {
            return cached;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    panic!("{} answers {total}", replica.name);
}

/// The administration of the cache at `replica`: `GET /v1/admin/cache`, or the purge of `table`.
fn administer(replica: &Replica, table: Option<&str>) -> Value {
    let admin = token(replica.address, &["accipiter:admin"]);
    let body = table.map(|table| json!({ "range": "table", "table": table }).to_string());
    let (method, path) = match table {
        Some(_) => ("POST", "/v1/admin/cache/purge"),
        None => ("GET", "/v1/admin/cache"),
    };
    send(replica.address, method, path, Some(&admin), body.as_deref()).json()
}

/// Purges the table `table` at `replica`; returns the number of the mark (CCH-10.2).
pub fn purge(replica: &Replica, table: &str) -> u64 {
    let purged = administer(replica, Some(table));
    assert_eq!(purged["table_in_publication"], true, "{purged}");
    purged["mark"].as_u64().unwrap()
}

/// The number of the last mark that `replica` knows (CCH-10.1).
pub fn last_mark(replica: &Replica) -> u64 {
    let usage = administer(replica, None);
    assert_eq!(usage["enabled"], true, "{usage}");
    usage["last_mark"].as_u64().unwrap()
}

/// Waits until `replica` knows the mark `mark` that another replica wrote (CCH-7.4).
pub fn wait_for_mark(replica: &Replica, mark: u64) {
    for _ in 0..POINTER_ATTEMPTS {
        if last_mark(replica) == mark {
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    panic!("{} does not know the mark {mark}", replica.name);
}
