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
use isolation_support::lake::ISOLATION;
use isolation_support::{Profile, Replica, question};
use serde_json::{Value, json};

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

/// A replica without a cache and one with it, over the same data.
fn replicas(test: &str) -> Option<[Replica; 2]> {
    let without = Replica::start(test)?;
    let with = Replica::start_cached(&format!("{test}-cached"), &ISOLATION)?;
    Some([without, with])
}

/// The status of `answer` and its body without its identifier: what the cache cannot change.
fn told(what: String, answer: &Answer) -> (String, u16, String) {
    (what, answer.status, comparable(answer).1)
}

/// Every profile asks for every object of the others: what each request receives.
fn foreign(replica: &Replica) -> Vec<(String, u16, String)> {
    let mut received = Vec::new();
    let objects: Vec<Objects> = replica
        .profiles
        .iter()
        .map(|profile| own_objects(replica, profile))
        .collect();
    let readers = [
        "reader-north",
        "reader-south",
        "reader-without-stock",
        "second-issuer-reader",
    ];
    for (profile, own) in replica.profiles.iter().zip(&objects) {
        let reader = readers.contains(&profile.name);
        assert_eq!(own.ticket.is_some(), reader, "{}", profile.name);
    }
    for (owner, owned) in replica.profiles.iter().zip(&objects) {
        let others = replica.profiles.iter();
        for asker in others.filter(|asker| asker.name != owner.name) {
            let answers = foreign_answers(replica, asker, owned);
            for (place, (call, answer)) in answers.iter().enumerate() {
                let what = format!("{} asks {call} of {}", asker.name, owner.name);
                assert_ne!(answer.status, 200, "{what}: {}", answer.text());
                for secret in owned.receipts.iter().chain(&owned.ticket) {
                    assert!(!answer.text().contains(secret.as_str()), "{what}");
                }
                let what = format!("{}, {}, {place}", asker.name, owner.name);
                received.push(told(what, answer));
            }
        }
    }
    received
}

// Covers: behavior/cache.md#2
#[test]
fn tst_2_4_no_profile_receives_or_has_accepted_a_result_receipt_or_ticket_of_another() {
    let Some([without, with]) = replicas("isolation") else {
        return;
    };
    let received = foreign(&without);
    assert_ne!(received, []);
    assert_eq!(foreign(&with), received);
    assert!(with.cache.entries() > 0, "the cache was used");
}

/// Each profile asks `metric`, twice: what it receives each time.
fn asked(replica: &Replica, metric: &str) -> Vec<(&'static str, u16, String)> {
    let ask = |profile: &Profile| {
        let body = question(metric, "json", "");
        let call = Call::new("POST", "/v1/query", Some(&profile.token)).with_body(&body);
        let answer = replica.send(&call);
        let received = if answer.status == 200 {
            total(&answer)
        } else {
            comparable(&answer).1
        };
        (profile.name, answer.status, received)
    };
    let twice = replica.profiles.iter().chain(&replica.profiles);
    twice.map(ask).collect()
}

#[test]
fn tst_2_4a_each_reader_receives_only_the_rows_and_datasets_its_profile_allows() {
    let Some([without, with]) = replicas("isolation-rows") else {
        return;
    };
    for (metric, expected) in [
        (
            "total_amount",
            [
                ("reader-north", "150"),
                ("reader-south", "2000"),
                ("reader-without-stock", "150"),
                ("second-issuer-reader", "150"),
            ]
            .as_slice(),
        ),
        (
            "total_quantity",
            &[
                ("reader-north", "42"),
                ("reader-south", "42"),
                ("second-issuer-reader", "42"),
            ],
        ),
    ] {
        let received = asked(&without, metric);
        for (name, status, total) in &received {
            match expected.iter().find(|(reader, _)| reader == name) {
                Some((_, expected)) => assert_eq!((*status, total.as_str()), (200, *expected)),
                None => assert_ne!(*status, 200, "{name} may not ask {metric}: {total}"),
            }
        }
        assert_eq!(asked(&with, metric), received, "{metric}");
    }
    assert!(with.cache.entries() > 0, "the cache was used");
}

/// A token of the test issuer for the profile `name`, with the scope `accipiter:discover`.
fn discover_token(replica: &Replica, name: &str) -> String {
    let fixture = &replica.profile(name).fixture;
    let body = json!({"subject": fixture["subject"], "scopes": ["accipiter:discover"],
        "roles": fixture["roles"], "attributes": fixture["attributes"]});
    let body = body.to_string();
    let answer = replica.send(&Call::new("POST", "/dev/token", None).with_body(&body));
    assert_eq!(answer.status, 200, "{name}: {}", answer.text());
    answer.json()["access_token"].as_str().unwrap().to_owned()
}

/// Every answer of the functions over the catalog to a user with `token` who names the
/// dataset, the field and the metric of `named`, in German: only the stock is translated to it.
fn catalog_answers(replica: &Replica, token: &str, named: [&str; 3]) -> Vec<Answer> {
    let [dataset, field, metric] = named;
    let get = |path: &str| replica.send(&Call::new("GET", path, Some(token)).with_languages("de"));
    let post = |path: &str, body: &Value| {
        let body = body.to_string();
        let call = Call::new("POST", path, Some(token)).with_languages("de");
        replica.send(&call.with_body(&body))
    };
    let element = |kind: &str, reference: &str| {
        let body = json!({"kind": kind, "reference": reference});
        post("/v1/catalog/element", &body)
    };
    vec![
        get("/v1/catalog"),
        get("/v1/catalog?view=list&limit=1"),
        get("/v1/catalog/changes"),
        element("dataset", dataset),
        element("field", field),
        element("metric", metric),
        post(
            "/v1/catalog/combinable",
            &json!({"metrics": ["TOTAL_AMOUNT", metric]}),
        ),
    ]
}

/// The headers and the body of `answer`, without its identifier and its date.
fn comparable(answer: &Answer) -> (Vec<String>, String) {
    let id = request_id(answer);
    let headers = answer.headers.replace(&id, "");
    let headers = headers.lines().filter(|line| !line.starts_with("date: "));
    (
        headers.map(str::to_owned).collect(),
        answer.text().replace(&id, ""),
    )
}

/// The language of the texts of `answer`.
fn language(answer: &Answer) -> Option<String> {
    let headers = answer.headers.to_lowercase();
    let mut lines = headers.lines();
    lines.find_map(|line| line.strip_prefix("content-language: ").map(str::to_owned))
}

// Covers: behavior/discover/catalog.md#1, behavior/discover/catalog.md#25
#[test]
fn dis_1_1_each_reader_sees_only_the_catalog_of_its_roles() {
    let Some(replica) = Replica::start("isolation-catalog") else {
        return;
    };
    let stock = ["STOCK", "STOCK.QUANTITY", "TOTAL_QUANTITY"];
    let keeper = discover_token(&replica, "reader-north");
    let answers = catalog_answers(&replica, &keeper, stock);
    for answer in &answers {
        assert_eq!(answer.status, 200, "{}", answer.text());
    }
    let whole = answers[0].json();
    assert_eq!(language(&answers[0]).as_deref(), Some("de"));
    assert_eq!(whole["datasets"][1]["label"], "Lagerbestand");
    assert_eq!(whole["datasets"].as_array().unwrap().len(), 2);
    assert_eq!(whole["metrics"].as_array().unwrap().len(), 2);

    let without = discover_token(&replica, "reader-without-stock");
    let hidden = catalog_answers(&replica, &without, stock);
    let absent = catalog_answers(&replica, &without, ["absent", "absent.absent", "absent"]);
    let part = hidden[0].json();
    assert_eq!(language(&hidden[0]).as_deref(), Some("und"));
    // Over the whole catalog, in German, what is not translated says so; over this one, whose
    // texts are all the original ones, nothing does (DIS-10.2a).
    let original = |element: &mut Value| {
        let language = element.as_object_mut().unwrap().remove("language");
        assert_eq!(language, Some(json!("und")), "{element}");
    };
    let mut orders = whole["datasets"][0].clone();
    original(&mut orders["fields"][2]);
    assert_eq!(part["datasets"], json!([orders]));
    let mut amount = whole["metrics"][0].clone();
    original(&mut amount);
    amount["reachable_datasets"] = part["metrics"][0]["reachable_datasets"].clone();
    assert_eq!(part["metrics"], json!([amount]));
    for (hidden, absent) in hidden.iter().zip(&absent) {
        let text = format!("{}{}", hidden.headers, hidden.text()).to_lowercase();
        for name in ["stock", "quantity", "item_id", "lager"] {
            assert!(!text.contains(name), "{text}");
        }
        assert_eq!(hidden.status, absent.status);
        assert_eq!(comparable(hidden), comparable(absent));
    }
    for refused in &hidden[3..] {
        assert_eq!(refused.status, 404, "{}", refused.text());
        assert_eq!(refused.json()["code"], "ACC_DIS_NOT_FOUND");
    }
}

#[test]
fn api_2_3a_a_header_that_is_not_a_ticket_opens_no_data() {
    let Some(replica) = Replica::start("isolation-ticket") else {
        return;
    };
    let reader = replica.profile("reader-north").token.clone();
    let discover = discover_token(&replica, "reader-north");
    let body = question("total_amount", "json", "");
    for ticket in ["", "not-a-ticket", "\u{e9}"] {
        for call in [
            Call::new("POST", "/v1/query", Some(&reader)).with_body(&body),
            Call::new("GET", "/v1/catalog", Some(&discover)),
            Call::new("GET", "/v1/sessions/current", Some(&reader)),
        ] {
            let answer = replica.send(&call.with_ticket(ticket));
            assert_eq!(answer.status, 400, "{ticket}: {}", answer.text());
            assert_eq!(answer.json()["code"], "ACC_SES_TICKET_INVALID");
        }
    }
}
