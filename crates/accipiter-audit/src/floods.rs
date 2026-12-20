//! Floods: the rejections by the brake of IDN-11.7 and by the per-minute limits, grouped in one
//! record per origin, code and UTC calendar minute, with their count (AUD-2.3). An attack
//! therefore cannot fill the audit log.
//!
//! The first rejection of a minute starts a task that waits, through the waits of the log, until
//! that minute ends and then writes the record of every minute that ended. At shutdown the minute
//! in progress is written before the final record (AUD-6.4). A record that the store does not
//! confirm keeps its count and is written with the next ones.

use std::collections::BTreeMap;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::runtime::Handle;

use accipiter_contracts::RequestId;
use accipiter_contracts::documents::audit_record::{AuditKind, Phase, Purpose};
use accipiter_ports::{
    AuditError, AuditWait, Clock, GroupedRejection, ObjectStore, RejectionOrigin,
    generate_request_id,
};

use crate::group::Body;
use crate::log::confirmed;
use crate::writer::{Joining, Writer};

/// The nanoseconds of one minute.
const MINUTE_NANOSECONDS: i128 = 60_000_000_000;

/// One record of floods: a UTC minute, an origin and a code (AUD-2.3).
type Key = (i128, RejectionOrigin, &'static str);

/// What a record of floods counts: the purpose of its first rejection and the number of them.
#[derive(Debug, Clone, Copy)]
struct Count {
    purpose: Purpose,
    rejections: u64,
}

/// The records of floods not yet written, and whether a task waits to write them.
#[derive(Debug, Default)]
pub(crate) struct Floods {
    pending: BTreeMap<Key, Count>,
    waiting: bool,
}

/// The UTC minute of the clock of `writer`, counted from 1970-01-01T00:00Z.
fn minute_now<S, C: Clock, W>(writer: &Writer<S, C, W>) -> i128 {
    writer
        .clock
        .now_utc()
        .unix_nanoseconds()
        .div_euclid(MINUTE_NANOSECONDS)
}

fn floods<S, C, W>(writer: &Writer<S, C, W>) -> MutexGuard<'_, Floods> {
    writer.floods.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts `rejection` in the record of its origin, code and minute, and starts the task that
/// writes it once the minute ends, if none waits (AUD-2.3).
pub(crate) fn count<S, C, W>(writer: &Arc<Writer<S, C, W>>, rejection: &GroupedRejection)
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
{
    let key = (minute_now(writer), rejection.origin.clone(), rejection.code);
    let start = {
        let mut floods = floods(writer);
        floods
            .pending
            .entry(key)
            .or_insert(Count {
                purpose: rejection.context.purpose,
                rejections: 0,
            })
            .rejections += 1;
        !std::mem::replace(&mut floods.waiting, true)
    };
    if start {
        if let Ok(runtime) = Handle::try_current() {
            drop(runtime.spawn(write_when_due(Arc::clone(writer))));
        } else {
            floods(writer).waiting = false;
        }
    }
}

/// Waits until the oldest pending minute ends, then writes every minute that ended, until none
/// is pending.
async fn write_when_due<S, C, W>(writer: Arc<Writer<S, C, W>>)
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
{
    loop {
        let oldest = {
            let mut floods = floods(&writer);
            let Some(((minute, _, _), _)) = floods.pending.first_key_value() else {
                floods.waiting = false;
                return;
            };
            *minute
        };
        let end = (oldest + 1) * MINUTE_NANOSECONDS;
        let remaining = end - writer.clock.now_utc().unix_nanoseconds();
        if remaining > 0 {
            let nanoseconds = u64::try_from(remaining).unwrap_or(u64::MAX);
            writer.wait.wait(Duration::from_nanos(nanoseconds)).await;
        }
        let ended = minute_now(&writer);
        write_minutes(&writer, |minute| minute < ended).await;
    }
}

/// Writes every pending record, the minute in progress included, before the final record of the
/// chain (AUD-2.3, AUD-6.4).
pub(crate) async fn write_all<S, C, W>(writer: &Arc<Writer<S, C, W>>)
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
{
    write_minutes(writer, |_| true).await;
}

/// Writes the pending records of the minutes `due` selects, in order. A record the store does
/// not confirm keeps its count, added to any counted since.
async fn write_minutes<S, C, W>(writer: &Arc<Writer<S, C, W>>, due: impl Fn(i128) -> bool)
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
{
    let taken: Vec<(Key, Count)> = {
        let mut floods = floods(writer);
        let keys: Vec<Key> = floods
            .pending
            .keys()
            .filter(|(minute, _, _)| due(*minute))
            .cloned()
            .collect();
        keys.into_iter()
            .filter_map(|key| floods.pending.remove_entry(&key))
            .collect()
    };
    for (key, count) in taken {
        let request_id =
            generate_request_id(&writer.clock, writer.keys.sealing.randomness.as_ref())
                .map_err(|_| AuditError::Internal);
        let written = match request_id.and_then(|id| grouped_body(&key, count, &id)) {
            Ok(body) => confirmed(writer, Some(Body::clear(body)), Joining::Open).await,
            Err(error) => Err(error),
        };
        if written.is_err() {
            let mut floods = floods(writer);
            let kept = floods.pending.entry(key).or_insert(Count {
                purpose: count.purpose,
                rejections: 0,
            });
            kept.rejections = kept.rejections.saturating_add(count.rejections);
        }
    }
}

/// The record of `count` rejections of `key`: a `request` end record with the purpose the door
/// gave, `outcome.status = "error"`, the exact code, `outcome.count`, `asked.origin`, and its own
/// `request_id`, drawn as for a request: it names the grouped record, not one of the rejected
/// requests (AUD-2.3).
fn grouped_body(
    key: &Key,
    count: Count,
    request_id: &RequestId,
) -> Result<Map<String, Value>, AuditError> {
    let (_, origin, code) = key;
    let value = |item: Result<Value, serde_json::Error>| item.map_err(|_| AuditError::Internal);
    let mut body = Map::new();
    body.insert(
        "kind".to_owned(),
        value(serde_json::to_value(AuditKind::Request))?,
    );
    body.insert("phase".to_owned(), value(serde_json::to_value(Phase::End))?);
    body.insert(
        "purpose".to_owned(),
        value(serde_json::to_value(count.purpose))?,
    );
    body.insert("request_id".to_owned(), json!(request_id.to_string()));
    body.insert("asked".to_owned(), json!({ "origin": origin.as_str() }));
    body.insert(
        "outcome".to_owned(),
        json!({ "status": "error", "code": code, "count": count.rejections }),
    );
    Ok(body)
}
