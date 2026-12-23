//! The answer of a hit against that of its execution, for each way to ask and to answer (CCH-1.2,
//! CCH-2.4b): the two forms of a question, the two formats, each kind of value, no rows, with and
//! without a ticket, and the three levels of the receipt.

#![cfg(test)]

mod cache_support;
mod discover_support;
mod isolation_support;
mod session_pin_support;

use cache_support::{READER, compact, comparable, delivered, id, receipt};
use isolation_support::Replica;
use isolation_support::exchanges::{Answer, Call};
use isolation_support::lake::{Fixture, Published, Relation};
use serde_json::{Value, json};

/// A table with one column for each kind of value.
const VALUES: Fixture = Fixture {
    name: "values",
    relations: &[Relation {
        name: "samples",
        source: "gold.samples",
        columns: &[
            ("sample_id", "INTEGER"),
            ("flag", "BOOLEAN NULL"),
            ("tiny", "TINYINT NULL"),
            ("big", "BIGINT NULL"),
            ("huge", "HUGEINT NULL"),
            ("unsigned_big", "UBIGINT NULL"),
            ("amount", "DECIMAL(18,3) NULL"),
            ("single", "FLOAT NULL"),
            ("ratio", "DOUBLE NULL"),
            ("label", "VARCHAR NULL"),
            ("raw", "BLOB NULL"),
            ("code", "UUID NULL"),
            ("day", "DATE NULL"),
            ("hour", "TIME NULL"),
            ("moment", "TIMESTAMP NULL"),
            ("instant", "TIMESTAMP WITH TIME ZONE NULL"),
        ],
        published: Published::Pinned,
    }],
    requests: (10_000, 100),
};

/// The questions, in the form of a query and in that of SQL: every value, no row and a metric.
fn questions() -> Vec<Value> {
    let names: Vec<&str> = VALUES.relations[0]
        .columns
        .iter()
        .map(|(name, _)| *name)
        .collect();
    let fields: Vec<String> = names.iter().map(|name| format!("samples.{name}")).collect();
    let listed = names.join(", ");
    let from = "FROM values_model.samples";
    vec![
        json!({"query": {"dimensions": fields}}),
        json!({"query": {"dimensions": fields, "filter": "samples.sample_id > 100"}}),
        json!({"query": {"dimensions": ["samples.flag"], "metrics": ["sample_count"]}}),
        json!({"sql": format!("SELECT {listed}, AGG(sample_count) AS n {from} GROUP BY ALL")}),
        json!({"sql": format!("SELECT {listed}, AGG(sample_count) AS n {from} \
                               WHERE sample_id > 100 GROUP BY ALL")}),
        json!({"sql": format!("SELECT flag, AGG(sample_count) AS n {from} GROUP BY flag")}),
    ]
}

/// A session of the user of `token`, as the member of a request.
fn session(replica: &Replica, token: &str) -> Value {
    let opened = replica.send(&Call::new("POST", "/v1/sessions", Some(token)));
    assert_eq!(opened.status, 200, "{}", opened.text());
    opened.json()["ticket"].clone()
}

/// The answer to `question` in `format`, with the ticket `session` unless it is null.
fn answer(
    replica: &Replica,
    token: &str,
    question: &Value,
    format: &str,
    session: &Value,
) -> Answer {
    let mut body = question.clone();
    body["contract"] = json!("accipiter.request");
    body["contract_version"] = json!("1.0.0");
    body["result_format"] = json!(format);
    if !session.is_null() {
        body["session"] = session.clone();
    }
    let body = body.to_string();
    let answer = replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body));
    assert_eq!(answer.status, 200, "{question}: {}", answer.text());
    answer
}

/// The detailed levels of the receipt of `answer`, without its times and what is of one request.
fn levels(replica: &Replica, token: &str, answer: &Answer) -> [Value; 2] {
    ["full", "technical"].map(|level| {
        let path = format!("/v1/receipts/{}/{level}", id(answer));
        let detailed = replica.send(&Call::new("GET", &path, Some(token)));
        assert_eq!(detailed.status, 200, "{level}: {}", detailed.text());
        let mut detailed = detailed.json();
        if let Some(receipt) = detailed.get_mut("receipt") {
            *receipt = comparable(receipt.take());
        }
        if level == "technical" {
            // The stages this request ran, and their times: a hit executes nothing.
            let timings = detailed.as_object_mut().unwrap().remove("timings_ms");
            assert!(timings.is_some_and(|timings| timings.is_object()));
        }
        detailed
    })
}

/// Asks `question` twice of an empty cache, and compares the hit with the execution.
fn compare(replica: &Replica, tokens: [&str; 2], question: &Value, format: &str, session: &Value) {
    let [reader, inspector] = tokens;
    replica.cache.clear();
    let [executed, hit] = [(); 2].map(|()| answer(replica, reader, question, format, session));
    let what = format!(
        "{question} in {format}, with a ticket: {}",
        !session.is_null()
    );
    let [first, second] = [&executed, &hit].map(|answer| receipt(replica, reader, answer));
    assert_eq!(
        [&first["cache"], &second["cache"]],
        [&json!(false), &json!(true)],
        "{what}"
    );
    assert_eq!(
        delivered(replica, reader, &hit),
        delivered(replica, reader, &executed),
        "{what}"
    );
    assert_ne!(
        compact(replica, reader, &hit),
        compact(replica, reader, &executed)
    );
    assert_eq!(comparable(second), comparable(first), "{what}");
    assert_eq!(
        levels(replica, inspector, &hit),
        levels(replica, inspector, &executed),
        "{what}"
    );
}

#[test]
fn cch_2_4b_a_hit_answers_as_its_execution_in_each_way_to_ask_and_to_answer() {
    let Some(replica) = Replica::start_cached("cache-answers", &VALUES) else {
        return;
    };
    let reader = replica.token("reader-1", &READER, "NORTH");
    let inspector = replica.token(
        "inspector-1",
        &["accipiter:audit", "accipiter:operate"],
        "NORTH",
    );
    let whole = answer(&replica, &reader, &questions()[0], "json", &Value::Null).json();
    assert_eq!(whole["rows"].as_array().map(Vec::len), Some(3), "{whole}");
    let none = answer(&replica, &reader, &questions()[1], "json", &Value::Null).json();
    assert_eq!(none["rows"], json!([]));
    for session in [Value::Null, session(&replica, &reader)] {
        for question in questions() {
            for format in ["json", "arrow"] {
                compare(&replica, [&reader, &inspector], &question, format, &session);
            }
        }
    }
}
