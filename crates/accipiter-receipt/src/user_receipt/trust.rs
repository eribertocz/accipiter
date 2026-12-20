//! What a receipt states about the data it was computed from: the hash of the versions read,
//! the warnings, the trust status, the freshness and the repeat validity (RCP-2.3 to RCP-2.8).

use std::fmt::Write as _;

use accipiter_contracts::canonical::to_canonical_json;
use accipiter_contracts::documents::receipt::{Confidence, Notice};
use accipiter_contracts::{NonEmptyText, Nullable, Sha256Reference, Timestamp};
use accipiter_ports::{TableHealth, TableVersion, UtcTimestamp};
use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value};

use crate::error::ReceiptError;
use crate::time::parse_rfc3339;

const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// One table read, as the manifest of the pinned publication states it (RCP-2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRead {
    /// Its logical name, the `name` of its manifest entry.
    pub table: NonEmptyText,
    /// Its version, as the manifest of the pinned publication gives it: the one definition of a
    /// live table, the one the executor reads (RCP-2.3).
    pub version: TableVersion,
    /// `freshness.data_as_of`, as the manifest writes it.
    pub data_as_of: Option<String>,
    /// `freshness.fresh`, as the manifest writes it.
    pub fresh: Option<String>,
    /// `health.status`.
    pub health: TableHealth,
}

/// `data_versions_hash` (RCP-2.3): `sha256:` and the lowercase hexadecimal SHA-256 of the
/// RFC 8785 form of the tables read, sorted by `table` in the byte order of its UTF-8 form, each
/// as `{"table": <logical name>, "version": <data_token, or null for a live table>}`.
///
/// # Errors
///
/// [`ReceiptError::Internal`] when the list has no canonical form.
pub fn data_versions_hash(tables_read: &[TableRead]) -> Result<Sha256Reference, ReceiptError> {
    let mut sorted: Vec<&TableRead> = tables_read.iter().collect();
    sorted.sort_by(|left, right| left.table.as_str().cmp(right.table.as_str()));
    let list: Vec<Value> = sorted
        .into_iter()
        .map(|table| {
            let mut entry = Map::new();
            entry.insert("table".to_owned(), Value::from(table.table.as_str()));
            entry.insert(
                "version".to_owned(),
                table.version.data_token().map_or(Value::Null, Value::from),
            );
            Value::Object(entry)
        })
        .collect();
    let canonical = to_canonical_json(&list).map_err(|_| ReceiptError::Internal)?;
    let mut text = String::from("sha256:");
    for byte in digest(&SHA256, canonical.as_bytes()).as_ref() {
        write!(text, "{byte:02x}").map_err(|_| ReceiptError::Internal)?;
    }
    Sha256Reference::try_from(text).map_err(|_| ReceiptError::Internal)
}

/// The warnings of a result delivered at `delivered_at` from `tables_read`, in the order of the
/// closed list of RCP-2.5: `data_stale`, `past_session` when `past_session`, and `live_tables`
/// when a table read is a live table (SES-8.1). `engine_untested_version` is never raised here:
/// an executor whose engine is not the tested version does not start (EXD-2.2).
pub fn notices(
    tables_read: &[TableRead],
    past_session: bool,
    delivered_at: UtcTimestamp,
) -> Vec<Notice> {
    let stale = tables_read
        .iter()
        .any(|table| is_stale(table, delivered_at));
    let live = tables_read
        .iter()
        .any(|table| table.version == TableVersion::Live);
    [
        (stale, Notice::DataStale),
        (past_session, Notice::PastSession),
        (live, Notice::LiveTables),
    ]
    .into_iter()
    .filter_map(|(applies, notice)| applies.then_some(notice))
    .collect()
}

/// The trust status (RCP-2.4): `not_reproducible` when a table read has no version, otherwise
/// `verifiable_with_warnings` when a warning applies, otherwise `verifiable`.
pub fn confidence(tables_read: &[TableRead], notices: &[Notice]) -> Confidence {
    if tables_read
        .iter()
        .any(|table| table.version == TableVersion::Live)
    {
        Confidence::NotReproducible
    } else if notices.is_empty() {
        Confidence::Verifiable
    } else {
        Confidence::VerifiableWithWarnings
    }
}

/// `freshness.data_as_of` (RCP-2.5a): the oldest `data_as_of` of the tables read, as its
/// manifest writes it; null when a table read has none or when none was read.
pub fn oldest_data_as_of(tables_read: &[TableRead]) -> Nullable<Timestamp> {
    let mut oldest: Option<(UtcTimestamp, &str)> = None;
    for table in tables_read {
        let Some(text) = table.data_as_of.as_deref() else {
            return Nullable::Null;
        };
        let Some(instant) = parse_rfc3339(text) else {
            return Nullable::Null;
        };
        if oldest.is_none_or(|(earliest, _)| instant < earliest) {
            oldest = Some((instant, text));
        }
    }
    oldest
        .and_then(|(_, text)| Timestamp::try_from(text.to_owned()).ok())
        .map_or(Nullable::Null, Nullable::Value)
}

/// `repeatable_until` (RCP-2.8): the lower of the `readable_until` of the pinned publication and
/// the end of the retention of the audit log; null when the status is `not_reproducible`.
pub fn repeatable_until(
    confidence: Confidence,
    readable_until: UtcTimestamp,
    retention_ends_at: UtcTimestamp,
) -> Option<UtcTimestamp> {
    (confidence != Confidence::NotReproducible).then(|| readable_until.min(retention_ends_at))
}

/// Whether `table` raises `data_stale` for a result delivered at `delivered_at` (RCP-2.5): its
/// `health.status` is not `healthy`; or it declares a `fresh` that cannot be compared; or its
/// age, `delivered_at − data_as_of`, is strictly greater than its `fresh`. A table without
/// `data_as_of` has no age. A `data_as_of` that is not an RFC 3339 instant cannot be compared,
/// as a `fresh` outside the grammar.
fn is_stale(table: &TableRead, delivered_at: UtcTimestamp) -> bool {
    if table.health != TableHealth::Healthy {
        return true;
    }
    let Some(fresh) = table.fresh.as_deref() else {
        return false;
    };
    let Some(target) = fresh_seconds(fresh) else {
        return true;
    };
    let Some(data_as_of) = table.data_as_of.as_deref() else {
        return false;
    };
    let Some(data_as_of) = parse_rfc3339(data_as_of) else {
        return true;
    };
    let age = delivered_at.unix_nanoseconds() - data_as_of.unix_nanoseconds();
    age > i128::from(target) * NANOSECONDS_PER_SECOND
}

/// The seconds of `fresh` in the grammar of Mergus (MG-REQ-0366.5): a positive integer in ASCII
/// decimal digits, without sign or leading zero, then exactly one unit, `m`, `h` or `d`; `None`
/// outside the grammar or above 2^63 − 1 seconds.
fn fresh_seconds(fresh: &str) -> Option<i64> {
    let (digits, unit) = fresh.split_at_checked(fresh.len().checked_sub(1)?)?;
    let unit: i64 = match unit {
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        _ => return None,
    };
    let well_formed = !digits.is_empty()
        && !digits.starts_with('0')
        && digits.bytes().all(|byte| byte.is_ascii_digit());
    if !well_formed {
        return None;
    }
    digits.parse::<i64>().ok()?.checked_mul(unit)
}

#[cfg(test)]
mod tests;
