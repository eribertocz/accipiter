//! Search, "my queries" and usage statistics over the records of the durable place (AUD-8.1a,
//! AUD-8.2a, AUD-8.5a). The sealed part is never returned (AUD-5.3).
//!
//! "My queries" and usage take the names of the metrics and dimensions of an end record from
//! `asked` of the start record with the same `request_id` in the same chain; when it is not
//! found (expired, AUD-9), the entry has no names.

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::RequestId;

use serde_json::{Map, Value};

use accipiter_ports::{
    AuditRange, AuditReadError, MinePage, MineRequest, PageRequest, SearchFilter, SearchPage,
    SearchRequest, SessionRequests, UsageCounts, UsageDays, UsageEntry,
};

use crate::cursor::{self, Position};
use crate::fields;
use crate::stored::StoredChain;

/// A record in the range, with its position in the order of AUD-8.1a.
struct Listed {
    position: Position,
    record: Map<String, Value>,
}

/// Every record of `chains` whose `time` is in `range`, without `sealed`, in the order of
/// AUD-8.1a.
fn listed(chains: &[StoredChain], range: &AuditRange) -> Vec<Listed> {
    let mut listed: Vec<Listed> = chains
        .iter()
        .flat_map(StoredChain::records)
        .filter_map(|record| {
            let position = Position {
                time: fields::time(record).filter(|time| range.contains(*time))?,
                chain_id: fields::chain_id(record)?.to_owned(),
                seq: fields::seq(record)?,
            };
            let mut record = record.clone();
            record.remove("sealed");
            Some(Listed { position, record })
        })
        .collect();
    listed.sort_by(|left, right| left.position.cmp(&right.position));
    listed
}

/// The records of a page and the cursor of the next one.
type Page = (Vec<Map<String, Value>>, Option<String>);

/// The page of `matching` after the cursor of `page`, and the cursor of the next page.
fn page(
    matching: Vec<Listed>,
    filter: &Map<String, Value>,
    page: &PageRequest,
) -> Result<Page, AuditReadError> {
    let after = page
        .cursor
        .as_deref()
        .map(|cursor| cursor::decode(cursor, filter))
        .transpose()?;
    let mut rest = matching
        .into_iter()
        .filter(|listed| after.as_ref().is_none_or(|after| listed.position > *after))
        .peekable();
    let mut records = Vec::new();
    let mut last = None;
    while records.len() < page.limit.get() {
        let Some(listed) = rest.next() else { break };
        last = Some(listed.position);
        records.push(listed.record);
    }
    let next_cursor = match (rest.peek(), last) {
        (Some(_), Some(last)) => Some(cursor::encode(filter, &last)?),
        _ => None,
    };
    Ok((records, next_cursor))
}

/// Whether `record` meets every filter of `filter` (AUD-8.1a).
fn matches(record: &Map<String, Value>, filter: &SearchFilter) -> bool {
    let text =
        |object: &str, name: &str| fields::nested(record, object, name).and_then(Value::as_str);
    let member = |name: &str| record.get(name).and_then(Value::as_str);
    let user = filter.user.as_ref().is_none_or(|user| {
        text("identity", "issuer_id") == Some(user.issuer_id.as_str())
            && text("identity", "subject") == Some(user.subject.as_str())
    });
    let kind = filter.kind.as_ref().is_none_or(|kind| {
        serde_json::to_value(kind)
            .ok()
            .as_ref()
            .and_then(Value::as_str)
            == member("kind")
    });
    let door = filter.door.as_ref().is_none_or(|door| {
        serde_json::to_value(door)
            .ok()
            .as_ref()
            .and_then(Value::as_str)
            == member("door")
    });
    let metric = filter
        .metric
        .as_ref()
        .is_none_or(|metric| names(record, "metrics").contains(metric.as_str()));
    let status = filter
        .status
        .is_none_or(|status| text("outcome", "status") == Some(status.text()));
    let code = filter
        .code
        .as_ref()
        .is_none_or(|code| text("outcome", "code") == Some(code.as_str()));
    user && kind && door && metric && status && code
}

/// The names of `asked.<list>` of `record`, once each.
fn names<'a>(record: &'a Map<String, Value>, list: &str) -> BTreeSet<&'a str> {
    asked_names(record.get("asked"), list)
}

/// The names of `<list>` of `asked`, once each.
fn asked_names<'a>(asked: Option<&'a Value>, list: &str) -> BTreeSet<&'a str> {
    asked
        .and_then(|asked| asked.get(list))
        .and_then(Value::as_array)
        .map_or_else(BTreeSet::new, |names| {
            names.iter().filter_map(Value::as_str).collect()
        })
}

/// The `asked` of each start record of kind `request`, by `chain_id` and `request_id`.
type StartAsked<'a> = BTreeMap<(&'a str, &'a str), &'a Value>;

fn start_asked(chains: &[StoredChain]) -> StartAsked<'_> {
    chains
        .iter()
        .flat_map(StoredChain::records)
        .filter(|record| {
            record.get("kind").and_then(Value::as_str) == Some("request")
                && record.get("phase").and_then(Value::as_str) == Some("start")
        })
        .filter_map(|record| {
            let request_id = record.get("request_id")?.as_str()?;
            Some((
                (fields::chain_id(record)?, request_id),
                record.get("asked")?,
            ))
        })
        .collect()
}

/// The `asked` of the start record of the end record `record` (decision of #402).
fn asked_of<'a>(starts: &StartAsked<'a>, record: &Map<String, Value>) -> Option<&'a Value> {
    let chain_id = fields::chain_id(record)?;
    let request_id = record.get("request_id")?.as_str()?;
    starts.get(&(chain_id, request_id)).copied()
}

/// A page of the records of `chains` that match `request` (AUD-8.1a).
pub(crate) fn search(
    chains: &[StoredChain],
    request: &SearchRequest,
) -> Result<SearchPage, AuditReadError> {
    let matching = listed(chains, &request.page.range)
        .into_iter()
        .filter(|listed| matches(&listed.record, &request.filter))
        .collect();
    let (records, next_cursor) = page(matching, &request.cursor_filter(), &request.page)?;
    Ok(SearchPage {
        records,
        next_cursor,
    })
}

/// A page of the end records of kind `request` of the user of `request`, with the members of
/// AUD-8.2a only.
pub(crate) fn mine(
    chains: &[StoredChain],
    request: &MineRequest,
) -> Result<MinePage, AuditReadError> {
    let filter = SearchFilter {
        user: Some(request.user.clone()),
        ..SearchFilter::default()
    };
    let matching = listed(chains, &request.page.range)
        .into_iter()
        .filter(|listed| fields::is_request_end(&listed.record) && matches(&listed.record, &filter))
        .collect();
    let (records, next_cursor) = page(matching, &request.cursor_filter(), &request.page)?;
    let starts = start_asked(chains);
    Ok(MinePage {
        queries: records
            .iter()
            .map(|record| query_entry(record, asked_of(&starts, record)))
            .collect(),
        next_cursor,
    })
}

/// The `request_id` of every start record of kind `request` of `chains` that carries the
/// session and the user of `requests`, once each and ascending (RCP-6.8a).
pub(crate) fn session_requests(
    chains: &[StoredChain],
    requests: &SessionRequests,
) -> BTreeSet<RequestId> {
    let filter = SearchFilter {
        user: Some(requests.user.clone()),
        ..SearchFilter::default()
    };
    chains
        .iter()
        .flat_map(StoredChain::records)
        .filter(|record| {
            fields::is_request_start(record)
                && record.get("session_id").and_then(Value::as_str)
                    == Some(requests.session_id.as_str())
                && matches(record, &filter)
        })
        .filter_map(fields::request_id)
        .collect()
}

/// The members of AUD-8.2a of an end record, its names from `asked` of its start record; a
/// member the record does not have is absent.
fn query_entry(record: &Map<String, Value>, asked: Option<&Value>) -> Map<String, Value> {
    let members: [(&str, Option<&Value>); 9] = [
        ("time", record.get("time")),
        ("session_id", record.get("session_id")),
        ("metrics", asked.and_then(|asked| asked.get("metrics"))),
        (
            "dimensions",
            asked.and_then(|asked| asked.get("dimensions")),
        ),
        ("status", fields::nested(record, "outcome", "status")),
        ("code", fields::nested(record, "outcome", "code")),
        ("rows", fields::nested(record, "outcome", "rows")),
        ("cache", fields::nested(record, "outcome", "cache")),
        (
            "receipt_id",
            fields::nested(record, "outcome", "receipt_id"),
        ),
    ];
    members
        .into_iter()
        .filter_map(|(name, value)| value.map(|value| (name.to_owned(), value.clone())))
        .collect()
}

/// The counts of one day, door and name: requests and errors.
type Counts = BTreeMap<(String, String, String), (u64, u64)>;

/// The usage statistics of the end records of kind `request` of `days` (AUD-8.5a).
pub(crate) fn usage(chains: &[StoredChain], days: &UsageDays) -> UsageCounts {
    let (mut metrics, mut dimensions) = (Counts::new(), Counts::new());
    let starts = start_asked(chains);
    for record in chains.iter().flat_map(StoredChain::records) {
        let Some(day) = fields::day(record).filter(|day| days.contains(*day)) else {
            continue;
        };
        if !fields::is_request_end(record) {
            continue;
        }
        let door = record
            .get("door")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let error =
            fields::nested(record, "outcome", "status").and_then(Value::as_str) == Some("error");
        for (list, counts) in [("metrics", &mut metrics), ("dimensions", &mut dimensions)] {
            for name in asked_names(asked_of(&starts, record), list) {
                let entry = counts
                    .entry((day.text(), door.to_owned(), name.to_owned()))
                    .or_default();
                entry.0 += 1;
                entry.1 += u64::from(error);
            }
        }
    }
    UsageCounts {
        metrics: entries(metrics),
        dimensions: entries(dimensions),
    }
}

fn entries(counts: Counts) -> Vec<UsageEntry> {
    counts
        .into_iter()
        .map(|((day, door, name), (requests, errors))| UsageEntry {
            day,
            door,
            name,
            requests,
            errors,
        })
        .collect()
}
