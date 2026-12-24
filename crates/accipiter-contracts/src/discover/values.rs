//! The body of "values of a field" (DIS-5.3a). Its answer is an `accipiter.result` document.

use std::fmt;

use serde_json::{Map, Number, Value};

use super::DiscoverRejection;
use super::body::{DiscoverBody, SESSION, optional, required};
use crate::text::SessionTicket;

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
    /// `limit`: an integer, whose range [`ValuesBody::limit`] checks.
    limit: Option<Number>,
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

impl ValuesBody {
    /// `limit`, from 1 to `values_max`, the maximum of the configuration, which is its value when
    /// absent (DIS-5.3a). It is the last range of the body (DIS-3.1c).
    ///
    /// # Errors
    ///
    /// The [`DiscoverRejection`] on `/limit` when it is out of that range.
    pub fn limit(&self, values_max: u32) -> Result<u32, DiscoverRejection> {
        self.limit.as_ref().map_or(Ok(values_max), |limit| {
            limit
                .as_u64()
                .and_then(|limit| u32::try_from(limit).ok())
                .filter(|limit| (1..=values_max).contains(limit))
                .ok_or_else(|| DiscoverRejection::on("limit"))
        })
    }
}

impl DiscoverBody for ValuesBody {
    const MEMBERS: &'static [&'static str] = &["field", "contains", "filter", "limit"];

    fn read_members(
        members: &Map<String, Value>,
    ) -> Result<(Self, Option<SessionTicket>), DiscoverRejection> {
        let field: String = required(members, "field")?;
        let contains: Option<String> = optional(members, "contains")?;
        let filter: Option<String> = optional(members, "filter")?;
        let limit: Option<Number> = optional(members, "limit")?;
        if limit
            .as_ref()
            .is_some_and(|limit| !limit.is_i64() && !limit.is_u64())
        {
            return Err(DiscoverRejection::on("limit"));
        }
        let session = optional(members, SESSION)?;
        let lengths = [
            ("field", Some(&field), usize::MAX),
            ("contains", contains.as_ref(), CONTAINS_MAX_CHARS),
            ("filter", filter.as_ref(), usize::MAX),
        ];
        for (name, value, longest) in lengths {
            if value.is_some_and(|value| value.is_empty() || value.chars().count() > longest) {
                return Err(DiscoverRejection::on(name));
            }
        }
        let body = Self {
            field,
            contains,
            filter,
            limit,
        };
        Ok((body, session))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::stage_one::RequestSizeLimit;

    /// The body and its limit, at most 1,000.
    fn read(body: &Value) -> Result<(ValuesBody, u32), DiscoverRejection> {
        let bytes = body.to_string().into_bytes();
        let (body, _, _) = ValuesBody::read(&bytes, RequestSizeLimit::DEFAULT)?;
        let limit = body.limit(1_000)?;
        Ok((body, limit))
    }

    fn fails(body: &Value) -> String {
        match read(body).unwrap_err() {
            DiscoverRejection::Invalid { location } => location,
            DiscoverRejection::Request(rejection) => panic!("{rejection:?}"),
        }
    }

    #[test]
    fn dis_5_3a_only_the_field_is_required_and_the_limit_is_the_maximum_when_absent() {
        let (body, limit) = read(&json!({"field": "ZONES.NAME"})).unwrap();
        assert_eq!((body.field.as_str(), limit), ("ZONES.NAME", 1_000));
        assert_eq!((body.contains, body.filter), (None, None));
        for limit in [1, 1_000] {
            let read = read(&json!({"field": "A.B", "limit": limit})).unwrap();
            assert_eq!(read.1, limit);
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
        let (body, _) = read(&json!({"field": "A.B", "contains": longest})).unwrap();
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
}
