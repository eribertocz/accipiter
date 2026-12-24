//! What a signed receipt says of its columns, and what the usage statistics count, through the
//! real API door of a replica (see `isolation_support`): RCP-2.6a, AUD-3.1b, AUD-8.5a.

#![cfg(test)]

mod discover_support;
mod isolation_support;
mod session_pin_support;

use isolation_support::exchanges::Call;
use isolation_support::{Replica, question};
use serde_json::{Value, json};

/// The payload of the signed receipt of the `json` query `body` of the reader.
fn receipt(replica: &Replica, body: &str) -> Value {
    let token = Some(replica.profile("reader-north").token.as_str());
    let answer = replica.send(&Call::new("POST", "/v1/query", token).with_body(body));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let document = answer.json();
    let payload = document["receipt"].as_str().unwrap().split('.').nth(1);
    let payload = accipiter_contracts::base64::decode_url(payload.unwrap()).unwrap();
    serde_json::from_slice(&payload).unwrap()
}

/// The question of the total amount by region, with the alias `alias`.
fn by_region(alias: &str) -> String {
    let mut body: Value = serde_json::from_str(&question("total_amount", "json", "")).unwrap();
    body["query"] = json!({"dimensions": ["orders.region"],
        "metrics": [{"metric": "total_amount", "alias": alias}]});
    body.to_string()
}

/// A token of the test issuer with the two scopes that the route of the usage statistics lists.
fn usage_token(replica: &Replica) -> String {
    let body = json!({"subject": "operator-1", "roles": [], "attributes": {},
        "scopes": ["accipiter:operate", "accipiter:admin"]});
    let body = body.to_string();
    let answer = replica.send(&Call::new("POST", "/dev/token", None).with_body(&body));
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["access_token"].as_str().unwrap().to_owned()
}

#[test]
fn rcp_2_6a_aud_3_1b_aud_8_5a_two_aliases_are_one_metric_with_its_meaning() {
    let Some(replica) = Replica::start("column-meaning") else {
        return;
    };
    let mut days = Vec::new();
    for alias in ["amount", "region_total"] {
        let receipt = receipt(&replica, &by_region(alias));
        assert_eq!(
            receipt["columns"],
            json!([
                {"name": "region", "label": "Region", "description": "The region of the order"},
                {"name": alias, "label": "", "description": "The sum of the order amounts"},
            ])
        );
        let instant = receipt["delivered_at"].as_str().unwrap();
        days.push(instant.split('T').next().unwrap().to_owned());
    }
    let token = usage_token(&replica);
    let path = format!("/v1/usage?from={}&to={}", days[0], days[1]);
    let answer = replica.send(&Call::new("GET", &path, Some(&token)));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let usage = answer.json();
    for (list, name) in [("metrics", "TOTAL_AMOUNT"), ("dimensions", "ORDERS.REGION")] {
        let entries = usage[list].as_array().unwrap();
        assert!(entries.iter().all(|entry| entry["name"] == name), "{usage}");
        let requests: u64 = entries
            .iter()
            .filter_map(|entry| entry["requests"].as_u64())
            .sum();
        assert_eq!(requests, 2, "{usage}");
    }
}
