//! The marks of the purges in the durable place, `cache-marks/<number>.json` (CCH-7.4): written
//! only if absent, with numbers one after the other from 1, and never removed nor changed.

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    ConditionalWrite, ManifestId, ObjectForm, ObjectKey, ObjectStore, PurgeRange, UtcTimestamp,
    parse_instant,
};
use serde_json::{Map, Value, json};

/// The folder of the marks in the durable place.
const FOLDER: &str = "cache-marks";

/// The suffix of the key of a mark.
const SUFFIX: &str = ".json";

/// The digits of a number in a key.
const DIGITS: usize = 10;

/// The marks cannot be read or written now, or one does not have its form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MarksUnread;

/// The marks of an installation, in the durable place `S`.
#[derive(Debug)]
pub(crate) struct MarkStore<S>(pub(crate) S);

impl<S: ObjectStore> MarkStore<S> {
    /// The number of the last mark, 0 when there is none.
    pub(crate) async fn last(&self) -> Result<u64, MarksUnread> {
        let folder = ObjectKey::new(FOLDER).ok_or(MarksUnread)?;
        let listed = self.0.list(Some(&folder)).await.map_err(|_| MarksUnread)?;
        let numbers = listed.iter().filter_map(|entry| number_of(&entry.key));
        Ok(numbers.max().unwrap_or(0))
    }

    /// What the mark `number` covers; `None` when there is no such mark yet.
    pub(crate) async fn read(&self, number: u64) -> Result<Option<PurgeRange>, MarksUnread> {
        let key = key(number).ok_or(MarksUnread)?;
        let Some(object) = self.0.read(&key).await.map_err(|_| MarksUnread)? else {
            return Ok(None);
        };
        decode(number, &object.bytes).ok_or(MarksUnread).map(Some)
    }

    /// Writes the mark `number` of `range` at the instant `at`; `false` when another took the
    /// number.
    pub(crate) async fn write(
        &self,
        number: u64,
        at: UtcTimestamp,
        range: &PurgeRange,
    ) -> Result<bool, MarksUnread> {
        let key = key(number).ok_or(MarksUnread)?;
        let written = self.0.create(&key, encode(number, at, range)?).await;
        match written.map_err(|_| MarksUnread)? {
            ConditionalWrite::Written(_) => Ok(true),
            ConditionalWrite::Rejected => Ok(false),
        }
    }
}

/// The key of the mark `number`; `None` past the numbers of ten digits.
fn key(number: u64) -> Option<ObjectKey> {
    let digits = format!("{number:0DIGITS$}");
    let fits = digits.len() == DIGITS;
    fits.then(|| ObjectKey::new(&format!("{FOLDER}/{digits}{SUFFIX}")))
        .flatten()
}

/// The number of the mark at `key`; `None` for a key that is not of a mark.
fn number_of(key: &ObjectKey) -> Option<u64> {
    let name = key.as_str().strip_prefix(FOLDER)?.strip_prefix('/')?;
    let digits = name.strip_suffix(SUFFIX)?;
    let well_formed = digits.len() == DIGITS && digits.bytes().all(|byte| byte.is_ascii_digit());
    well_formed.then(|| digits.parse().ok()).flatten()
}

/// The content of the mark `number`, in canonical JSON.
fn encode(number: u64, at: UtcTimestamp, range: &PurgeRange) -> Result<Vec<u8>, MarksUnread> {
    let covered = match range {
        PurgeRange::All => json!({ "range": range.name() }),
        PurgeRange::Table(table) => json!({ "range": range.name(), "table": table }),
        PurgeRange::Publication(manifest_id) => {
            json!({ "range": range.name(), "manifest_id": manifest_id.as_str() })
        }
    };
    let mark = json!({ "number": number, "at": at.rfc3339_microseconds(), "range": covered });
    canonical_json(&mark)
        .map(String::into_bytes)
        .map_err(|_| MarksUnread)
}

/// What the mark `number` covers, when `bytes` are its content: exactly its three members.
fn decode(number: u64, bytes: &[u8]) -> Option<PurgeRange> {
    let mark: Map<String, Value> = serde_json::from_slice(bytes).ok()?;
    parse_instant(mark.get("at")?.as_str()?)?;
    let is_named = mark.len() == 3 && mark.get("number")?.as_u64() == Some(number);
    let covered = mark.get("range")?.as_object()?;
    let text = |name: &str| covered.get(name).and_then(Value::as_str);
    let range = match (text("range")?, covered.len()) {
        ("all", 1) => PurgeRange::All,
        ("table", 2) => PurgeRange::Table(text("table")?.to_owned()),
        ("publication", 2) => PurgeRange::Publication(ManifestId::new(text("manifest_id")?)?),
        _ => return None,
    };
    is_named.then_some(range)
}

/// The form of the object of the durable place at `key` with the content `bytes`, for the check
/// of a copy (ADM-10.9).
#[must_use]
pub fn mark_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    if key.as_str().split('/').next() != Some(FOLDER) {
        return ObjectForm::Undefined;
    }
    ObjectForm::of(number_of(key).is_some_and(|number| decode(number, bytes).is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cch_7_4_a_mark_has_its_number_its_instant_and_its_range() {
        let at = UtcTimestamp::from_unix_nanoseconds(0);
        let written = encode(7, at, &PurgeRange::Table("gold.sales".to_owned())).unwrap();
        assert_eq!(
            String::from_utf8(written.clone()).unwrap(),
            r#"{"at":"1970-01-01T00:00:00.000000Z","number":7,"range":{"range":"table","table":"gold.sales"}}"#
        );
        let id = ManifestId::new(&"a".repeat(32)).unwrap();
        for range in [
            PurgeRange::All,
            PurgeRange::Table("gold.sales".to_owned()),
            PurgeRange::Publication(id),
        ] {
            assert_eq!(decode(7, &encode(7, at, &range).unwrap()), Some(range));
        }
        assert_eq!(decode(8, &written), None, "another number");
        assert_eq!(key(7).unwrap().as_str(), "cache-marks/0000000007.json");
        assert_eq!(number_of(&key(7).unwrap()), Some(7));
        assert_eq!(key(10_000_000_000), None);
    }

    #[test]
    fn adm_10_9_a_mark_has_its_form_and_a_changed_one_has_not() {
        let at = UtcTimestamp::from_unix_nanoseconds(0);
        let form = |name: &str, bytes: &[u8]| mark_form(&ObjectKey::new(name).unwrap(), bytes);
        let written = encode(1, at, &PurgeRange::All).unwrap();
        assert_eq!(
            form("cache-marks/0000000001.json", &written),
            ObjectForm::Valid
        );
        for (name, bytes) in [
            ("cache-marks/0000000002.json", written.as_slice()),
            ("cache-marks/1.json", &written),
            ("cache-marks/0000000001.json", b"{}"),
            (
                "cache-marks/0000000001.json",
                br#"{"at":"1970-01-01T00:00:00Z","number":1,"range":{"range":"table"}}"#,
            ),
        ] {
            assert_eq!(form(name, bytes), ObjectForm::Invalid, "{name}");
        }
        assert_eq!(form("adoptions/prod/a.json", b"{}"), ObjectForm::Undefined);
    }
}
