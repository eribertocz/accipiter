//! The objects of the counts in the work place: `limits/quota/<day>/<chain_id>.json`, each with
//! the milliseconds of each lane and owner digest (LIM-4.4a, OPS-2.14).

use accipiter_ports::{ObjectKey, UtcDay};

use super::ledger::Counts;

/// The folder of the counts in the work place.
const FOLDER: &str = "limits/quota";

/// The key of the folder of every count.
pub fn folder() -> Option<ObjectKey> {
    ObjectKey::new(FOLDER)
}

/// The key of the counts of `day` of the replica whose start is `replica`.
pub fn key(day: UtcDay, replica: &str) -> Option<ObjectKey> {
    ObjectKey::new(&format!("{FOLDER}/{}/{replica}.json", day.text()))
}

/// The day and the replica of the counts at `key`, or `None` when the key is not of one.
pub fn day_and_replica(key: &ObjectKey) -> Option<(UtcDay, &str)> {
    let (day, replica) = key
        .as_str()
        .strip_prefix(FOLDER)?
        .strip_prefix('/')?
        .strip_suffix(".json")?
        .split_once('/')?;
    (!replica.contains('/')).then_some((UtcDay::parse(day)?, replica))
}

/// The object that holds `counts`: `{"<lane>": {"<owner digest>": <milliseconds>}}`, sorted.
pub fn document(counts: &Counts) -> Option<Vec<u8>> {
    serde_json::to_vec(counts).ok()
}

/// The counts of the object `bytes`; `None` when it is not well formed.
pub fn read(bytes: &[u8]) -> Option<Counts> {
    serde_json::from_slice(bytes).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn lim_4_4a_an_object_is_named_by_its_day_and_the_start_of_its_replica() {
        let day = UtcDay::parse("2026-12-25").unwrap();
        let key = key(day, "0198").unwrap();
        assert_eq!(key.as_str(), "limits/quota/2026-12-25/0198.json");
        assert_eq!(day_and_replica(&key), Some((day, "0198")));
        for other in [
            "limits/quota/2026-12-25/a/b.json",
            "limits/quota/yesterday/a.json",
            "limits/quota/2026-12-25/a.txt",
            "limits/quotas/2026-12-25/a.json",
        ] {
            let other = ObjectKey::new(other).unwrap();
            assert_eq!(day_and_replica(&other), None, "{other}");
        }
    }

    #[test]
    fn lim_4_4a_an_object_holds_the_milliseconds_of_each_lane_and_digest() {
        let users = BTreeMap::from([("k1:ab".to_owned(), 1_500)]);
        let counts = Counts::from([("screen".to_owned(), users)]);
        let bytes = document(&counts).unwrap();
        assert_eq!(bytes, br#"{"screen":{"k1:ab":1500}}"#);
        assert_eq!(read(&bytes), Some(counts));
        for malformed in ["", "[]", r#"{"screen":1}"#, r#"{"screen":{"k1:ab":-1}}"#] {
            assert_eq!(read(malformed.as_bytes()), None, "{malformed}");
        }
    }
}
