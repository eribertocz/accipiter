//! The body of `POST /v1/admin/cache/purge` (CCH-10.2, CCH-10.3).

use serde_json::{Map, Value};

use crate::stage_one::{first_unknown, object_members, pointer};

/// The members a body may have.
const MEMBERS: [&str; 3] = ["range", "table", "manifest_id"];

/// What a body asks to purge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PurgeBody {
    /// `{"range": "all"}`.
    All,
    /// `{"range": "table", "table"}`: the `name` of a table in the manifest.
    Table(String),
    /// `{"range": "publication", "manifest_id"}`.
    Publication(String),
}

/// Why a body is not one of a purge: `ACC_CCH_PURGE_INVALID`. It carries no value of the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidPurge {
    /// The JSON Pointer of the member, `""` for the whole body.
    pub location: String,
}

impl InvalidPurge {
    /// On the member `name`.
    #[must_use]
    pub fn on(name: &str) -> Self {
        Self {
            location: pointer(name),
        }
    }
}

impl PurgeBody {
    /// Reads `bytes`: a JSON object, its first unknown member, its range, and the member of that
    /// range, with no other.
    ///
    /// # Errors
    ///
    /// The [`InvalidPurge`] of the first check that fails.
    pub fn read(bytes: &[u8]) -> Result<Self, InvalidPurge> {
        let members = object_members(bytes).ok_or_else(|| InvalidPurge {
            location: String::new(),
        })?;
        if let Some(name) = first_unknown(&members, &MEMBERS) {
            return Err(InvalidPurge::on(name));
        }
        let range = members.get("range").and_then(Value::as_str);
        let (body, own) = match range {
            Some("all") => (Self::All, "range"),
            Some("table") => (Self::Table(text(&members, "table")?), "table"),
            Some("publication") => {
                let manifest_id = text(&members, "manifest_id")?;
                (Self::Publication(manifest_id), "manifest_id")
            }
            _ => return Err(InvalidPurge::on("range")),
        };
        match first_unknown(&members, &["range", own]) {
            Some(name) => Err(InvalidPurge::on(name)),
            None => Ok(body),
        }
    }
}

/// The text `name` of `members`, which is not empty.
fn text(members: &Map<String, Value>, name: &str) -> Result<String, InvalidPurge> {
    let text = members.get(name).and_then(Value::as_str);
    let text = text.filter(|text| !text.is_empty());
    text.map(str::to_owned)
        .ok_or_else(|| InvalidPurge::on(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cch_10_2_a_purge_names_its_range_and_what_it_covers() {
        let read = |body: &str| PurgeBody::read(body.as_bytes());
        assert_eq!(read(r#"{"range":"all"}"#), Ok(PurgeBody::All));
        assert_eq!(
            read(r#"{"range":"table","table":"Gold.sales "}"#),
            Ok(PurgeBody::Table("Gold.sales ".to_owned()))
        );
        assert_eq!(
            read(r#"{"range":"publication","manifest_id":"a"}"#),
            Ok(PurgeBody::Publication("a".to_owned()))
        );
    }

    // Covers: behavior/cache.md#37
    #[test]
    fn cch_10_3_another_body_names_the_member_that_is_wrong() {
        for (body, location) in [
            ("", ""),
            ("[]", ""),
            ("{}", "/range"),
            (r#"{"range":"tables"}"#, "/range"),
            (r#"{"range":1}"#, "/range"),
            (r#"{"range":"table"}"#, "/table"),
            (r#"{"range":"table","table":""}"#, "/table"),
            (r#"{"range":"table","table":7}"#, "/table"),
            (r#"{"range":"publication"}"#, "/manifest_id"),
            (r#"{"range":"all","table":"a"}"#, "/table"),
            (
                r#"{"range":"table","table":"a","manifest_id":"b"}"#,
                "/manifest_id",
            ),
            (r#"{"range":"all","since":"b"}"#, "/since"),
        ] {
            let read = PurgeBody::read(body.as_bytes()).unwrap_err();
            assert_eq!(read.location, location, "{body}");
        }
    }
}
