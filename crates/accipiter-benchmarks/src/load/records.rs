//! The records of the requests in the audit log, read through the API as an auditor does
//! (AUD-8.1a), and the verification of their receipts (RCP-6.2a).

use std::collections::BTreeMap;
use std::time::Duration;

use accipiter_ports::{Clock as _, SystemClock, UtcTimestamp};
use serde_json::{Value, json};

use super::LoadError;
use super::exchange::{Call, text_at};
use super::issuer::LocalIssuer;
use super::replica::Replica;
use super::traffic::Happened;

/// The records of one page (AUD-8.1a).
const PAGE: u64 = 500;

/// How far the range of the search goes on each side of now: the test takes less.
const AROUND: i128 = 3_600_000_000_000;

/// The readings of the log until every request that started has its end record.
const READINGS: usize = 30;

/// What the audit log says of one request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The number of its start record in the chain.
    pub start: Option<u64>,
    /// The number of its end record.
    pub end: Option<u64>,
    /// Its lane.
    pub lane: String,
    /// The subject of its user.
    pub subject: String,
    /// The outcome that its end record states.
    pub status: String,
    /// The receipt that its end record names.
    pub receipt_id: Option<String>,
}

/// The records of the requests, by request identifier.
pub type Records = BTreeMap<String, Recorded>;

/// The records of every request to `replica`, once each one that started has ended.
///
/// # Errors
///
/// [`LoadError`] when the audit log cannot be read.
pub fn read(replica: &Replica, issuer: &LocalIssuer) -> Result<Records, LoadError> {
    let token = replica.person(issuer, "auditor", "accipiter:audit");
    let mut records = read_once(replica, &token)?;
    for _ in 1..READINGS {
        let mut requests = records.values();
        if requests.all(|request| request.start.is_none() || request.end.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
        records = read_once(replica, &token)?;
    }
    Ok(records)
}

fn read_once(replica: &Replica, token: &str) -> Result<Records, LoadError> {
    let now = SystemClock::new().now_utc().unix_nanoseconds();
    let instant = |at| UtcTimestamp::from_unix_nanoseconds(at).rfc3339_microseconds();
    let mut search = json!({
        "from": instant(now - AROUND), "to": instant(now + AROUND),
        "kind": "request", "limit": PAGE,
    });
    let mut records = Records::new();
    loop {
        let answer = replica.send(&Call {
            method: "POST",
            path: "/v1/audit/search",
            token,
            body: Some(&search.to_string()),
        })?;
        let page = answer.json();
        let found = page.get("records").and_then(Value::as_array);
        for record in found.ok_or_else(|| LoadError::new("search the audit log", &page))? {
            add(&mut records, record);
        }
        let Some(cursor) = text_at(&page, "/next_cursor") else {
            return Ok(records);
        };
        if let Some(members) = search.as_object_mut() {
            members.insert("cursor".to_owned(), json!(cursor));
        }
    }
}

/// Adds what `record` says of its request to `records`.
fn add(records: &mut Records, record: &Value) {
    let text = |place| text_at(record, place).unwrap_or_default().to_owned();
    let number = record.get("seq").and_then(Value::as_u64);
    let request = records.entry(text("/request_id")).or_default();
    request.lane = text("/lane");
    request.subject = text("/identity/subject");
    if text("/phase") == "start" {
        request.start = number;
    } else {
        request.end = number;
        request.status = text("/outcome/status");
        request.receipt_id = text_at(record, "/outcome/receipt_id").map(str::to_owned);
    }
}

/// The identifier of the receipt of each request of `phases` whose receipt `replica` finds valid
/// and trustworthy, by request identifier.
///
/// # Errors
///
/// [`LoadError`] when the replica does not answer.
pub fn trusted_receipts(
    replica: &Replica,
    issuer: &LocalIssuer,
    phases: &[&Happened],
) -> Result<BTreeMap<String, String>, LoadError> {
    let token = replica.person(issuer, "auditor", "accipiter:query");
    let mut trusted = BTreeMap::new();
    for asked in phases.iter().flat_map(|phase| &phase.asked) {
        let Some(receipt) = &asked.receipt else {
            continue;
        };
        let body = json!({ "receipt": receipt }).to_string();
        let verdict = replica
            .send(&Call {
                method: "POST",
                path: "/v1/receipts/verify",
                token: &token,
                body: Some(&body),
            })?
            .json();
        let says = |member: &str| verdict.get(member).and_then(Value::as_bool) == Some(true);
        if says("valid")
            && says("trustworthy")
            && let Some(id) = text_at(&verdict, "/receipt_id")
        {
            trusted.insert(asked.request_id.clone(), id.to_owned());
        }
    }
    Ok(trusted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tst_2_10a_the_two_records_of_a_request_are_read_together() {
        let record = |phase: &str, seq: u64, outcome: Value| {
            json!({"request_id": "r", "phase": phase, "seq": seq, "lane": "screen",
                   "identity": {"subject": "person-1"}, "outcome": outcome})
        };
        let mut records = Records::new();
        add(&mut records, &record("start", 4, Value::Null));
        let end = json!({"status": "ok", "receipt_id": "c"});
        add(&mut records, &record("end", 9, end));
        let expected = Recorded {
            start: Some(4),
            end: Some(9),
            lane: "screen".to_owned(),
            subject: "person-1".to_owned(),
            status: "ok".to_owned(),
            receipt_id: Some("c".to_owned()),
        };
        assert_eq!(records, Records::from([("r".to_owned(), expected)]));
    }
}
