//! What the coexistence test asks when the replica of the branch has the result cache on, which the
//! previous version does not have: the answers of both, the purge and the publications that change.

use std::time::Duration;

use serde_json::{Value, json};

use super::http::{QUESTION, send, token};
use super::replica::Replica;

/// How many times, a second apart, a replica is asked before it counts as not reading a pointer
/// that moved: it reads it every ten seconds (SES-6.1).
const POINTER_ATTEMPTS: u32 = 60;

/// The answer of `replica` to the question: the total, and whether its receipt says that the
/// result came from the cache.
pub fn ask(replica: &Replica) -> (i64, bool) {
    let user = token(replica.address, &["accipiter:query"]);
    let answer = send(
        replica.address,
        "POST",
        "/v1/query",
        Some(&user),
        Some(QUESTION),
    );
    assert_eq!(answer.status, 200, "{}: {}", replica.name, answer.text());
    let document = answer.json();
    let total = &document["rows"][0][0];
    let total = total.as_i64().or_else(|| total.as_str()?.parse().ok());
    let receipt = document["receipt"].as_str().unwrap();
    let payload = receipt.split('.').nth(1).unwrap();
    let payload = accipiter_contracts::base64::decode_url(payload).unwrap();
    let payload: Value = serde_json::from_slice(&payload).unwrap();
    (total.unwrap(), payload["cache"].as_bool().unwrap())
}

/// Asks `replica` until its total is `total`: every answer until then is a good one, with the
/// total of the publication it read before.
pub fn ask_until(replica: &Replica, total: i64) {
    for _ in 0..POINTER_ATTEMPTS {
        if ask(replica).0 == total {
            return;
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

/// Asserts that `replica`, of the previous version, answers that it does not have the two
/// functions of the cache yet (ADM-8.3, RDM-4.1).
pub fn assert_no_cache_yet(replica: &Replica) {
    for table in [None, Some("shop.orders")] {
        let refused = administer(replica, table);
        assert_eq!(refused["code"], "ACC_NOT_YET_AVAILABLE", "{refused}");
    }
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
