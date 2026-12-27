//! Reading the request of a read of the audit log into what the core takes (AUD-8.1a, AUD-8.2a,
//! AUD-8.3a, AUD-8.5a). A missing or invalid range answers `ACC_AUD_RANGE_REQUIRED`; any other
//! invalid member, parameter or value answers `ACC_AUD_SEARCH_INVALID`. The range is checked
//! after the body reads as an object and before the other members.

use std::collections::BTreeMap;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::AuditKind;
use accipiter_core::{
    AuditRange, OutcomeStatus, PageLimit, PageRequest, RecordedUser, SearchFilter, SearchRequest,
    UsageDays, UtcDay, parse_instant,
};
use accipiter_http::form::fields;
use serde_json::{Map, Value};

/// The members of a search (AUD-8.1a).
const SEARCH_MEMBERS: [&str; 11] = [
    "from",
    "to",
    "issuer_id",
    "subject",
    "kind",
    "door",
    "metric",
    "status",
    "code",
    "limit",
    "cursor",
];
/// The parameters of "my queries" (AUD-8.2a).
const MINE_PARAMETERS: [&str; 4] = ["from", "to", "limit", "cursor"];

/// The range of `from` and `to`, both RFC 3339 instants, `from` before `to`.
fn range(from: Option<&str>, to: Option<&str>) -> Result<AuditRange, ErrorCode> {
    let instant = |text: Option<&str>| text.and_then(parse_instant);
    AuditRange::new(
        instant(from).ok_or(ErrorCode::AudRangeRequired)?,
        instant(to).ok_or(ErrorCode::AudRangeRequired)?,
    )
    .ok_or(ErrorCode::AudRangeRequired)
}

/// The JSON object of `body`.
fn object(body: &[u8]) -> Option<Map<String, Value>> {
    match serde_json::from_slice(body).ok()? {
        Value::Object(members) => Some(members),
        _ => None,
    }
}

/// The range of the members `from` and `to` of `members`.
fn range_of(members: &Map<String, Value>) -> Result<AuditRange, ErrorCode> {
    let text = |name: &str| members.get(name).and_then(Value::as_str);
    range(text("from"), text("to"))
}

/// The range of a verification (AUD-8.3a).
pub(super) fn verify(body: &[u8]) -> Result<AuditRange, ErrorCode> {
    range_of(&object(body).ok_or(ErrorCode::AudRangeRequired)?)
}

/// The text member `name` of `members`, if present.
fn text_of(members: &Map<String, Value>, name: &str) -> Result<Option<String>, ErrorCode> {
    match members.get(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(ErrorCode::AudSearchInvalid),
    }
}

/// `kind`, one of AUD-2.1, if present.
fn kind_of(members: &Map<String, Value>) -> Result<Option<AuditKind>, ErrorCode> {
    members
        .get("kind")
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()
        .map_err(|_| ErrorCode::AudSearchInvalid)
}

/// `door`, if present.
fn door_of(members: &Map<String, Value>) -> Result<Option<Door>, ErrorCode> {
    members
        .get("door")
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()
        .map_err(|_| ErrorCode::AudSearchInvalid)
}

/// The filters of a search (AUD-8.1a): `issuer_id` and `subject` together, and each other
/// filter in its list.
fn filter_of(members: &Map<String, Value>) -> Result<SearchFilter, ErrorCode> {
    let text = |name: &str| text_of(members, name);
    let user = match (text("issuer_id")?, text("subject")?) {
        (None, None) => None,
        (Some(issuer_id), Some(subject)) => Some(RecordedUser { issuer_id, subject }),
        _ => return Err(ErrorCode::AudSearchInvalid),
    };
    Ok(SearchFilter {
        user,
        kind: kind_of(members)?,
        door: door_of(members)?,
        metric: text("metric")?,
        status: text("status")?
            .map(|status| status_of(&status))
            .transpose()?,
        code: text("code")?,
    })
}

/// A search (AUD-8.1a).
pub(super) fn search(body: &[u8]) -> Result<SearchRequest, ErrorCode> {
    let invalid = ErrorCode::AudSearchInvalid;
    let members = object(body).ok_or(invalid)?;
    let range = range_of(&members)?;
    if members
        .keys()
        .any(|name| !SEARCH_MEMBERS.contains(&name.as_str()))
    {
        return Err(invalid);
    }
    let filter = filter_of(&members)?;
    let limit = match members.get("limit") {
        None => PageLimit::default(),
        Some(limit) => limit.as_u64().and_then(PageLimit::new).ok_or(invalid)?,
    };
    Ok(SearchRequest {
        filter,
        page: PageRequest {
            range,
            limit,
            cursor: text_of(&members, "cursor")?,
        },
    })
}

fn status_of(text: &str) -> Result<OutcomeStatus, ErrorCode> {
    match text {
        "ok" => Ok(OutcomeStatus::Ok),
        "error" => Ok(OutcomeStatus::Error),
        "cancelled" => Ok(OutcomeStatus::Cancelled),
        _ => Err(ErrorCode::AudSearchInvalid),
    }
}

/// The fields of the query string `query`, each given once.
fn parameters(query: Option<&str>) -> Result<BTreeMap<String, String>, ErrorCode> {
    let mut found = BTreeMap::new();
    for (name, value) in query.map(fields).into_iter().flatten() {
        if found.insert(name, value).is_some() {
            return Err(ErrorCode::AudSearchInvalid);
        }
    }
    Ok(found)
}

/// The page of "my queries" (AUD-8.2a).
pub(super) fn mine(query: Option<&str>) -> Result<PageRequest, ErrorCode> {
    let invalid = ErrorCode::AudSearchInvalid;
    let found = parameters(query)?;
    let range = range(
        found.get("from").map(String::as_str),
        found.get("to").map(String::as_str),
    )?;
    if found
        .keys()
        .any(|name| !MINE_PARAMETERS.contains(&name.as_str()))
    {
        return Err(invalid);
    }
    let limit = match found.get("limit") {
        None => PageLimit::default(),
        Some(limit) => limit
            .parse::<u64>()
            .ok()
            .and_then(PageLimit::new)
            .ok_or(invalid)?,
    };
    Ok(PageRequest {
        range,
        limit,
        cursor: found.get("cursor").cloned(),
    })
}

/// The days of usage statistics (AUD-8.5a).
pub(super) fn usage(query: Option<&str>) -> Result<UsageDays, ErrorCode> {
    let missing = ErrorCode::AudRangeRequired;
    let found = parameters(query).map_err(|_| missing)?;
    let day = |name: &str| {
        found
            .get(name)
            .and_then(|text| UtcDay::parse(text))
            .ok_or(missing)
    };
    UsageDays::new(day("from")?, day("to")?).ok_or(missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANGE: &str = r#""from": "2026-11-28T00:00:00Z", "to": "2026-11-29T00:00:00Z""#;

    fn searched(members: &str) -> Result<SearchRequest, ErrorCode> {
        search(format!("{{{RANGE}{members}}}").as_bytes())
    }

    #[test]
    fn aud_8_1a_a_search_reads_its_filters() {
        let request =
            searched(r#", "kind": "request", "limit": 2, "status": "error", "door": "api""#)
                .unwrap();
        assert_eq!(request.filter.kind, Some(AuditKind::Request));
        assert_eq!(request.filter.status, Some(OutcomeStatus::Error));
        assert_eq!(request.filter.door, Some(Door::Api));
        assert_eq!(request.page.limit.get(), 2);
        assert_eq!(searched("").unwrap().page.limit.get(), 100);
    }

    #[test]
    fn aud_8_1a_invalid_searches_are_refused() {
        let invalid = Err(ErrorCode::AudSearchInvalid);
        for members in [
            r#", "issuer_id": "corp""#,
            r#", "subject": "ana""#,
            r#", "other": 1"#,
            r#", "kind": "receipt""#,
            r#", "limit": 0"#,
            r#", "limit": 501"#,
            r#", "metric": 3"#,
            r#", "status": "done""#,
        ] {
            assert_eq!(searched(members), invalid, "{members}");
        }
        assert_eq!(search(b"[]"), invalid);
        let required = Err(ErrorCode::AudRangeRequired);
        assert_eq!(search(br#"{"from": "2026-11-28T00:00:00Z"}"#), required);
        assert_eq!(
            search(br#"{"from": "2026-11-29T00:00:00Z", "to": "2026-11-28T00:00:00Z"}"#),
            required
        );
        assert_eq!(verify(b"{}"), Err(ErrorCode::AudRangeRequired));
        assert_eq!(verify(b"not json"), Err(ErrorCode::AudRangeRequired));
    }

    #[test]
    fn aud_8_2a_my_queries_reads_its_parameters() {
        let query = "from=2026-11-28T00:00:00Z&to=2026-11-29T00:00:00Z&limit=3&cursor=ab";
        let page = mine(Some(query)).unwrap();
        assert_eq!(page.limit.get(), 3);
        assert_eq!(page.cursor.as_deref(), Some("ab"));
        assert_eq!(mine(None), Err(ErrorCode::AudRangeRequired));
        let invalid = Err(ErrorCode::AudSearchInvalid);
        assert_eq!(mine(Some(&format!("{query}&kind=request"))), invalid);
        assert_eq!(mine(Some(&query.replace("limit=3", "limit=x"))), invalid);
        assert_eq!(mine(Some(&format!("{query}&limit=4"))), invalid);
    }

    #[test]
    fn aud_8_5a_usage_reads_two_days_at_most_92_apart() {
        let days = usage(Some("from=2026-11-28&to=2026-11-29")).unwrap();
        assert_eq!(days.from().text(), "2026-11-28");
        let required = Err(ErrorCode::AudRangeRequired);
        assert_eq!(usage(None), required);
        assert_eq!(usage(Some("from=2026-11-29&to=2026-11-28")), required);
        assert_eq!(usage(Some("from=2026-01-01&to=2026-04-04")), required);
        assert_eq!(
            usage(Some("from=2026-11-28T00:00:00Z&to=2026-11-29")),
            required
        );
    }
}
