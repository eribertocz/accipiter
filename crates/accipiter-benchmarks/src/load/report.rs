//! The report of the load test (TST-2.10a): the percentiles of each lane, with and without load,
//! which fail nothing, and the findings, which do.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use serde_json::{Value, json};

use super::records::{Recorded, Records};
use super::traffic::{Asked, Happened, Phase, Sender, TURNS_OF_PROCESSES};
use super::turns::{Served, Wait, longest, waits};
use super::watch::Seen;

/// The errors that the limits give to a request that waits its turn or asks too much (LIM-4,
/// LIM-5, LIM-10).
const LIMITS: [&str; 6] = [
    "ACC_LIM_CONCURRENCY",
    "ACC_LIM_OVERLOADED",
    "ACC_LIM_QUEUE_FULL",
    "ACC_LIM_QUEUE_TIMEOUT",
    "ACC_LIM_QUOTA",
    "ACC_LIM_RATE",
];

/// Something the rules forbid that the load test saw: what it is, always in the same words, and
/// the detail of this run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// What it is.
    pub finding: &'static str,
    /// What this run saw.
    pub detail: String,
}

/// The times of the requests of one kind in one phase.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Times {
    phase: Phase,
    sender: Sender,
    requests: usize,
    p50: Duration,
    p99: Duration,
}

/// The result of the load test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    times: Vec<Times>,
    wait: Option<Wait>,
    /// What the rules forbid. The test passes without any.
    pub findings: Vec<Finding>,
}

impl Report {
    /// The report of the phases `alone` and `loaded`, whose audit log holds `records` and whose
    /// receipts that can be trusted are `receipts`, by request identifier.
    #[must_use]
    pub fn new(
        alone: &Happened,
        loaded: &Happened,
        records: &Records,
        receipts: &BTreeMap<String, String>,
    ) -> Self {
        let phases = [(Phase::Alone, alone), (Phase::Loaded, loaded)];
        let senders = [Sender::Person, Sender::Hurried, Sender::Assistant];
        let times = phases
            .iter()
            .flat_map(|(phase, happened)| {
                let of = |sender| times(*phase, sender, &happened.asked);
                senders.iter().filter_map(move |sender| of(*sender))
            })
            .collect();
        let waits = waits(&served(&loaded.asked, records));
        let wait = longest(&waits).cloned();
        let seen: Vec<&Seen> = alone.seen.iter().chain(&loaded.seen).collect();
        let asked: Vec<&Asked> = alone.asked.iter().chain(&loaded.asked).collect();
        let findings = [
            other_lane(&seen, &asked, records),
            too_long(wait.as_ref()),
            other_errors(&asked),
            without_records(&asked, records),
            without_receipt(&asked, records, receipts),
        ];
        Self {
            times,
            wait,
            findings: findings.into_iter().flatten().collect(),
        }
    }

    /// The report as JSON, for the artifact of the run, its log and its issues.
    #[must_use]
    pub fn json(&self) -> Value {
        let times = self.times.iter().map(|times| {
            json!({
                "lane": times.sender.lane(),
                "senders": name(times.sender),
                "with_load": times.phase == Phase::Loaded,
                "requests": times.requests,
                "p50_ms": milliseconds(times.p50),
                "p99_ms": milliseconds(times.p99),
            })
        });
        let wait = self.wait.as_ref().map(|wait| {
            json!({"turns": wait.turns, "users": wait.users,
                   "allowed": wait.users + TURNS_OF_PROCESSES})
        });
        let findings = self
            .findings
            .iter()
            .map(|finding| json!({"finding": finding.finding, "detail": finding.detail}));
        json!({
            "times": times.collect::<Vec<_>>(),
            "longest_wait": wait,
            "findings": findings.collect::<Vec<_>>(),
        })
    }

    /// The report for people.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = "lane, who asks, load, requests, p50 and p99 (ms)\n".to_owned();
        for times in &self.times {
            let load = if times.phase == Phase::Loaded {
                "with load"
            } else {
                "without load"
            };
            // Writing to a string never fails.
            let _ = writeln!(
                text,
                "{}, {}, {load}: {} requests, p50 {:.1}, p99 {:.1}",
                times.sender.lane(),
                name(times.sender),
                times.requests,
                milliseconds(times.p50),
                milliseconds(times.p99)
            );
        }
        if let Some(wait) = &self.wait {
            let allowed = wait.users + TURNS_OF_PROCESSES;
            let _ = writeln!(text, "longest wait: {} turns of {allowed}", wait.turns);
        }
        for finding in &self.findings {
            let _ = writeln!(text, "FAIL {}: {}", finding.finding, finding.detail);
        }
        text
    }
}

/// The name of the senders in the report.
const fn name(sender: Sender) -> &'static str {
    match sender {
        Sender::Person => "people one by one",
        Sender::Hurried => "one user with a hundred at once",
        Sender::Assistant => "assistants",
    }
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1_000.0
}

/// The times of the requests of `sender` among `asked`, of which there may be none.
fn times(phase: Phase, sender: Sender, asked: &[Asked]) -> Option<Times> {
    let own = asked.iter().filter(|request| request.sender == sender);
    let mut took: Vec<Duration> = own.map(|request| request.took).collect();
    took.sort_unstable();
    let at = |hundredths: usize| took.get(took.len() * hundredths / 100).copied();
    Some(Times {
        phase,
        sender,
        requests: took.len(),
        p50: at(50)?,
        p99: at(99)?,
    })
}

/// The requests of `screen` among `asked` that ran, as the audit log numbers them.
fn served(asked: &[Asked], records: &Records) -> Vec<Served> {
    let of_screen = asked
        .iter()
        .filter(|request| request.sender.lane() == Sender::Person.lane() && request.status == 200);
    let recorded = of_screen.filter_map(|request| records.get(&request.request_id));
    let served = recorded.filter_map(|record| {
        Some(Served {
            user: record.subject.clone(),
            start: record.start?,
            end: record.end?,
        })
    });
    served.collect()
}

/// The finding `finding` when `details` holds something: how many, and the first.
fn found(finding: &'static str, details: &[String]) -> Option<Finding> {
    let first = details.first()?;
    let detail = format!("{} of them; the first: {first}", details.len());
    Some(Finding { finding, detail })
}

/// A request that waited while a process of its lane was free, or that ran in another lane.
fn other_lane(seen: &[&Seen], asked: &[&Asked], records: &Records) -> Option<Finding> {
    let mut details: Vec<String> = seen
        .iter()
        .filter(|lane| lane.waits_for_nothing())
        .map(|lane| format!("{lane:?}"))
        .collect();
    details.extend(asked.iter().filter_map(|request| {
        let recorded = records.get(&request.request_id)?;
        let right = recorded.lane == request.sender.lane();
        (!right).then(|| format!("{} ran in {}", request.request_id, recorded.lane))
    }));
    found(
        "a request waited for a process of another lane (LIM-2.5)",
        &details,
    )
}

fn too_long(wait: Option<&Wait>) -> Option<Finding> {
    let wait = wait.filter(|wait| wait.turns > wait.users + TURNS_OF_PROCESSES)?;
    Some(Finding {
        finding: "a user waited more turns than the ring allows (LIM-5.3)",
        detail: format!(
            "{} waited {} turns while {} users waited",
            wait.user, wait.turns, wait.users
        ),
    })
}

fn other_errors(asked: &[&Asked]) -> Option<Finding> {
    let wrong = asked.iter().filter(|request| {
        let limited = request
            .code
            .as_deref()
            .is_some_and(|code| LIMITS.contains(&code));
        request.status != 200 && !limited
    });
    let details: Vec<String> = wrong
        .map(|request| {
            let code = request.code.as_deref().unwrap_or("no code");
            format!("{} answered {} {code}", request.request_id, request.status)
        })
        .collect();
    found(
        "an error that is not one of the limits (TST-2.10a)",
        &details,
    )
}

fn without_records(asked: &[&Asked], records: &Records) -> Option<Finding> {
    let complete = |request: &Asked, record: &Recorded| {
        let answered = request.status == 200;
        record.end.is_some()
            && (!answered || record.start.is_some())
            && (record.status == "ok") == answered
    };
    let wrong = asked.iter().filter(|request| {
        let record = records.get(&request.request_id);
        !record.is_some_and(|record| complete(request, record))
    });
    let details: Vec<String> = wrong
        .map(|request| {
            let record = records.get(&request.request_id);
            format!("{}: {record:?}", request.request_id)
        })
        .collect();
    found("a request without its records (REC-1.5)", &details)
}

fn without_receipt(
    asked: &[&Asked],
    records: &Records,
    receipts: &BTreeMap<String, String>,
) -> Option<Finding> {
    let answered = asked.iter().filter(|request| request.status == 200);
    let wrong = answered.filter(|request| {
        let record = records.get(&request.request_id);
        let named = record.and_then(|record| record.receipt_id.as_ref());
        named.is_none() || named != receipts.get(&request.request_id)
    });
    let details: Vec<String> = wrong.map(|request| request.request_id.clone()).collect();
    found("a request without its receipt (REC-1.5)", &details)
}

#[cfg(test)]
mod tests;
