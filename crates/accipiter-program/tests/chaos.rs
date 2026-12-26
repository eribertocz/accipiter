//! The injected failures (TST-2.11): one part of a loaded replica stops at a time, and Accipiter
//! reacts as the rule of that part states. The real program runs over real worker processes and
//! local places. No answer in the whole test holds another total than the right one.
//!
//! They are the scheduled check `chaos` (CIN-2.3), `just chaos`, which runs on Linux: each failure
//! takes up to a minute (CIN-1.2). The program is stopped and its processes are found with the
//! tools of Unix.

#![cfg(test)]
#![cfg(unix)]

mod chaos_support;
mod common;
mod discover_support;
mod isolation_support;
mod session_pin_support;

use std::collections::BTreeMap;
use std::process::Command;
use std::time::Duration;

use chaos_support::load::Load;
use chaos_support::{Outcome, Site, WORKERS, until};
use common::issuer::LocalIssuer;
use common::served::Served;
use isolation_support::exchanges::Call;
use isolation_support::question;

/// The outcome of a request refused with `code`.
fn refused(code: &str) -> Outcome {
    Outcome::Refused(code.to_owned())
}

/// Every outcome of `outcomes` is one of `allowed`.
fn assert_only(outcomes: &BTreeMap<Outcome, usize>, allowed: &[Outcome]) {
    let other = outcomes.keys().find(|outcome| !allowed.contains(outcome));
    assert_eq!(other, None, "{outcomes:?}");
}

/// The worker processes of `served`.
fn workers(served: &Served) -> Vec<String> {
    let found = Command::new("pgrep")
        .args(["-P", &served.id().to_string(), "accipiter-work"])
        .output()
        .unwrap();
    let found = String::from_utf8(found.stdout).unwrap();
    found.lines().map(str::to_owned).collect()
}

/// Ends the process `id` at once, as a crash does.
fn kill(id: &str) {
    let status = Command::new("kill").args(["-KILL", id]).status().unwrap();
    assert!(status.success());
}

#[test]
#[ignore = "the scheduled check `chaos` runs it (CIN-1.2, CIN-2.3)"]
fn exd_1_5_a_lost_worker_process_fails_its_query_alone_and_is_replaced() {
    let Some(site) = Site::new("chaos-worker", "") else {
        return;
    };
    let served = site.start();
    let load = Load::start(&site);
    let before = workers(&served);
    assert_eq!(before.len(), WORKERS);
    load.take();
    kill(&before[0]);
    let lost = refused("ACC_EXD_WORKER_LOST");
    let mut outcomes = load.until(&lost);
    until("another process takes its place", || {
        let now = workers(&served);
        now.len() == WORKERS && !now.contains(&before[0])
    });
    load.until_served();
    outcomes.remove(&Outcome::Served);
    assert_eq!(outcomes, BTreeMap::from([(lost, 1)]), "nothing else fails");
    load.end();
    assert_eq!(site.verified()["status"], "intact");
    assert_eq!(served.stop().status, Some(0));
    site.metrics.until_alarm("worker_lost");
}

#[test]
#[ignore = "the scheduled check `chaos` runs it (CIN-1.2, CIN-2.3)"]
fn aud_1_2_without_the_audit_log_nothing_is_served_until_it_is_back() {
    let Some(site) = Site::new("chaos-audit", "") else {
        return;
    };
    let _served = site.start();
    let load = Load::start(&site);
    assert_eq!(site.ready(), 200);
    let unavailable = refused("ACC_AUD_UNAVAILABLE");
    // The audit log is a part of the durable place, where a request reads the active model before
    // it writes its start record: without the whole place that read fails first (OPS-2).
    let storage = refused("ACC_OPS_STORAGE_UNAVAILABLE");
    for (place, reaction) in [("durable/audit", unavailable), ("durable", storage)] {
        let interrupted = site.interrupt(place);
        load.until(&reaction);
        until("it is not ready", || site.ready() == 503);
        load.forget();
        std::thread::sleep(Duration::from_secs(3));
        assert_only(&load.take(), &[reaction]);
        interrupted.restore();
        load.until_served();
        until("it is ready", || site.ready() == 200);
    }
    load.end();
    assert_eq!(site.verified()["status"], "intact");
}

#[test]
#[ignore = "the scheduled check `chaos` runs it (CIN-1.2, CIN-2.3)"]
fn aud_7_4_without_the_seals_place_it_serves_until_the_longest_delay() {
    let Some(mut site) = Site::new("chaos-seals", "") else {
        return;
    };
    let delays = "[audit]\nseal_interval_seconds = 1\nseal_max_delay_seconds = 20\n";
    site.installation.change("[audit]\n", delays);
    let served = site.start();
    let load = Load::start(&site);
    let interrupted = site.interrupt("seals");
    load.take();
    let unavailable = refused("ACC_AUD_UNAVAILABLE");
    let outcomes = load.until(&unavailable);
    let without = outcomes.get(&Outcome::Served).copied();
    assert!(without > Some(0), "it goes on at first: {outcomes:?}");
    assert_only(&outcomes, &[Outcome::Served, unavailable]);
    interrupted.restore();
    load.until_served();
    load.end();
    assert_eq!(site.verified()["status"], "intact");
    assert_eq!(served.stop().status, Some(0));
    site.metrics.until_alarm("audit_seal_delayed");
}

#[test]
#[ignore = "the scheduled check `chaos` runs it (CIN-1.2, CIN-2.3)"]
fn lim_9_2_a_data_store_that_is_down_opens_its_circuit_breaker_until_it_is_back() {
    let Some(site) = Site::new("chaos-store", "") else {
        return;
    };
    let served = site.start();
    let load = Load::start(&site);
    load.take();
    let interrupted = site.stop_store();
    let unavailable = refused("ACC_EXD_SOURCE_UNAVAILABLE");
    let open = refused("ACC_LIM_SOURCE_CIRCUIT_OPEN");
    let outcomes = load.until(&open);
    assert!(outcomes.contains_key(&unavailable), "{outcomes:?}");
    assert_only(
        &outcomes,
        &[Outcome::Served, unavailable.clone(), open.clone()],
    );
    load.forget();
    std::thread::sleep(Duration::from_secs(3));
    assert_only(&load.take(), &[unavailable, open]);
    assert_eq!(site.ready(), 200);
    interrupted.restore();
    load.until_served();
    load.end();
    assert_eq!(served.stop().status, Some(0));
    site.metrics.until_alarm("source_circuit_open");
}

#[test]
#[ignore = "the scheduled check `chaos` runs it (CIN-1.2, CIN-2.3)"]
fn lim_4_5_without_the_work_storage_it_serves_and_keeps_the_quota() {
    let quota = "[[limits.overrides]]\nissuer = \"dev\"\nsubject = \"thrifty\"\n\
                 daily_quota_seconds = 1\n";
    let Some(site) = Site::new("chaos-work", quota) else {
        return;
    };
    let _served = site.start();
    let load = Load::start(&site);
    let interrupted = site.interrupt("work");
    load.take();
    let thrifty = site.token("thrifty", &["accipiter:query"]);
    let mut number = 0;
    until("the quota of one second is spent", || {
        number += 1;
        let outcome = site.ask(&thrifty, 900_000_000 + number);
        assert!(
            [Outcome::Served, refused("ACC_LIM_QUOTA")].contains(&outcome),
            "{outcome:?}"
        );
        outcome != Outcome::Served
    });
    assert!(number > 1, "it was served before");
    assert_only(&load.take(), &[Outcome::Served]);
    interrupted.restore();
    load.until_served();
    load.end();
}

#[test]
#[ignore = "the scheduled check `chaos` runs it (CIN-1.2, CIN-2.3)"]
fn idn_4_2_an_issuer_that_is_down_stops_nobody_whose_key_is_known() {
    let Some(mut site) = Site::new("chaos-issuer", "") else {
        return;
    };
    let issuer = LocalIssuer::start();
    site.on_one_computer(LocalIssuer::start(), &issuer);
    issuer.set_down(true);
    let _served = site.start();
    let load = Load::start(&site);
    let token = issuer.token(&site.resource(), "accipiter:query");
    let asked = || site.send(&Call::new("GET", "/v1/capabilities", Some(&token)));
    let unknown = asked();
    assert_eq!(unknown.status, 401, "{}", unknown.text());
    assert_eq!(unknown.json()["code"], "ACC_IDN_TOKEN_INVALID");
    until("the audit log says why", || {
        site.rejected("ACC_IDN_KEYS_UNAVAILABLE") > 0
    });
    issuer.set_down(false);
    // Seldom: too many failures from one address refuse every request from it (IDN-11.7).
    until("its keys are read", || {
        std::thread::sleep(Duration::from_secs(3));
        asked().status == 200
    });
    issuer.set_down(true);
    for _ in 0..20 {
        assert_eq!(asked().status, 200, "its key is known");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_only(&load.take(), &[Outcome::Served]);
    load.end();
}

#[test]
#[ignore = "the scheduled check `chaos` runs it (CIN-1.2, CIN-2.3)"]
fn tst_2_11_aud_6_4_a_lost_replica_starts_again_over_what_it_left() {
    let Some(mut site) = Site::new("chaos-replica", "") else {
        return;
    };
    // The tokens of an issuer apart from the replica are valid for the next one too.
    site.on_one_computer(LocalIssuer::start(), &LocalIssuer::start());
    let served = site.start();
    let load = Load::start(&site);
    let token = site.token("user-of-a-session", &["accipiter:query"]);
    let open = Call::new("POST", "/v1/sessions", Some(&token)).with_body("{}");
    let opened = site.send(&open);
    assert!((200..300).contains(&opened.status), "{}", opened.text());
    let ticket = opened.json()["ticket"].as_str().unwrap().to_owned();
    let chain = chain_of(&site);
    kill(&served.id().to_string());
    load.until(&Outcome::Lost);
    drop(served);
    // The places of the replica that was lost are free: another one starts over them (OPS-2.8).
    let _again = Served::start(&site.installation);
    load.until_served();
    load.end();
    let body = question("total_amount", "json", "");
    let ask = Call::new("POST", "/v1/query", Some(&token)).with_body(&body);
    let answer = site.send(&ask.with_ticket(&ticket));
    assert_eq!(answer.status, 200, "the session goes on: {}", answer.text());
    assert_ne!(chain_of(&site), chain);
    let verified = site.verified();
    assert_eq!(verified["status"], "intact", "{verified}");
    let open = verified["open_chains"].as_array().unwrap();
    assert!(open.contains(&chain.into()), "{verified}");
}

/// The audit chain of the replica of `site`.
fn chain_of(site: &Site) -> String {
    let token = site.token("operator", &["accipiter:operate"]);
    let status = site.send(&Call::new("GET", "/v1/admin/status", Some(&token)));
    status.json()["chain_id"].as_str().unwrap().to_owned()
}
