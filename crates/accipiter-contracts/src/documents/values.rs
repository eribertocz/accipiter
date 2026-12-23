//! The body of `POST /v1/values`, "values of a field" (DIS-5.3a). Its answer is an
//! `accipiter.result` document.

use std::fmt;

use serde_json::{Map, Value};

use crate::codes::ErrorCode;
use crate::failure::AccipiterError;
use crate::request_id::RequestId;
use crate::text::SessionTicket;

/// The members of the body, in the order their form is checked (DIS-3.1c, DIS-5.3a), and
/// `session`, which every body of a discover function may carry (DIS-3.1b).
const MEMBERS: [&str; 5] = ["field", "contains", "filter", "limit", "session"];

/// The most characters of `contains` (DIS-5.3b).
const CONTAINS_MAX_CHARS: usize = 200;

/// The body of "values of a field". Its `Debug` form shows no text of it (ENG-3.10).
#[derive(Clone, PartialEq, Eq)]
pub struct ValuesBody {
    /// `field`: a reference of the catalog.
    pub field: String,
    /// `contains`: 1 to 200 characters.
    pub contains: Option<String>,
    /// `filter`: a filter expression of the compiler, not empty and never read here (PRI-5).
    pub filter: Option<String>,
    /// `limit`: from 1 to the maximum of the configuration, its value when absent (DIS-5.3a).
    pub limit: u32,
    /// `session`.
    pub session: Option<SessionTicket>,
}

impl fmt::Debug for ValuesBody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ValuesBody")
            .field("has_contains", &self.contains.is_some())
            .field("has_filter", &self.filter.is_some())
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

/// The first check that the body of a discover function fails (DIS-3.1b, DIS-3.1c). It carries
/// no value of the body (ENG-3.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyRejection {
    /// `ACC_DIS_REQUEST_INVALID`.
    Invalid {
        /// The JSON Pointer of the member that fails, `""` for the whole body (ERR-2.2).
        location: String,
    },
    /// A ticket in the header and in the body: `ACC_REC_REQUEST_MALFORMED` on `/session`, as in
    /// a query (API-2.3a).
    TicketTwice,
}

impl BodyRejection {
    /// The failure of the top-level member `name`.
    #[must_use]
    pub fn at(name: &str) -> Self {
        Self::Invalid {
            location: format!("/{}", name.replace('~', "~0").replace('/', "~1")),
        }
    }

    /// The error of the rejection for the request `request_id`, with its `location`.
    #[must_use]
    pub fn error(&self, request_id: RequestId) -> AccipiterError {
        match self {
            Self::Invalid { location } => {
                AccipiterError::new(ErrorCode::DisRequestInvalid, request_id)
                    .with_location(location.clone())
            }
            Self::TicketTwice => AccipiterError::new(ErrorCode::RecRequestMalformed, request_id)
                .with_location("/session".to_owned()),
        }
    }
}

impl ValuesBody {
    /// Reads `body`, whose `limit` is at most `values_max`, of a request with the header
    /// `Accipiter-Session` when `ticket_in_header` (DIS-3.1c): first an unknown member,
    /// the first in byte order of the names; then each member and its type, in the order of
    /// DIS-5.3a; then their lengths and ranges, in the same order.
    ///
    /// # Errors
    ///
    /// [`BodyRejection`] on the first member that fails.
    pub fn read(
        body: &Map<String, Value>,
        values_max: u32,
        ticket_in_header: bool,
    ) -> Result<Self, BodyRejection> {
        let unknown = body
            .keys()
            .filter(|name| !MEMBERS.contains(&name.as_str()))
            .min();
        if let Some(name) = unknown {
            return Err(BodyRejection::at(name));
        }
        let field = text(body, "field")?.ok_or_else(|| BodyRejection::at("field"))?;
        let contains = text(body, "contains")?;
        let filter = text(body, "filter")?;
        let limit = body.get("limit");
        if limit.is_some_and(|limit| !limit.is_i64() && !limit.is_u64()) {
            return Err(BodyRejection::at("limit"));
        }
        if ticket_in_header && body.contains_key("session") {
            return Err(BodyRejection::TicketTwice);
        }
        let session = text(body, "session")?;
        let lengths = [
            ("field", Some(&field), usize::MAX),
            ("contains", contains.as_ref(), CONTAINS_MAX_CHARS),
            ("filter", filter.as_ref(), usize::MAX),
        ];
        for (name, value, longest) in lengths {
            if value.is_some_and(|value| value.is_empty() || value.chars().count() > longest) {
                return Err(BodyRejection::at(name));
            }
        }
        Ok(Self {
            field,
            contains,
            filter,
            limit: limit.map_or(Ok(values_max), |limit| within(limit, values_max))?,
            session: session
                .map(|ticket| {
                    SessionTicket::try_from(ticket).map_err(|_| BodyRejection::at("session"))
                })
                .transpose()?,
        })
    }
}

/// The text of the member `name` of `body`, `None` when it is absent.
fn text(body: &Map<String, Value>, name: &str) -> Result<Option<String>, BodyRejection> {
    match body.get(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(BodyRejection::at(name)),
    }
}

/// The integer `limit`, from 1 to `values_max`.
fn within(limit: &Value, values_max: u32) -> Result<u32, BodyRejection> {
    limit
        .as_u64()
        .and_then(|limit| u32::try_from(limit).ok())
        .filter(|limit| (1..=values_max).contains(limit))
        .ok_or_else(|| BodyRejection::at("limit"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(body: &Value) -> Result<ValuesBody, BodyRejection> {
        ValuesBody::read(body.as_object().unwrap(), 1_000, false)
    }

    fn fails(body: &Value) -> String {
        match read(body).unwrap_err() {
            BodyRejection::Invalid { location } => location,
            BodyRejection::TicketTwice => panic!("no ticket in the header"),
        }
    }

    #[test]
    fn dis_5_3a_only_the_field_is_required_and_the_limit_is_the_maximum_when_absent() {
        let body = read(&json!({"field": "ZONES.NAME"})).unwrap();
        assert_eq!((body.field.as_str(), body.limit), ("ZONES.NAME", 1_000));
        assert_eq!(
            (body.contains, body.filter, body.session),
            (None, None, None)
        );
        for limit in [1, 1_000] {
            let body = read(&json!({"field": "A.B", "limit": limit})).unwrap();
            assert_eq!(body.limit, limit);
        }
    }

    #[test]
    fn dis_3_1b_an_unknown_a_missing_or_a_mistyped_member_names_its_location() {
        assert_eq!(fails(&json!({})), "/field");
        assert_eq!(fails(&json!({"field": "A.B", "order": 1})), "/order");
        assert_eq!(fails(&json!({"field": "A.B", "a/b~c": 1})), "/a~1b~0c");
        for name in ["field", "contains", "filter", "session"] {
            for wrong in [json!(1), json!(null), json!(["text"])] {
                let mut body = json!({"field": "A.B"});
                body[name] = wrong;
                assert_eq!(fails(&body), format!("/{name}"));
            }
        }
        for wrong in [json!("5"), json!(1.5), json!(null)] {
            assert_eq!(fails(&json!({"field": "A.B", "limit": wrong})), "/limit");
        }
    }

    #[test]
    fn dis_5_3b_the_text_has_from_1_to_200_characters() {
        let longest = "é".repeat(200);
        let body = read(&json!({"field": "A.B", "contains": longest})).unwrap();
        assert_eq!(body.contains.unwrap().chars().count(), 200);
        for wrong in [String::new(), "é".repeat(201)] {
            assert_eq!(
                fails(&json!({"field": "A.B", "contains": wrong})),
                "/contains"
            );
        }
        assert_eq!(fails(&json!({"field": "A.B", "filter": ""})), "/filter");
        assert_eq!(fails(&json!({"field": ""})), "/field");
        assert_eq!(fails(&json!({"field": "A.B", "session": ""})), "/session");
    }

    #[test]
    fn dis_5_3a_a_limit_out_of_its_range_is_invalid() {
        for limit in [json!(0), json!(-1), json!(1_001), json!(u64::MAX)] {
            assert_eq!(fails(&json!({"field": "A.B", "limit": limit})), "/limit");
        }
    }

    #[test]
    fn dis_3_1c_the_types_are_checked_before_the_ranges_and_both_in_order() {
        let body = json!({"field": "", "contains": "", "filter": 1, "limit": "x"});
        assert_eq!(fails(&body), "/filter");
        let body = json!({"field": "", "contains": "", "limit": 0});
        assert_eq!(fails(&body), "/field");
        let body = json!({"field": "A.B", "contains": "", "limit": 0});
        assert_eq!(fails(&body), "/contains");
    }

    #[test]
    fn eng_3_10_no_text_of_the_body_is_in_its_debug_form() {
        let body = json!({"field": "A.B", "contains": "north-6620", "filter": "x = 'north-6620'"});
        let shown = format!("{:?}", read(&body).unwrap());
        assert!(!shown.contains("6620") && !shown.contains("A.B"), "{shown}");
    }

    #[test]
    fn api_2_3a_a_ticket_in_two_places_fails_after_the_types_and_before_the_ranges() {
        let twice = |body: &Value| {
            let read = ValuesBody::read(body.as_object().unwrap(), 1_000, true);
            read.unwrap_err()
        };
        let body = json!({"field": "A.B", "limit": 0, "session": "ticket"});
        assert_eq!(twice(&body), BodyRejection::TicketTwice);
        let body = json!({"field": "A.B", "limit": "x", "session": "ticket"});
        assert_eq!(twice(&body), BodyRejection::at("limit"));
        let request_id = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8057").unwrap();
        let document = BodyRejection::TicketTwice
            .error(request_id)
            .document()
            .unwrap();
        assert_eq!(document.code.as_str(), "ACC_REC_REQUEST_MALFORMED");
        assert_eq!(document.location.as_deref(), Some("/session"));
    }
}
