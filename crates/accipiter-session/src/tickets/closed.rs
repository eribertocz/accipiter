//! The list of closed sessions (SES-7.2, SES-7.3, OPS-2.5, OPS-3.3): one object per closed
//! session in the work place, `closed-sessions/<session_id>.json`, holding the RFC 8785
//! canonical JSON of `{"expires_at", "session_id"}`.
//!
//! A session counts as closed while an object exists under its key, whatever its content. An
//! object that is the closed-session document and whose `expires_at` has passed is ignored and
//! deleted by the replica that finds it; any other object, an unreadable one included, counts
//! as closed and is never deleted by Accipiter.

use std::collections::BTreeMap;
use std::time::Duration;

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    ConditionalWrite, MonotonicInstant, ObjectKey, StoreError, UtcTimestamp, WorkStore,
};
use serde_json::{Map, Value};

use super::{strict_json, time};

/// The folder of the list in the work place.
const CLOSED_FOLDER: &str = "closed-sessions";

/// How long the list may go unread before tickets are refused (SES-7.3).
const STALE_AFTER: Duration = Duration::from_secs(60);

/// How long a closed session counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Closure {
    /// Until this instant, excluded: the `expires_at` of its document.
    Until(UtcTimestamp),
    /// While its object exists: an object that is not the document, or could not be read.
    WhileStored,
}

/// The closed sessions this replica knows, and when it last read the list.
#[derive(Debug, Default)]
pub(crate) struct ClosedList {
    closures: BTreeMap<String, Closure>,
    last_read: Option<MonotonicInstant>,
    last_attempt: Option<MonotonicInstant>,
}

impl ClosedList {
    /// Whether the session `session_id` is closed at `now`.
    pub(crate) fn is_closed(&self, session_id: &str, now: UtcTimestamp) -> bool {
        match self.closures.get(session_id) {
            Some(Closure::Until(expires_at)) => now < *expires_at,
            Some(Closure::WhileStored) => true,
            None => false,
        }
    }

    /// Whether the list has not been read for 60 s at `now`, or never (SES-7.3).
    pub(crate) fn is_stale(&self, now: MonotonicInstant) -> bool {
        self.last_read
            .is_none_or(|read| now.duration_since(read) >= STALE_AFTER)
    }

    /// Whether a poll is due at `now`, every `interval` (OPS-3.3).
    pub(crate) fn poll_due(&self, now: MonotonicInstant, interval: Duration) -> bool {
        self.last_attempt
            .is_none_or(|attempt| now.duration_since(attempt) >= interval)
    }

    /// Records the session closed by this replica, at once (SES-7.2).
    pub(crate) fn add(&mut self, session_id: &str, expires_at: UtcTimestamp) {
        self.closures
            .insert(session_id.to_owned(), Closure::Until(expires_at));
    }

    /// Records a poll started at `now`.
    pub(crate) fn attempted(&mut self, now: MonotonicInstant) {
        self.last_attempt = Some(now);
    }

    /// Replaces the list with `closures`, read at `now`.
    pub(crate) fn read(&mut self, closures: BTreeMap<String, Closure>, now: MonotonicInstant) {
        self.closures = closures;
        self.last_read = Some(now);
    }
}

/// The key of the object of the session `session_id`.
fn object_key(session_id: &str) -> Option<ObjectKey> {
    ObjectKey::new(&format!("{CLOSED_FOLDER}/{session_id}.json"))
}

/// The session identifier of the object at `key`, or `None` when the key is not of the list.
fn session_id_of(key: &ObjectKey) -> Option<&str> {
    key.as_str()
        .strip_prefix(CLOSED_FOLDER)?
        .strip_prefix('/')?
        .strip_suffix(".json")
        .filter(|session_id| !session_id.contains('/'))
}

/// The closed-session document of `session_id`, which expires at `expires_at`, in canonical
/// JSON.
fn document(session_id: &str, expires_at: UtcTimestamp) -> Option<Vec<u8>> {
    let mut members = Map::new();
    members.insert(
        "expires_at".to_owned(),
        Value::from(expires_at.rfc3339_microseconds()),
    );
    members.insert("session_id".to_owned(), Value::from(session_id));
    canonical_json(&Value::Object(members))
        .ok()
        .map(String::into_bytes)
}

/// The `expires_at` of `bytes` when they are the closed-session document of `session_id`: a
/// JSON object with exactly `expires_at`, in the six-digit form, and `session_id`, equal to
/// the identifier of its key. Its bytes need not be canonical.
fn expiry_of(session_id: &str, bytes: &[u8]) -> Option<UtcTimestamp> {
    let members = strict_json::object(bytes)?;
    let named = members.get("session_id")?.as_str()? == session_id;
    let expires_at = time::parse(members.get("expires_at")?.as_str()?)?;
    (members.len() == 2 && named).then_some(expires_at)
}

/// Closes the session `session_id`, whose ticket expires at `expires_at`: writes its object
/// only if absent (SES-7.2). An object already there makes the close succeed unchanged.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the object can be neither written nor read; the session is
/// then not closed.
pub(crate) async fn close<W: WorkStore + ?Sized>(
    work: &W,
    session_id: &str,
    expires_at: UtcTimestamp,
) -> Result<(), StoreError> {
    let key = object_key(session_id).ok_or(StoreError::Unavailable)?;
    let bytes = document(session_id, expires_at).ok_or(StoreError::Unavailable)?;
    match work.create(&key, bytes).await {
        Ok(ConditionalWrite::Written(_) | ConditionalWrite::Rejected) => Ok(()),
        Err(error) => match work.read(&key).await {
            Ok(Some(_)) => Ok(()),
            Ok(None) | Err(_) => Err(error),
        },
    }
}

/// Reads the list at `now_utc`: the closure of each listed session. Deletes each object whose
/// document has expired, and leaves a failed deletion for the next poll (OPS-2.5). `None` when
/// the listing fails; a listing that succeeds is a read of the list, even when some objects
/// cannot be read (SES-7.3).
pub(crate) async fn read_closures<W: WorkStore + ?Sized>(
    work: &W,
    now_utc: UtcTimestamp,
) -> Option<BTreeMap<String, Closure>> {
    let folder = ObjectKey::new(CLOSED_FOLDER)?;
    let entries = work.list(Some(&folder)).await.ok()?;
    let mut closures = BTreeMap::new();
    for entry in entries {
        let Some(session_id) = session_id_of(&entry.key) else {
            continue;
        };
        let closure = match work.read(&entry.key).await {
            Ok(None) => continue,
            Ok(Some(stored)) => {
                expiry_of(session_id, &stored.bytes).map_or(Closure::WhileStored, Closure::Until)
            }
            Err(_) => Closure::WhileStored,
        };
        if let Closure::Until(expires_at) = closure
            && now_utc >= expires_at
        {
            let _ = work.delete(&entry.key).await;
            continue;
        }
        closures.insert(session_id.to_owned(), closure);
    }
    Some(closures)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ses_7_2_the_document_is_canonical_with_six_digits() {
        let at = UtcTimestamp::from_unix_nanoseconds(1_795_896_000_000_000_000);
        let id = "0193a1b0-1111-7222-8333-444455556666";
        let bytes = document(id, at).unwrap();
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            format!(r#"{{"expires_at":"2026-11-28T20:00:00.000000Z","session_id":"{id}"}}"#)
        );
        assert_eq!(expiry_of(id, &bytes), Some(at));
        let spaced =
            format!(r#"{{ "session_id": "{id}", "expires_at": "2026-11-28T20:00:00.000000Z" }}"#);
        assert_eq!(expiry_of(id, spaced.as_bytes()), Some(at));
        assert_eq!(expiry_of("other", &bytes), None);
        assert_eq!(
            expiry_of(
                id,
                br#"{"expires_at":"2026-11-28T20:00:00Z","session_id":"x"}"#
            ),
            None
        );
        assert_eq!(session_id_of(&object_key(id).unwrap()), Some(id));
        assert_eq!(
            session_id_of(&ObjectKey::new("closed-sessions/a/b.json").unwrap()),
            None
        );
    }
}
