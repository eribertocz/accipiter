//! The daily quota end to end (LIM-4.4, LIM-4.4a, LIM-11.1): the time of real worker processes,
//! what the replicas share in the work place, and what the door answers.

#![cfg(test)]

mod common;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use accipiter_executor_duckdb::{ExtensionRoot, PoolExecutor, WorkerPool};
use accipiter_limits::{DailyQuota, Limits, QuotaSharing};
use accipiter_ports::{Clock as _, IssuerId, Lane, Subject, SystemClock, UtcDay, UtcTimestamp};
use accipiter_storage::OwnerDigestKey;
use accipiter_storage::places::WorkPlace;
use common::installation::Installation;
use common::restrict;
use common::served::Served;
use isolation_support::exchanges::{Answer, Call};
use isolation_support::lake::ISOLATION;
use isolation_support::{Clients, Lanes, Replica, data_sources, declaration, question};
use lanes_support::{Watch, settings};
use serde_json::{Value, json};
use session_pin_support::{Directories, NoKeys, block_on};

/// The owner digest key of the replicas of these tests.
const OWNER_KEY: [u8; 32] = [0x55; 32];

/// The name of the object of another replica.
const OTHER: &str = "another-replica";

/// The owner digest of `subject` of `issuer`.
fn digest(issuer: &str, subject: &str) -> String {
    OwnerDigestKey::new(&OWNER_KEY).digest(
        &IssuerId::new(issuer.to_owned()).unwrap(),
        &Subject::new(subject.to_owned()).unwrap(),
    )
}

/// The days that La Paz, 4 hours behind UTC, may be in during a test: today and the next.
fn days() -> [String; 2] {
    let four_hours = 4 * 3_600 * 1_000_000_000;
    let there = SystemClock::new().now_utc().unix_nanoseconds() - four_hours;
    let today = UtcDay::of(UtcTimestamp::from_unix_nanoseconds(there));
    [today, today.plus(1)].map(UtcDay::text)
}

/// Writes in the work place `work`, a directory, what another replica counted today: `content`.
fn write_other(work: &Path, content: &str) {
    for day in days() {
        let mut directory = work.to_path_buf();
        for name in ["limits", "quota", &day] {
            directory.push(name);
            fs::create_dir_all(&directory).unwrap();
            restrict(&directory, 0o700);
        }
        let file = directory.join(format!("{OTHER}.json"));
        fs::write(&file, content).unwrap();
        restrict(&file, 0o600);
    }
}

/// The content of the objects of `replica` in the work place `work`.
fn written_by(replica: &str, work: &Path) -> Vec<String> {
    let folder = work.join("limits/quota");
    let file = |day: String| folder.join(day).join(format!("{replica}.json"));
    let read = days()
        .into_iter()
        .filter_map(|day| fs::read_to_string(file(day)).ok());
    read.collect()
}

/// A replica whose lane `screen` has a quota of `seconds` a day, and what shares its counts under
/// the name `test`; `None` when an upstream input is absent outside CI.
fn replica(test: &str, seconds: u64) -> Option<(Replica, QuotaSharing<&'static WorkPlace>)> {
    let clock = Arc::new(SystemClock::new());
    let digests = Arc::new(OwnerDigestKey::new(&OWNER_KEY));
    let quota = DailyQuota::new(
        "America/La_Paz",
        digests,
        clock.clone(),
        Arc::new(|_: &str| {}),
    );
    let quota = Arc::new(quota);
    let mut settings = settings(&["screen"], Duration::from_secs(60));
    settings.lanes[0].1.daily_quota_seconds = NonZeroU64::new(seconds);
    let lanes = |program: PathBuf, root: &Path| {
        let screen = Lane::new("screen".to_owned());
        let extensions = ExtensionRoot::default();
        let declared = declaration(program, root);
        let pool = WorkerPool::start_in(
            screen.clone(),
            declared,
            &Directories,
            &extensions,
            clock.clone(),
        );
        let workers = PoolExecutor::new(Arc::new(pool.unwrap()), data_sources(), Arc::new(NoKeys));
        let limits = Limits::new(&settings, clock.clone(), Arc::new(Watch::default()));
        Lanes {
            limits: limits.with_quota(Arc::clone(&quota)),
            executors: vec![Arc::new(workers.of_lane(screen))],
        }
    };
    let replica = Replica::start_clients(test, &ISOLATION, Clients::default(), &lanes)?;
    let sharing = QuotaSharing::new(replica.places.work(), quota, test.to_owned());
    Some((replica, sharing))
}

fn ask(replica: &Replica, token: &str) -> Answer {
    let body = question("total_amount", "json", "");
    replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body))
}

fn capabilities(replica: &Replica, token: &str) -> Answer {
    replica.send(&Call::new("GET", "/v1/capabilities", Some(token)))
}

/// The subject of the profile `name`.
fn subject(replica: &Replica, name: &str) -> String {
    let fixture = &replica.profile(name).fixture;
    fixture["subject"].as_str().unwrap().to_owned()
}

// Covers: behavior/limits/lanes-and-fairness.md#31
#[test]
fn lim_4_4a_the_time_of_a_process_is_counted_stated_and_written_without_an_identity() {
    let Some((replica, sharing)) = replica("quota-counted", 3_600) else {
        return;
    };
    let work = replica.root.join("work");
    let token = &replica.profile("reader-north").token;
    let before = capabilities(&replica, token).json();
    assert_eq!(before["limits"]["daily_quota_seconds"], 3_600);
    let nothing = json!({
        "requests_last_minute": 0,
        "concurrent_requests": 0,
        "quota_seconds_used": 0,
    });
    assert_eq!(before["usage"], nothing);
    block_on(sharing.advance());
    assert_eq!(written_by("quota-counted", &work), [""; 0], "nothing ran");

    assert_eq!(ask(&replica, token).status, 200);
    block_on(sharing.advance());
    let written = written_by("quota-counted", &work);
    let [counted] = written.as_slice() else {
        panic!("one object, not {written:?}");
    };
    let counts: Value = serde_json::from_str(counted).unwrap();
    let users = counts["screen"].as_object().unwrap();
    let [(user, milliseconds)] = users.iter().collect::<Vec<_>>()[..] else {
        panic!("one user, not {counted}");
    };
    assert!(user.starts_with("k1:"), "{user}");
    assert!(milliseconds.as_u64().unwrap() > 0, "{counted}");
    let subject = subject(&replica, "reader-north");
    assert_eq!(*user, digest("dev", &subject));
    assert!(!counted.contains(&subject), "{counted}");

    // The same question comes from the cache: no process ran, and nothing is new to write.
    assert_eq!(ask(&replica, token).status, 200);
    block_on(sharing.advance());
    assert_eq!(written_by("quota-counted", &work), written);
    let after = capabilities(&replica, token).json();
    assert_eq!(after["usage"]["requests_last_minute"], 3);
}

// Covers: behavior/limits/basic.md#5
// Covers: behavior/limits/basic.md#16
#[test]
fn lim_4_4_what_another_replica_counted_exhausts_the_quota_of_its_user_alone() {
    let Some((replica, sharing)) = replica("quota-exhausted", 60) else {
        return;
    };
    let work = replica.root.join("work");
    let north = &replica.profile("reader-north").token;
    let south = &replica.profile("reader-south").token;
    assert_eq!(capabilities(&replica, north).status, 200);
    let user = digest("dev", &subject(&replica, "reader-north"));
    write_other(&work, &json!({"screen": {user: 60_000}}).to_string());
    block_on(sharing.advance());
    let refused = ask(&replica, north);
    assert_eq!(refused.status, 429, "{}", refused.text());
    let error = refused.json();
    assert_eq!(error["code"], "ACC_LIM_QUOTA");
    let seconds = error["retry_after_seconds"].as_u64().unwrap();
    assert!((1..=86_400).contains(&seconds), "{seconds}");
    let header = refused.header("retry-after").map(str::to_owned);
    assert_eq!(header, Some(seconds.to_string()));
    let stated = capabilities(&replica, north);
    assert_eq!(stated.status, 200, "{}", stated.text());
    assert_eq!(stated.json()["usage"]["quota_seconds_used"], 60);
    assert_eq!(ask(&replica, south).status, 200);
}

/// The answer of `served` to the capabilities asked by `subject`, with a development token.
fn capabilities_of(served: &Served, subject: &str) -> Value {
    let body = json!({ "subject": subject }).to_string();
    let answer = served.exchange(&format!(
        "POST /dev/token HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
    let token = body_of(&answer)["access_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let answer = served.exchange(&format!(
        "GET /v1/capabilities HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {token}\r\n\
         Connection: close\r\n\r\n"
    ));
    body_of(&answer)
}

fn body_of(answer: &str) -> Value {
    let (_, body) = answer.split_once("\r\n\r\n").unwrap();
    serde_json::from_str(body).unwrap_or_else(|_| panic!("{answer}"))
}

// Covers: behavior/limits/basic.md#11
#[test]
fn lim_4_4a_a_replica_knows_the_consumption_of_today_before_it_is_ready() {
    let mut installation = Installation::new("quota-start");
    let quota = "[limits.lanes.screen]\nworkers = 1\ndaily_quota_seconds = 60\n[storage]\n";
    installation.change("[storage]\n", quota);
    let used = json!({"screen": {digest("dev", "alice"): 60_000, digest("dev", "bob"): 1_999}});
    let work = installation.root().join("work");
    write_other(&work, &used.to_string());
    let served = Served::start(&installation);
    let stated = capabilities_of(&served, "alice");
    assert_eq!(stated["usage"]["quota_seconds_used"], 60);
    let stated = capabilities_of(&served, "bob");
    assert_eq!(stated["usage"]["quota_seconds_used"], 1);
    assert_eq!(stated["limits"]["daily_quota_seconds"], 60);
    let ended = served.stop();
    assert_eq!(ended.status, Some(0), "{}", ended.stderr);
    assert!(!ended.stderr.contains("alice"), "{}", ended.stderr);
}

#[test]
fn lim_4_4a_a_malformed_object_is_told_in_the_technical_log_and_stops_nothing() {
    let mut installation = Installation::new("quota-malformed");
    let quota = "[limits.lanes.screen]\nworkers = 1\ndaily_quota_seconds = 60\n[storage]\n";
    installation.change("[storage]\n", quota);
    write_other(&installation.root().join("work"), "{\"screen\":");
    let served = Served::start(&installation);
    let stated = capabilities_of(&served, "alice");
    assert_eq!(stated["usage"]["quota_seconds_used"], 0);
    let ended = served.stop();
    assert_eq!(ended.status, Some(0));
    let told = |line: &str| line.contains("malformed") && line.contains(OTHER);
    assert!(ended.stderr.lines().any(told), "{}", ended.stderr);
}
