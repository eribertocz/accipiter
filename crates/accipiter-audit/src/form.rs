//! The form of every object the audit log writes, checked from its key and its bytes alone
//! (ADM-10.9): the durable place holds the groups of records, the summaries, the period keys, the
//! claims of the expiry and the cursors of the forwarding; the seals place holds the seals, their
//! time stamps and the public seal keys. A period key is checked without the master key, and a
//! time stamp, whose form the time-stamp service gives, only by its key.

use accipiter_contracts::RequestId;
use accipiter_ports::{ObjectForm, ObjectKey, UtcDay};

use crate::{chain, expiry, fields, forward, group, period_keys, seal, stored};

/// The form of the object of the durable place at `key` with the content `bytes`.
#[must_use]
pub fn durable_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    let Some((folder, name)) = key.as_str().split_once('/') else {
        return ObjectForm::Undefined;
    };
    let name = name.strip_suffix(".json");
    let valid = match folder {
        chain::PREFIX => chain::seq_of(key).is_some() && is_group(bytes),
        stored::SUMMARIES => name.is_some_and(|name| is_summary(name, bytes)),
        period_keys::PREFIX => name.is_some_and(|name| period_keys::is_stored(name, bytes)),
        expiry::CLAIMS => name
            .and_then(UtcDay::parse)
            .is_some_and(|day| expiry::is_claim(day, bytes)),
        forward::CURSORS => name
            .and_then(|name| RequestId::parse(name).ok())
            .is_some_and(|chain_id| forward::is_cursor(&chain_id, bytes)),
        _ => return ObjectForm::Undefined,
    };
    ObjectForm::of(valid)
}

/// The form of the object of the seals place at `key` with the content `bytes`.
#[must_use]
pub fn seals_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    let Some((folder, _)) = key.as_str().split_once('/') else {
        return ObjectForm::Undefined;
    };
    let valid = match folder {
        seal::SEALS => match seal::number_of(key) {
            Some(number) => seal::read(bytes, number).is_some(),
            None => seal::timestamp_of(key).is_some(),
        },
        seal::PUBLIC_KEYS => seal::is_public_key(key, bytes),
        _ => return ObjectForm::Undefined,
    };
    ObjectForm::of(valid)
}

/// Whether `bytes` are a group of records, each with its instant (AUD-6.5).
fn is_group(bytes: &[u8]) -> bool {
    group::records_of(bytes)
        .is_some_and(|records| records.iter().all(|record| fields::time(record).is_some()))
}

/// Whether `bytes` are the summary its key names, `<chain_id>/<period>` (AUD-9.9).
fn is_summary(name: &str, bytes: &[u8]) -> bool {
    let named = |(chain_id, summary): (String, stored::Summary)| {
        name.split_once('/') == Some((chain_id.as_str(), summary.period.as_str()))
    };
    stored::read_summary(bytes).is_some_and(named)
}
