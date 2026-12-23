//! Isolation between the permission profiles of the suite (TST-2.4, TST-2.4a; test case 13a of
//! `testing.md`), with the objects of 0.5.0: results, receipts and session tickets.
//!
//! The six profiles of TST-2.4a run the same queries, sessions included, through the real API
//! door of a replica over the conformance model, data and identities (see `isolation_support`).
//! Each profile first asks for its own objects, which the readers receive. Then every profile
//! asks for the objects of every other one: the status of its requests, its kept receipt and its
//! session, and a query with its ticket. None of these is delivered to it or accepted from it,
//! and no answer it receives carries a receipt or a ticket of another profile.

#![cfg(test)]

mod discover_support;
mod isolation_support;
mod session_pin_support;

use isolation_support::exchanges::{Answer, Call};
use isolation_support::{Profile, Replica, question};
use serde_json::Value;

/// The objects of one profile.
#[derive(Default)]
struct Objects {
    /// The `request_id` of its query in the `json` format, and of its query in the `arrow`
    /// format, whose receipt is kept (API-4.2).
    requests: Vec<String>,
    /// The receipts it received.
    receipts: Vec<String>,
    /// The ticket of its session.
    ticket: Option<String>,
}

/// The single value of the result document of `answer`, as text.
fn total(answer: &Answer) -> String {
    match &answer.json()["rows"][0][0] {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn request_id(answer: &Answer) -> String {
    answer.header("accipiter-request-id").unwrap().to_owned()
}

/// Runs the queries of the suite as `profile`, and asks for its own objects: what it receives.
fn own_objects(replica: &Replica, profile: &Profile) -> Objects {
    let token = Some(profile.token.as_str());
    let mut objects = Objects::default();
    let opened = replica.send(&Call::new("POST", "/v1/sessions", token));
    if opened.status != 200 {
        return objects;
    }
    let ticket = opened.json()["ticket"].as_str().unwrap().to_owned();
    let body = question("total_amount", "json", "");
    let json = replica.send(&Call::new("POST", "/v1/query", token).with_body(&body));
    assert_eq!(json.status, 200, "{}: {}", profile.name, json.text());
    objects.requests.push(request_id(&json));
    objects
        .receipts
        .push(json.json()["receipt"].as_str().unwrap().to_owned());
    let body = question("total_amount", "arrow", "");
    let arrow = replica.send(&Call::new("POST", "/v1/query", token).with_body(&body));
    assert_eq!(arrow.status, 200, "{}: {}", profile.name, arrow.text());
    let arrow_request = request_id(&arrow);
    let kept = replica.send(&Call::new(
        "GET",
        &format!("/v1/receipts/{arrow_request}"),
        token,
    ));
    assert_eq!(kept.status, 200, "{} reads its kept receipt", profile.name);
    objects.receipts.push(kept.text());
    objects.requests.push(arrow_request);
    let body = question(
        "total_amount",
        "json",
        &format!(r#", "session": "{ticket}""#),
    );
    let pinned = replica.send(&Call::new("POST", "/v1/query", token).with_body(&body));
    assert_eq!(
        pinned.status, 200,
        "{} queries with its ticket",
        profile.name
    );
    assert_eq!(total(&pinned), total(&json), "{}", profile.name);
    objects.ticket = Some(ticket);
    objects
}

/// What `asker` receives when it asks for the objects `objects` of another profile.
fn foreign_answers(replica: &Replica, asker: &Profile, objects: &Objects) -> Vec<(String, Answer)> {
    let token = Some(asker.token.as_str());
    let mut answers = Vec::new();
    for id in &objects.requests {
        for path in [format!("/v1/requests/{id}"), format!("/v1/receipts/{id}")] {
            let answer = replica.send(&Call::new("GET", &path, token));
            answers.push((format!("GET {path}"), answer));
        }
    }
    if let Some(ticket) = &objects.ticket {
        let describe = Call::new("GET", "/v1/sessions/current", token).with_ticket(ticket);
        answers.push((
            "GET /v1/sessions/current".to_owned(),
            replica.send(&describe),
        ));
        let body = question(
            "total_amount",
            "json",
            &format!(r#", "session": "{ticket}""#),
        );
        let query = Call::new("POST", "/v1/query", token).with_body(&body);
        answers.push((
            "POST /v1/query with the ticket".to_owned(),
            replica.send(&query),
        ));
    }
    answers
}

#[test]
fn tst_2_4_no_profile_receives_or_has_accepted_a_result_receipt_or_ticket_of_another() {
    let Some(replica) = Replica::start("isolation") else {
        return;
    };
    let objects: Vec<Objects> = replica
        .profiles
        .iter()
        .map(|profile| own_objects(&replica, profile))
        .collect();
    let readers = [
        "reader-north",
        "reader-south",
        "reader-without-stock",
        "second-issuer-reader",
    ];
    for (profile, own) in replica.profiles.iter().zip(&objects) {
        let reader = readers.contains(&profile.name);
        assert_eq!(
            own.ticket.is_some(),
            reader,
            "{} opens a session",
            profile.name
        );
    }
    for (owner, owned) in replica.profiles.iter().zip(&objects) {
        for asker in replica
            .profiles
            .iter()
            .filter(|asker| asker.name != owner.name)
        {
            for (call, answer) in foreign_answers(&replica, asker, owned) {
                let what = format!("{} asks {call} of {}", asker.name, owner.name);
                assert_ne!(answer.status, 200, "{what}: {}", answer.text());
                for secret in owned.receipts.iter().chain(&owned.ticket) {
                    assert!(!answer.text().contains(secret.as_str()), "{what}");
                }
            }
        }
    }
}

#[test]
fn tst_2_4a_each_reader_receives_only_the_rows_and_datasets_its_profile_allows() {
    let Some(replica) = Replica::start("isolation-rows") else {
        return;
    };
    let ask = |name: &str, metric: &str| {
        let token = Some(replica.profile(name).token.as_str());
        let body = question(metric, "json", "");
        replica.send(&Call::new("POST", "/v1/query", token).with_body(&body))
    };
    for (name, expected) in [
        ("reader-north", "150"),
        ("reader-south", "2000"),
        ("reader-without-stock", "150"),
        ("second-issuer-reader", "150"),
    ] {
        let answer = ask(name, "total_amount");
        assert_eq!(answer.status, 200, "{name}: {}", answer.text());
        assert_eq!(
            total(&answer),
            expected,
            "{name} reads the orders of its region"
        );
    }
    for name in ["reader-north", "reader-south", "second-issuer-reader"] {
        let answer = ask(name, "total_quantity");
        assert_eq!(answer.status, 200, "{name}: {}", answer.text());
        assert_eq!(total(&answer), "42", "{name} reads the stock");
    }
    let refused = ask("reader-without-stock", "total_quantity");
    assert_ne!(refused.status, 200, "{}", refused.text());
    for name in ["auditor", "operator"] {
        let answer = ask(name, "total_amount");
        assert_ne!(answer.status, 200, "{name} has no query scope");
    }
}
