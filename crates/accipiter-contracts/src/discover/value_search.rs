//! The request and the answer of the search by value (DIS-9.4a, DIS-9.5).

use std::fmt;

use serde::Serialize;
use serde_json::{Map, Value};

use super::DiscoverRejection;
use super::body::{DiscoverBody, SESSION, optional, required};
use crate::text::{SessionTicket, Uuid};

/// The body of a search by value, with its types checked. The length of its text depends on the
/// limits configured, so the core checks it.
#[derive(Clone, PartialEq, Eq)]
pub struct ValueSearchBody {
    /// `text`.
    pub text: String,
}

impl DiscoverBody for ValueSearchBody {
    const MEMBERS: &'static [&'static str] = &["text"];

    fn read_members(
        members: &Map<String, Value>,
    ) -> Result<(Self, Option<SessionTicket>), DiscoverRejection> {
        let text = required(members, "text")?;
        let session = optional(members, SESSION)?;
        Ok((Self { text }, session))
    }
}

/// The searched text may be personal data, so it is not shown (DIS-4.6).
impl fmt::Debug for ValueSearchBody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ValueSearchBody(..)")
    }
}

/// One value that matches.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct ValueMatch {
    /// `field`: the reference of its field.
    pub field: String,
    /// `dataset`: the reference of the dataset of the field.
    pub dataset: String,
    /// `value`.
    pub value: String,
    /// `request_id`: the request that read the list of the field, whose receipt accredits the
    /// value.
    pub request_id: Uuid,
}

/// The value is business data, so it is not shown (ENG-3.10).
impl fmt::Debug for ValueMatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ValueMatch")
            .field("field", &self.field)
            .finish_non_exhaustive()
    }
}

/// The answer of a search by value (DIS-9.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ValueSearchAnswer {
    /// `matches`, in the order of the fields and of their lists.
    pub matches: Vec<ValueMatch>,
    /// `may_have_more`: whether there were other matches.
    pub may_have_more: bool,
    /// `excluded_fields`: the fields of the catalog of the user that have too many values.
    pub excluded_fields: Vec<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::stage_one::RequestSizeLimit;

    fn read(body: &Value) -> Result<ValueSearchBody, String> {
        let bytes = body.to_string().into_bytes();
        match ValueSearchBody::read(&bytes, RequestSizeLimit::DEFAULT) {
            Ok((body, _, _)) => Ok(body),
            Err(DiscoverRejection::Invalid { location }) => Err(location),
            Err(other) => panic!("{other:?}"),
        }
    }

    #[test]
    fn dis_9_4a_the_body_has_a_text_and_nothing_else_but_the_session() {
        let body = read(&json!({"text": "north", "session": "t"})).unwrap();
        assert_eq!(body.text, "north");
        for (body, location) in [
            (json!({}), "/text"),
            (json!({"text": 1}), "/text"),
            (json!({"text": "north", "limit": 3}), "/limit"),
            (json!({"text": "north", "session": 1}), "/session"),
        ] {
            assert_eq!(read(&body), Err(location.to_owned()), "{body}");
        }
    }

    #[test]
    fn eng_3_10_neither_the_text_nor_a_value_is_in_the_debug_form() {
        let body = read(&json!({"text": "marker-6620"})).unwrap();
        let found = ValueMatch {
            field: "ZONES.NAME".to_owned(),
            dataset: "ZONES".to_owned(),
            value: "marker-6620".to_owned(),
            request_id: Uuid::try_from("4bf92f35-77b3-4da6-a3ce-929d0e0e4736".to_owned()).unwrap(),
        };
        assert!(!format!("{body:?} {found:?}").contains("6620"));
    }
}
