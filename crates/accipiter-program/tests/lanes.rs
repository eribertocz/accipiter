//! The lanes, their queues and the circuit breaker of a source, over real worker processes, the
//! real door and real tokens (LIM-2, LIM-5, LIM-9): what each identity gets, end to end.

#![cfg(test)]

mod cache_support;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::num::NonZeroU64;
use std::thread;
use std::time::Duration;

use cache_support::receipt;
use isolation_support::exchanges::{Answer, Call};
use isolation_support::identity::{AGENT_CLIENT, partner_token_of, supplier_token};
use isolation_support::lake::{Fixture, ISOLATION, Published, Relation};
use isolation_support::{Replica, question};
use lanes_support::{replica, replica_over, settings};

const LONG_WAIT: Duration = Duration::from_secs(60);

/// The answer to the total amount of the orders above `least`: each number is another question.
fn ask(replica: &Replica, token: &str, least: u32) -> Answer {
    let body = question("total_amount", "json", "");
    let filter = format!("\"query\": {{\"filter\": \"orders.amount > {least}\", ");
    let body = body.replace("\"query\": {", &filter);
    replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body))
}

/// The code of the error `answer`.
fn code(answer: &Answer) -> String {
    let code = &answer.json()["code"];
    let code = code.as_str();
    code.unwrap_or_else(|| panic!("{}", answer.text()))
        .to_owned()
}

/// The lane that the capabilities of `token` state.
fn lane(replica: &Replica, token: &str) -> String {
    let answer = replica.send(&Call::new("GET", "/v1/capabilities", Some(token)));
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["lane"].as_str().unwrap().to_owned()
}

// Covers: behavior/limits/lanes-and-fairness.md#10
// Covers: behavior/limits/lanes-and-fairness.md#19
#[test]
fn lim_2_2_the_client_and_the_issuer_give_the_lane_and_nothing_else() {
    let settings = settings(&["screen", "agents", "external"], LONG_WAIT);
    let Some((replica, watch)) = replica("lanes-identity", &settings) else {
        return;
    };
    let reader = &replica.profile("second-issuer-reader").fixture;
    let assistant = partner_token_of(reader, AGENT_CLIENT);
    let screen = partner_token_of(reader, "browser");
    let supplier = supplier_token(reader);
    assert_eq!(lane(&replica, &assistant), "agents");
    assert_eq!(lane(&replica, &screen), "screen");
    assert_eq!(lane(&replica, &supplier), "external");

    let answers = [&assistant, &screen, &supplier].map(|token| {
        // Without what the cache keeps, each one is executed in its lane.
        replica.cache.clear();
        let answer = ask(&replica, token, 10);
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer
    });
    assert_eq!(watch.reached(), ["agents", "screen", "external"]);
    // The same person and the same question: both executions gave the same result.
    let [of_agents, of_screen] =
        [(&assistant, &answers[0]), (&screen, &answers[1])].map(|(token, answer)| {
            let fingerprint = receipt(&replica, token, answer)["result"]["fingerprint"].clone();
            assert!(fingerprint.is_string(), "{fingerprint}");
            fingerprint
        });
    assert_eq!(of_agents, of_screen);
    assert_eq!(answers[0].json()["rows"], answers[1].json()["rows"]);

    // What one lane computed is delivered to the same person in the other: one `cache_key`.
    ask(&replica, &assistant, 11);
    assert_eq!(ask(&replica, &screen, 11).status, 200);
    assert_eq!(watch.reached().len(), 4);
}

// Covers: behavior/limits/lanes-and-fairness.md#8
// Covers: behavior/limits/lanes-and-fairness.md#18
#[test]
fn lim_2_5_a_full_lane_refuses_its_own_requests_and_no_other() {
    let settings = settings(&["screen", "agents"], LONG_WAIT);
    let Some((replica, watch)) = replica("lanes-full", &settings) else {
        return;
    };
    let reader = &replica.profile("second-issuer-reader").fixture;
    let assistant = partner_token_of(reader, AGENT_CLIENT);
    let screen = partner_token_of(reader, "browser");
    watch.close(Some("agents"));
    thread::scope(|scope| {
        let running = scope.spawn(|| watch.expected(ask(&replica, &assistant, 1)));
        watch.until_reached(1);
        let waiting = scope.spawn(|| watch.expected(ask(&replica, &assistant, 2)));
        watch.until_queued("agents", 1);
        let refused = ask(&replica, &assistant, 3);
        assert_eq!(refused.status, 429, "{}", refused.text());
        assert_eq!(code(&refused), "ACC_LIM_QUEUE_FULL");
        assert_eq!(refused.header("retry-after"), Some("60"));
        assert_eq!(ask(&replica, &screen, 4).status, 200);
        assert_eq!(watch.reached(), ["agents", "screen"]);
        watch.close(None);
        for answer in [running, waiting] {
            assert_eq!(answer.join().unwrap().status, 200);
        }
    });
    assert_eq!(watch.reached(), ["agents", "screen", "agents"]);
}

// Covers: behavior/limits/lanes-and-fairness.md#9
#[test]
fn lim_5_2_a_request_that_waits_too_long_leaves_the_queue() {
    let settings = settings(&["screen"], Duration::from_secs(1));
    let Some((replica, watch)) = replica("lanes-timeout", &settings) else {
        return;
    };
    let reader = &replica.profile("reader-north").token;
    watch.close(Some("screen"));
    thread::scope(|scope| {
        let running = scope.spawn(|| watch.expected(ask(&replica, reader, 1)));
        watch.until_reached(1);
        assert_eq!(code(&ask(&replica, reader, 2)), "ACC_LIM_QUEUE_TIMEOUT");
        watch.until_queued("screen", 0);
        watch.close(None);
        assert_eq!(running.join().unwrap().status, 200);
    });
    assert_eq!(watch.reached().len(), 1);
}

#[test]
fn lim_5_6_the_time_in_the_queue_is_not_time_of_execution() {
    let mut settings = settings(&["screen"], LONG_WAIT);
    let timeout = Duration::from_secs(5);
    settings.defaults.timeout = timeout;
    settings.lanes[0].1.limits.timeout = timeout;
    let Some((replica, watch)) = replica("lanes-waited", &settings) else {
        return;
    };
    let reader = &replica.profile("reader-north").token;
    watch.close(Some("screen"));
    thread::scope(|scope| {
        let running = scope.spawn(|| watch.expected(ask(&replica, reader, 1)));
        watch.until_reached(1);
        let waiting = scope.spawn(|| watch.expected(ask(&replica, reader, 2)));
        watch.until_queued("screen", 1);
        thread::sleep(timeout + Duration::from_secs(1));
        watch.close(None);
        running.join().unwrap();
        let waited = waiting.join().unwrap();
        assert_eq!(waited.status, 200, "{}", waited.text());
    });
}

#[test]
fn lim_2_3_a_request_that_names_a_lane_is_refused() {
    let settings = settings(&["screen", "agents"], LONG_WAIT);
    let Some((replica, watch)) = replica("lanes-chosen", &settings) else {
        return;
    };
    let reader = &replica.profile("reader-north").token;
    let body = question("total_amount", "json", ", \"lane\": \"agents\"");
    let answer = replica.send(&Call::new("POST", "/v1/query", Some(reader)).with_body(&body));
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(watch.reached().len(), 0);
}

// Covers: behavior/limits/circuit-breaker.md#1
// Covers: behavior/limits/circuit-breaker.md#3
#[test]
fn lim_9_2_a_source_that_is_down_is_not_asked_until_a_probe_finds_it_back() {
    let settings = settings(&["screen"], LONG_WAIT);
    let Some((replica, watch)) = replica("lanes-circuit", &settings) else {
        return;
    };
    let reader = &replica.profile("reader-north").token;
    let (lake, away) = (replica.root.join("lake"), replica.root.join("away"));
    std::fs::rename(&lake, &away).unwrap();
    for limit in [1, 2] {
        let answer = ask(&replica, reader, limit);
        assert_eq!(code(&answer), "ACC_EXD_SOURCE_UNAVAILABLE");
        assert!(!answer.text().contains(isolation_support::lake::DATA_SOURCE));
    }
    let refused = ask(&replica, reader, 3);
    assert_eq!(code(&refused), "ACC_LIM_SOURCE_CIRCUIT_OPEN");
    assert_eq!(watch.reached().len(), 2);
    let source = isolation_support::lake::DATA_SOURCE.to_owned();
    assert_eq!(watch.circuits(), [(source.clone(), true)]);

    std::fs::rename(&away, &lake).unwrap();
    thread::sleep(Duration::from_millis(1_100));
    assert_eq!(ask(&replica, reader, 4).status, 200);
    assert_eq!(watch.circuits(), [(source.clone(), true), (source, false)]);
    assert_eq!(ask(&replica, reader, 4).status, 200);
    assert_eq!(watch.reached().len(), 3);
}

/// A live table of a `DuckDB` file, whose one metric counts its rows.
const COUNTED: Fixture = Fixture {
    name: "counted",
    relations: &[Relation {
        name: "public.visits",
        columns: &[("visit_id", "INTEGER")],
        published: Published::LiveFile,
    }],
    ..ISOLATION
};

// Covers: behavior/limits/circuit-breaker.md#9
#[test]
fn lim_9_1a_a_query_that_only_counts_the_rows_of_a_live_table_takes_a_place_of_its_source() {
    let mut settings = settings(&["screen", "agents"], LONG_WAIT);
    let source = isolation_support::lake::DATA_SOURCE.to_owned();
    settings.sources.insert(source, NonZeroU64::new(1));
    let Some((replica, watch)) = replica_over("lanes-counted", &settings, &COUNTED) else {
        return;
    };
    let reader = &replica.profile("second-issuer-reader").fixture;
    let screen = partner_token_of(reader, "browser");
    let agent = partner_token_of(reader, AGENT_CLIENT);
    let body = question("visit_count", "json", "");
    let count = |token: &str| {
        let answer = replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body));
        let answer = watch.expected(answer);
        assert_eq!(answer.status, 200, "{}", answer.text());
    };
    watch.close(Some("screen"));
    thread::scope(|scope| {
        let first = scope.spawn(|| count(&screen));
        watch.until_reached(1);
        // Its own lane has a free process: only the source holds it back.
        let second = scope.spawn(|| count(&agent));
        watch.until_queued("agents", 1);
        assert_eq!(watch.reached(), ["screen"]);
        watch.close(None);
        first.join().unwrap();
        second.join().unwrap();
    });
    assert_eq!(watch.reached(), ["screen", "agents"]);
}

// Covers: behavior/limits/circuit-breaker.md#10
#[test]
fn lim_9_4_a_relation_the_publication_has_no_table_for_never_opens_the_circuit_breaker() {
    const RELATIONS: [Relation; 2] = [
        ISOLATION.relations[0],
        Relation {
            published: Published::Absent,
            ..ISOLATION.relations[1]
        },
    ];
    let fixture = Fixture {
        relations: &RELATIONS,
        ..ISOLATION
    };
    let settings = settings(&["screen"], LONG_WAIT);
    let Some((replica, watch)) = replica_over("lanes-absent", &settings, &fixture) else {
        return;
    };
    let scopes = ["accipiter:query"];
    let roles = ["analyst", "stock_keeper"];
    let keeper = replica.token_with_roles("keeper-1", &scopes, &roles, "NORTH");
    let body = question("total_quantity", "json", "");
    for _ in 0..10 {
        let answer = replica.send(&Call::new("POST", "/v1/query", Some(&keeper)).with_body(&body));
        assert_eq!(code(&answer), "ACC_EXD_SOURCE_UNAVAILABLE");
    }
    assert_eq!(watch.reached().len(), 10);
    assert_eq!(ask(&replica, &keeper, 1).status, 200);
    assert_eq!(watch.circuits(), []);
}
