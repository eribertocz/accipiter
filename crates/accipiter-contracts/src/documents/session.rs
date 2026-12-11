//! `accipiter.session`: the description of a session (`spec/contracts/session.md`).

use std::num::NonZeroU64;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::presence::{UniqueItems, present};
use crate::read::Contract;
use crate::stage_one::{Rejection, RequestSizeLimit};
use crate::text::{NonEmptyText, SessionTicket, Timestamp, Uuid};
use crate::version::{ContractVersion, contract_name};

contract_name!(SessionContract, "accipiter.session");

/// An `accipiter.session` document. The schema allows additional properties: they are kept in
/// [`Session::additional`]. `Debug` hides the ticket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// `contract`.
    pub contract: SessionContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `session_id`.
    pub session_id: Uuid,
    /// `kind` (SES-4.3).
    pub kind: SessionKind,
    /// `model`.
    pub model: NonEmptyText,
    /// `manifest_id`.
    pub manifest_id: NonEmptyText,
    /// `published_at`.
    pub published_at: Timestamp,
    /// `reference_time`.
    pub reference_time: Timestamp,
    /// `time_zone`.
    pub time_zone: NonEmptyText,
    /// `expires_at`.
    pub expires_at: Timestamp,
    /// `expiry_shortened` (SES-3.7).
    pub expiry_shortened: bool,
    /// `has_live_tables`.
    pub has_live_tables: bool,
    /// `ticket`: only when opening or renewing.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ticket: Option<SessionTicket>,
    /// `changed`: only when renewing (SES-5.3).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub changed: Option<UniqueItems<SessionChange>>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The kind of a session: `current` or `past`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// `current`.
    Current,
    /// `past`.
    Past,
}

/// What changed when a session was renewed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionChange {
    /// `data`.
    Data,
    /// `model`.
    Model,
}

impl Contract for Session {
    const NAME: &'static str = SessionContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}

impl Session {
    /// The `contract_version` this version of Accipiter writes.
    #[must_use]
    pub fn written_version() -> ContractVersion<1> {
        ContractVersion::fixed(<Self as Contract>::VERSION)
    }
}

/// The publication a session in the past is opened over (SES-4.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastPublication {
    /// `manifest_id`: the publication of that entry of the adoption list.
    ManifestId(NonEmptyText),
    /// `at`: the last publication adopted not later than that instant.
    At(Timestamp),
}

/// The body of `POST /v1/sessions` (SES-3.10): every member is optional.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenSessionBody {
    /// `time_zone`: an IANA name.
    pub time_zone: Option<NonEmptyText>,
    /// `reference_time`: an RFC 3339 instant with offset, kept as the text it was sent.
    pub reference_time: Option<Timestamp>,
    /// `duration_seconds`: at least 1.
    pub duration_seconds: Option<NonZeroU64>,
    /// `manifest_id` or `at`, for a session in the past.
    pub past: Option<PastPublication>,
}

/// The body of `POST /v1/sessions/current/renew` (SES-5.4): only `reference_time`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RenewSessionBody {
    /// `reference_time`: an RFC 3339 instant with offset, kept as the text it was sent.
    pub reference_time: Option<Timestamp>,
}

/// The members of the body of opening, in the order their form is checked (SES-3.10).
const OPEN_MEMBERS: &[&str] = &[
    "time_zone",
    "reference_time",
    "duration_seconds",
    "manifest_id",
    "at",
];

/// The one member of the body of renewing (SES-5.4).
const RENEW_MEMBERS: &[&str] = &["reference_time"];

impl OpenSessionBody {
    /// Reads `bytes` with steps 1, 2, 4 and 5 of REC-2.3 and their codes and `location`; an
    /// empty body is no body, and every default applies (SES-3.10). `manifest_id` together with
    /// `at` is malformed at `""`.
    ///
    /// # Errors
    ///
    /// The [`Rejection`] of the first check that fails.
    pub fn read(bytes: &[u8], limit: RequestSizeLimit) -> Result<Self, Rejection> {
        let Some(members) = body_members(bytes, limit, OPEN_MEMBERS)? else {
            return Ok(Self::default());
        };
        let time_zone = member(&members, "time_zone")?;
        let reference_time = member(&members, "reference_time")?;
        let duration_seconds = member(&members, "duration_seconds")?;
        let manifest_id = member(&members, "manifest_id")?;
        let at = member(&members, "at")?;
        let past = match (manifest_id, at) {
            (None, None) => None,
            (Some(manifest_id), None) => Some(PastPublication::ManifestId(manifest_id)),
            (None, Some(at)) => Some(PastPublication::At(at)),
            (Some(_), Some(_)) => return Err(malformed("")),
        };
        Ok(Self {
            time_zone,
            reference_time,
            duration_seconds,
            past,
        })
    }
}

impl RenewSessionBody {
    /// Reads `bytes` as [`OpenSessionBody::read`] does, with `reference_time` as the only
    /// member: any other is unknown (SES-5.4).
    ///
    /// # Errors
    ///
    /// The [`Rejection`] of the first check that fails.
    pub fn read(bytes: &[u8], limit: RequestSizeLimit) -> Result<Self, Rejection> {
        let Some(members) = body_members(bytes, limit, RENEW_MEMBERS)? else {
            return Ok(Self::default());
        };
        Ok(Self {
            reference_time: member(&members, "reference_time")?,
        })
    }
}

/// The members of a body: `None` for an empty body; otherwise checked for size (REC-2.3 step
/// 1), as a JSON object in UTF-8 (step 2) and for a first unknown member in byte order of the
/// names (step 4).
fn body_members(
    bytes: &[u8],
    limit: RequestSizeLimit,
    known: &[&str],
) -> Result<Option<Map<String, Value>>, Rejection> {
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() > limit.bytes() {
        return Err(Rejection::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| malformed(""))?;
    let Ok(Value::Object(members)) = serde_json::from_str(text) else {
        return Err(malformed(""));
    };
    let unknown = members
        .keys()
        .filter(|name| !known.contains(&name.as_str()))
        .min();
    match unknown {
        Some(name) => Err(malformed(&pointer(name))),
        None => Ok(Some(members)),
    }
}

/// The member `name` in its form, `None` when absent (REC-2.3 step 5).
fn member<T: DeserializeOwned>(
    members: &Map<String, Value>,
    name: &str,
) -> Result<Option<T>, Rejection> {
    members
        .get(name)
        .map(|value| T::deserialize(value).map_err(|_| malformed(&pointer(name))))
        .transpose()
}

/// `ACC_REC_REQUEST_MALFORMED` at `location`.
fn malformed(location: &str) -> Rejection {
    Rejection::Malformed {
        location: location.to_owned(),
    }
}

/// The JSON Pointer of the top-level member `name` (RFC 6901).
fn pointer(name: &str) -> String {
    format!("/{}", name.replace('~', "~0").replace('/', "~1"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn open(value: &Value) -> Result<OpenSessionBody, Rejection> {
        OpenSessionBody::read(value.to_string().as_bytes(), RequestSizeLimit::DEFAULT)
    }

    fn at(location: &str) -> Rejection {
        malformed(location)
    }

    #[test]
    fn ses_3_10_without_a_body_every_default_applies() {
        let read = OpenSessionBody::read(b"", RequestSizeLimit::DEFAULT);
        assert_eq!(read, Ok(OpenSessionBody::default()));
        assert_eq!(open(&json!({})), Ok(OpenSessionBody::default()));
    }

    #[test]
    fn ses_3_10_the_members_of_opening_are_read_in_their_form() {
        let read = open(&json!({
            "time_zone": "America/La_Paz",
            "reference_time": "2026-11-28T08:00:00-04:00",
            "duration_seconds": 3600,
            "at": "2026-11-28T08:00:00Z"
        }))
        .unwrap();
        assert_eq!(read.time_zone.unwrap().as_str(), "America/La_Paz");
        assert_eq!(
            read.reference_time.unwrap().as_str(),
            "2026-11-28T08:00:00-04:00"
        );
        assert_eq!(read.duration_seconds, NonZeroU64::new(3600));
        assert!(matches!(read.past, Some(PastPublication::At(_))));
        let by_manifest = open(&json!({"manifest_id": "m-1"})).unwrap();
        assert!(matches!(
            by_manifest.past,
            Some(PastPublication::ManifestId(id)) if id.as_str() == "m-1"
        ));
    }

    #[test]
    fn ses_3_10_a_body_that_is_not_a_json_object_is_malformed_at_the_root() {
        for body in ["[]", "\"x\"", "{", "null"] {
            let read = OpenSessionBody::read(body.as_bytes(), RequestSizeLimit::DEFAULT);
            assert_eq!(read, Err(at("")), "{body}");
        }
        let read = OpenSessionBody::read(&[0xff, 0xfe], RequestSizeLimit::DEFAULT);
        assert_eq!(read, Err(at("")));
    }

    #[test]
    fn ses_3_10_a_body_over_the_limit_is_too_large() {
        let read = OpenSessionBody::read(b"{}", RequestSizeLimit::new(1));
        assert_eq!(read, Err(Rejection::TooLarge));
    }

    #[test]
    fn ses_3_10_the_first_unknown_member_in_byte_order_is_malformed() {
        let read = open(&json!({"zeta": 1, "contract": "x", "session": "t"}));
        assert_eq!(read, Err(at("/contract")));
        assert_eq!(open(&json!({"a/b": 1})), Err(at("/a~1b")));
    }

    #[test]
    fn ses_3_10_a_member_of_another_form_is_malformed_on_it_in_order() {
        assert_eq!(open(&json!({"time_zone": ""})), Err(at("/time_zone")));
        assert_eq!(
            open(&json!({"reference_time": "today", "time_zone": 3})),
            Err(at("/time_zone"))
        );
        assert_eq!(
            open(&json!({"reference_time": "2026-11-28T08:00:00"})),
            Err(at("/reference_time"))
        );
        for duration in [json!(0), json!(-1), json!(1.5), json!("60")] {
            assert_eq!(
                open(&json!({"duration_seconds": duration})),
                Err(at("/duration_seconds")),
                "{duration}"
            );
        }
        assert_eq!(open(&json!({"manifest_id": ""})), Err(at("/manifest_id")));
        assert_eq!(open(&json!({"at": "yesterday"})), Err(at("/at")));
    }

    #[test]
    fn ses_3_10_manifest_id_with_at_is_malformed_at_the_root() {
        let read = open(&json!({"manifest_id": "m-1", "at": "2026-11-28T08:00:00Z"}));
        assert_eq!(read, Err(at("")));
    }

    #[test]
    fn ses_5_4_renewing_accepts_only_reference_time() {
        let renew = |value: Value| {
            RenewSessionBody::read(value.to_string().as_bytes(), RequestSizeLimit::DEFAULT)
        };
        assert_eq!(
            renew(json!({"reference_time": "2026-11-28T08:00:00Z"}))
                .unwrap()
                .reference_time
                .unwrap()
                .as_str(),
            "2026-11-28T08:00:00Z"
        );
        assert_eq!(renew(json!({"time_zone": "UTC"})), Err(at("/time_zone")));
        assert_eq!(
            renew(json!({"duration_seconds": 60})),
            Err(at("/duration_seconds"))
        );
        assert_eq!(
            RenewSessionBody::read(b"", RequestSizeLimit::DEFAULT),
            Ok(RenewSessionBody::default())
        );
    }

    #[test]
    fn ses_3_8_the_written_version_is_one_zero_zero() {
        assert_eq!(Session::written_version().as_str(), "1.0.0");
    }
}
